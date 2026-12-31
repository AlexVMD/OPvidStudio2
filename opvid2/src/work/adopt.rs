//! History of earlier builds and jobs of external programs become materials.
//! Repeating it changes nothing: every job is assigned only once.
use super::*;
use crate::{
    App,
    profile::{Job, Status},
};

const LOST: &str = "Загрузка не завершилась, её адрес не сохранился. Вставьте ссылку ещё раз.";
const RETRY: &str = "Задача не завершилась. Повторите запуск.";

fn stage(job: &Job) -> Option<Stage> {
    if job.snapshot.translation.is_some() {
        Some(Stage::Translation)
    } else if job.snapshot.speech.is_some() {
        Some(Stage::Text)
    } else if job.download.is_some() {
        Some(Stage::Video)
    } else {
        None
    }
}
fn title(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    // "Name.речь.ru" and "Name.en" belong to the same material.
    let mut name = name.as_ref();
    if let Some((rest, suffix)) = name.rsplit_once('.')
        && (suffix == "auto" || crate::CODES.contains(&suffix))
    {
        name = rest.strip_suffix(".речь").unwrap_or(rest);
    }
    name.to_owned()
}
impl Material {
    fn from_job(job: &Job, prefs: &Preferences) -> Self {
        let s = &job.snapshot;
        let source = &s.source;
        let kind = match stage(job) {
            Some(Stage::Video) => Kind::Link,
            Some(Stage::Text) => Kind::Media,
            _ => Kind::Doc,
        };
        let mut m = Self::new(kind, prefs);
        m.created = job.created.clone();
        m.title = title(source);
        m.name = m.title.clone();
        if kind == Kind::Link {
            m.site = "Прежняя загрузка".into();
            let ext = source
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            m.kept.kind = match ext.as_str() {
                "jpg" => 4,
                "srt" | "vtt" => 3,
                e if AUDIO.contains(&e) => 2,
                _ => 0,
            };
            m.kept.ext = ext;
        } else {
            m.site = "Файл с диска".into();
            m.author = source
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase();
            m.source = Some(source.clone());
        }
        m
    }
    fn attach(&mut self, job: &Job, removed: bool) {
        let Some(stage) = stage(job) else { return };
        let i = stage as usize;
        let s = &job.snapshot;
        if let Some(choice) = s.speech {
            self.speech = choice.settings;
            self.text_format = s.format;
            self.set_language(s.language);
        }
        if let Some(config) = &s.translation {
            self.from = s.language;
            self.to = s.target;
            self.style = config.style;
            self.format = s.format;
        }
        self.faults[i] = None;
        match job.status {
            Status::Done if removed => self.want[i] = false,
            Status::Done => {
                let note = match stage {
                    Stage::Video => {
                        crate::download::note(job.download.as_deref().unwrap_or_default())
                    }
                    Stage::Text => s.format.label().into(),
                    Stage::Translation => format!("{}, {}", s.target, s.format.label()),
                };
                self.made[i] = Some(Made {
                    job: job.id,
                    path: s.destination.clone(),
                    note,
                });
                self.want[i] = true;
            }
            Status::Failed => {
                self.want[i] = true;
                self.faults[i] = Some(if stage == Stage::Video { LOST } else { RETRY }.into());
            }
            Status::Unavailable => {
                self.want[i] = true;
                self.faults[i] = Some("Файл результата сейчас недоступен.".into());
            }
            _ => self.want[i] = true,
        }
    }
}
impl Work {
    /// A material that this file belongs to.
    fn owner(&self, path: &Path) -> Option<i64> {
        self.items
            .iter()
            .find(|m| {
                m.source.as_deref() == Some(path) || m.made.iter().flatten().any(|f| f.path == path)
            })
            .map(|m| m.id)
    }
}
impl App {
    pub(crate) fn load_materials(&mut self) {
        let Some(db) = self.session.engine.profile.clone() else {
            return;
        };
        self.work.jobs = db.assigned_jobs().unwrap_or_default();
        if let Ok((panel, chain)) = db.layout() {
            self.work.panel = panel;
            self.work.chain = chain;
        }
        match db.materials() {
            Ok(rows) => {
                self.work.items = rows
                    .into_iter()
                    .filter_map(|r| Material::decode(r, &self.session.prefs))
                    .collect();
            }
            Err(_) => {
                self.session.engine.warning =
                    Some("Не удалось прочитать список материалов. Проверьте доступ к профилю.");
                return;
            }
        }
        self.reconcile();
        self.adopt_jobs();
    }
    /// A result can be published right before a sudden shutdown.
    fn reconcile(&mut self) {
        let mut changed = vec![];
        let engine = &self.session.engine;
        for job in engine.jobs.iter().filter(|j| j.status == Status::Done) {
            let Some(id) = self.work.jobs.get(&job.id).copied() else {
                continue;
            };
            let removed = self.session.removed.contains(&job.id);
            if let Some(stage) = stage(job)
                && !removed
                && let Some(m) = self.work.items.iter_mut().find(|m| m.id == id)
                && m.want[stage as usize]
                && m.made[stage as usize].is_none()
                && job.id > m.redone
            {
                m.attach(job, false);
                changed.push(id);
            }
        }
        for id in changed {
            self.keep(id);
        }
    }
    pub(crate) fn adopt_jobs(&mut self) {
        let Some(db) = self.session.engine.profile.clone() else {
            return;
        };
        if let Ok(days) = db.days() {
            self.work.days = days;
        }
        let mut jobs: Vec<Job> = self
            .session
            .engine
            .jobs
            .iter()
            .filter(|j| !self.work.jobs.contains_key(&j.id) && !j.status.active())
            .cloned()
            .collect();
        if jobs.is_empty() {
            return;
        }
        jobs.sort_by_key(|j| j.id);
        for job in jobs {
            let removed = self.session.removed.contains(&job.id);
            // A stopped download without its address can be neither continued nor opened.
            let lost = job.download.is_some()
                && job.snapshot.speech.is_none()
                && job.snapshot.translation.is_none()
                && matches!(job.status, Status::Cancelled | Status::Interrupted);
            let Some(step) = stage(&job).filter(|_| !lost) else {
                self.work.jobs.insert(job.id, 0);
                let _ = db.assign_job(job.id, 0);
                continue;
            };
            let owner = job
                .parent
                .and_then(|p| self.work.jobs.get(&p).copied())
                .or_else(|| {
                    (step != Stage::Video)
                        .then(|| self.work.owner(&job.snapshot.source))
                        .flatten()
                });
            let id = match owner {
                Some(id) if self.work.get(id).is_some() => id,
                // The material was removed by the user, its later stages go with it.
                Some(id) => {
                    self.work.jobs.insert(job.id, id);
                    let _ = db.assign_job(job.id, id);
                    continue;
                }
                None if removed => {
                    self.work.jobs.insert(job.id, 0);
                    let _ = db.assign_job(job.id, 0);
                    continue;
                }
                None => {
                    let mut m = Material::from_job(&job, &self.session.prefs);
                    match db.add_material(&m.encode(), None, Some(&job.created)) {
                        Ok((id, _)) => {
                            m.id = id;
                            self.work.items.push(m);
                            id
                        }
                        Err(_) => continue,
                    }
                }
            };
            self.work.jobs.insert(job.id, id);
            let _ = db.assign_job(job.id, id);
            if let Some(m) = self.work.get_mut(id) {
                m.attach(&job, removed);
            }
            self.keep(id);
        }
        self.work
            .items
            .sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id)));
    }
}
