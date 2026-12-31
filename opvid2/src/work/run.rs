//! Running a material. The stages follow each other through the same code that
//! the main button uses, so the settings of a waiting stage can still change.
use super::*;
use crate::{
    App, Message,
    diagnostics::Area,
    document::Document,
    download::{Link, Request},
    engine::{FileJob, LocalInput, available_path},
    flow::Recipe,
    io_job,
    profile::Status,
    session::Session,
    source,
    vault::Secret,
};
use iced::Task;
use std::sync::Mutex;

pub struct Active {
    pub material: i64,
    pub stage: Stage,
    pub job: Option<i64>,
    pub token: Arc<Control>,
    pub goal: f32,
    pub shown: f32,
    pub blocks: Option<(usize, usize)>,
    /// Shown instead of the usual stage name: model download or file processing.
    pub note: Option<String>,
}
impl Active {
    fn new(material: i64, stage: Stage) -> Self {
        Self {
            material,
            stage,
            job: None,
            token: Arc::default(),
            goal: 0.,
            shown: 0.,
            blocks: None,
            note: None,
        }
    }
    pub fn title(&self) -> String {
        if let Some(note) = &self.note {
            return note.clone();
        }
        match self.stage {
            // The words follow the visible bar, the first bytes switch them at once.
            Stage::Video => match if self.goal < 2. {
                0
            } else {
                (self.shown as usize).max(2)
            } {
                0 | 1 => "Подключение",
                2..86 => "Скачивание",
                86..95 => "Сборка файла",
                _ => "Проверка и сохранение",
            },
            Stage::Text => "Распознаётся",
            Stage::Translation => "Переводится",
        }
        .into()
    }
    pub fn moving(&self) -> bool {
        self.goal != self.shown
    }
    /// Move the visible bar towards the real value. False when it has arrived.
    pub fn glide(&mut self) -> bool {
        let rest = self.goal - self.shown;
        if rest.abs() < 0.2 {
            self.shown = self.goal;
            return false;
        }
        self.shown += rest * 0.3;
        true
    }
}

/// A checked and complete task for the engine.
pub enum Ready {
    Download(Arc<Request>, PathBuf, Option<Arc<Recipe>>),
    File {
        job: Box<FileJob>,
        custom: Secret,
        resume: bool,
        media: Option<Arc<speech::Media>>,
        /// The name of the file could not be translated.
        unnamed: bool,
    },
}
/// Messages are cloned by the framework, but a prepared task is used once.
pub type Once<T> = Arc<Mutex<Option<T>>>;
pub fn once<T>(value: T) -> Once<T> {
    Arc::new(Mutex::new(Some(value)))
}
pub fn take<T>(cell: &Once<T>) -> Option<T> {
    cell.lock().ok()?.take()
}

/// Folder in the settings for the files of a stage.
pub fn folder(m: &Material, stage: Stage, prefs: &Preferences) -> Option<PathBuf> {
    let index = [1, 2, 3][stage as usize];
    m.folder
        .clone()
        .filter(|_| stage == Stage::Video)
        .or_else(|| prefs.folders[index].clone())
        .or_else(crate::profile::downloads_folder)
}
fn destination(dir: Option<PathBuf>, stem: &str, ext: &str) -> Result<PathBuf, String> {
    let dir = dir.ok_or("Выберите папку для результата в настройках.")?;
    if !dir.is_dir() {
        return Err(format!(
            "Папка «{}» недоступна. Выберите другую папку.",
            dir.display()
        ));
    }
    available_path(&dir, stem, ext).map_err(String::from)
}
fn stem(m: &Material) -> String {
    let name = if m.name.trim().is_empty() {
        &m.title
    } else {
        &m.name
    };
    safe_name(name)
}
/// Only processing that has to follow the download is passed to the engine.
fn processing(m: &Material, req: &Request) -> Result<Option<Arc<Recipe>>, String> {
    if req.output() != OUTPUTS[0] && req.output() != OUTPUTS[1]
        || req.editing_mp4()
        || m.conversion.container == convert::CONTAINERS[0]
    {
        return Ok(None);
    }
    m.conversion.validate()?;
    Ok(Some(Arc::new(Recipe {
        conversion: Some(m.conversion),
        speech: None,
        track: None,
        translation: None,
        instruction_revision: None,
        language: "Русский",
        target: "Английский",
        format: Format::Srt,
        transcript: None,
        translated: None,
    })))
}
pub fn request(m: &Material) -> Option<Arc<Request>> {
    m.picks.request_with(
        m.conversion.editing_mp4(),
        m.conversion.container == "MP4" && m.conversion.audio != convert::AUDIO[1],
    )
}

impl App {
    pub(crate) fn engine_busy(&self) -> bool {
        self.work.active.is_some() || self.session.engine.pending() > 0 || self.remote_busy()
    }
    /// The main button. A busy engine puts the material into the queue.
    pub(crate) fn launch(&mut self, id: i64) -> Task<Message> {
        let Some(m) = self.work.get(id) else {
            return Task::none();
        };
        if self.session.engine.profile.is_none()
            || self.close_after_write.is_some()
            || m.checking.is_some()
            || self.work.running(id).is_some()
            || m.next_stage().is_none()
        {
            return Task::none();
        }
        if let Some(m) = self.work.get_mut(id) {
            for i in 0..3 {
                if m.want[i] {
                    m.faults[i] = None;
                }
            }
        }
        self.keep(id);
        if self.engine_busy() {
            if !self.work.queue.contains(&id) {
                self.work.queue.push_back(id);
            }
            return self.say("Добавлено в очередь");
        }
        self.begin(id)
    }
    /// Start the next material of the queue as soon as the engine is free.
    pub(crate) fn pump(&mut self) -> Task<Message> {
        if self.engine_busy() || self.close_after_write.is_some() {
            return Task::none();
        }
        let ready = self
            .work
            .queue
            .iter()
            .position(|id| self.work.get(*id).is_none_or(|m| m.checking.is_none()));
        let Some(id) = ready.and_then(|i| self.work.queue.remove(i)) else {
            return Task::none();
        };
        if self.work.get(id).and_then(Material::next_stage).is_none() {
            return self.pump();
        }
        self.begin(id)
    }
    fn begin(&mut self, id: i64) -> Task<Message> {
        self.flush_instruction();
        let prefs = self.session.prefs.clone();
        let Some(m) = self.work.get(id) else {
            return self.pump();
        };
        let Some(stage) = m.next_stage() else {
            return self.pump();
        };
        // The formats of a saved link are always checked again before a download.
        if stage == Stage::Video && (m.picks.info.is_none() || m.picks.stale) {
            self.work.queue.push_front(id);
            return self.inspect(id, false);
        }
        let mut active = Active::new(id, stage);
        let token = active.token.clone();
        let dir = folder(m, stage, &prefs);
        let name = stem(m);
        let plan: Result<Box<dyn FnOnce() -> Result<Ready, String> + Send>, String> = match stage {
            Stage::Video => self.plan_video(id, dir, name),
            Stage::Text => self.plan_text(id, dir, name, token),
            Stage::Translation => self.plan_translation(id, dir, name, token),
        };
        if stage == Stage::Translation
            && let Some((done, all)) = m.saved
        {
            active.goal = percent(Some((done, all)));
            active.shown = active.goal;
            active.blocks = Some((done, all));
        }
        let cell = active.token.clone();
        self.work.active = Some(active);
        if self.work.selected == Some(id) {
            self.work.clip = stage;
        }
        let read = self.read_text(false);
        let start = match plan {
            Ok(plan) => Task::perform(io_job(plan), move |r| {
                Message::Work(Event::Prepared(
                    id,
                    cell.clone(),
                    once(r.unwrap_or_else(|e| Err(e.into()))),
                ))
            }),
            Err(e) => self.failed(e),
        };
        Task::batch([read, start])
    }
    fn plan_video(&self, id: i64, dir: Option<PathBuf>, name: String) -> Plan {
        let m = self.work.get(id).ok_or(GONE)?;
        let req = request(m).ok_or("Выберите качество и звуковую дорожку.")?;
        let next = processing(m, &req)?;
        Ok(Box::new(move || {
            let path = destination(dir, &name, req.extension())?;
            Ok(Ready::Download(req, path, next))
        }))
    }
    fn plan_text(&self, id: i64, dir: Option<PathBuf>, name: String, token: Arc<Control>) -> Plan {
        let m = self.work.get(id).ok_or(GONE)?;
        let path = m
            .media_path()
            .ok_or("Сначала скачайте видео или аудио.")?
            .to_owned();
        let (settings, language, format, track) = (m.speech, m.language, m.text_format, m.track);
        Ok(Box::new(move || {
            let mut file = source::open(path).map_err(|_| MISSING)?;
            let media = Arc::new(speech::inspect(&file, &token)?);
            file.kind = media.kind;
            let track = match track {
                Some(i) => media.tracks.get(i),
                None => media.preferred(language),
            }
            .ok_or("В файле нет выбранной звуковой дорожки.")?;
            let choice = speech::Selection {
                stream: track.index,
                settings,
            };
            let path = destination(
                dir,
                &format!("{name}.речь.{}", code(language)),
                format.extension(),
            )?;
            Ok(Ready::File {
                job: Box::new(FileJob {
                    source: Arc::new(file),
                    input: LocalInput::Media(media.clone(), choice),
                    destination: path,
                    format,
                    charset: "Авто",
                    language,
                    target: crate::engine::target_language(language, "Русский"),
                    translation: None,
                }),
                custom: Secret::default(),
                resume: false,
                media: Some(media),
                unnamed: false,
            })
        }))
    }
    fn plan_translation(
        &self,
        id: i64,
        dir: Option<PathBuf>,
        name: String,
        token: Arc<Control>,
    ) -> Plan {
        let m = self.work.get(id).ok_or(GONE)?;
        let config = translation_config(&self.session, m)?;
        let path = m
            .text_path()
            .ok_or("Сначала получите текст: распознайте речь или скачайте субтитры.")?
            .to_owned();
        let custom = if config.style == STYLES[3] {
            Secret::from(self.session.instruction())
        } else {
            Secret::default()
        };
        let (from, to, format, charset, resume) = (
            m.from,
            m.to,
            m.translated_format(),
            m.charset(),
            m.saved.is_some(),
        );
        let translate_title = m.translate_title;
        // A title has signs that a file name cannot have, they help the translator.
        let title = if name == safe_name(&m.title) {
            m.title.clone()
        } else {
            name.clone()
        };
        let root = self
            .session
            .engine
            .profile
            .as_ref()
            .ok_or(GONE)?
            .root
            .clone();
        Ok(Box::new(move || {
            let file = Arc::new(source::open(path).map_err(|_| MISSING)?);
            let doc = Arc::new(Document::read(&file, charset)?);
            // Without a folder there is no reason to ask for the name.
            destination(dir.clone(), &name, format.extension())?;
            let own = translate_title.then(|| {
                crate::translate::filename::title(&root, &config, &title, from, to, &token)
            });
            if token.cancelled() {
                return Err("Остановлено.".into());
            }
            let unnamed = matches!(own, Some(Err(_)));
            let name = own.and_then(Result::ok).map_or(name, |t| safe_name(&t));
            let path = destination(dir, &format!("{name}.{}", code(to)), format.extension())?;
            Ok(Ready::File {
                job: Box::new(FileJob {
                    source: file,
                    input: LocalInput::Document(doc),
                    destination: path,
                    format,
                    charset,
                    language: from,
                    target: to,
                    translation: Some(config),
                }),
                custom,
                resume,
                media: None,
                unnamed,
            })
        }))
    }
    /// The task is ready: hand it over to the engine.
    pub(super) fn enqueue(&mut self, ready: Result<Ready, String>) -> Task<Message> {
        let Some(id) = self.work.active.as_ref().map(|a| a.material) else {
            return Task::none();
        };
        if self
            .work
            .active
            .as_ref()
            .is_some_and(|a| a.token.cancelled())
        {
            return self.halted();
        }
        let engine = &mut self.session.engine;
        let mut plain = false;
        let result = ready.and_then(|ready| match ready {
            Ready::Download(req, path, next) => engine.enqueue_download(req, path, next),
            Ready::File {
                job,
                custom,
                resume,
                media,
                unnamed,
            } => {
                plain = unnamed;
                if let Some(m) = self.work.get_mut(id) {
                    m.media = media.or(m.media.take());
                }
                engine.enqueue_file(*job, None, custom.expose(), resume)
            }
        });
        match result {
            Ok(ticket) if plain => {
                let started = self.track(ticket);
                let said = self.say("Название не перевелось, файл получит исходное имя");
                Task::batch([started, said])
            }
            Ok(ticket) => self.track(ticket),
            Err(e) => self.failed(e),
        }
    }
    fn track(&mut self, ticket: crate::engine::Ticket) -> Task<Message> {
        if let Some(active) = &mut self.work.active {
            active.job = Some(ticket.id);
            active.token = ticket.token.clone();
            self.work.jobs.insert(ticket.id, active.material);
            if let Some(db) = &self.session.engine.profile {
                let _ = db.assign_job(ticket.id, active.material);
            }
        }
        self.start_next()
    }
    pub(crate) fn job_progress(&mut self, job: i64, done: usize, total: usize) -> Task<Message> {
        let after_asset = self.session.speech_asset.is_some_and(|(id, _)| id == job);
        if after_asset {
            self.session.speech_asset = None;
        }
        self.session.engine.progress(job, done, total);
        let convert = self
            .session
            .engine
            .active()
            .is_some_and(|t| t.area == Area::Convert);
        let Some(active) = self.work.active.as_mut().filter(|a| a.job == Some(job)) else {
            return Task::none();
        };
        active.note = convert.then(|| "Обработка файла".to_owned());
        let value = done as f32 * 100. / total.max(1) as f32;
        // Processing restarts the count of the same clip, everything else only grows.
        if after_asset {
            active.shown = 0.;
        }
        active.goal = if convert || after_asset {
            value
        } else {
            value.max(active.goal)
        }
        .min(100.);
        if active.stage != Stage::Translation {
            return Task::none();
        }
        let changed = active.blocks != Some((done, total));
        active.blocks = Some((done, total));
        let id = active.material;
        if !changed {
            return Task::none();
        }
        if let Some(m) = self.work.get_mut(id) {
            m.saved = Some((done, total));
        }
        self.keep(id);
        self.read_text(true)
    }
    pub(crate) fn asset_progress(&mut self, job: i64, p: crate::models::Progress) {
        if self.session.engine.active().is_some_and(|w| w.id == job) {
            self.session.speech_asset = Some((job, p));
            let label = Session::asset_label(p);
            if let Some(active) = self.work.active.as_mut().filter(|a| a.job == Some(job)) {
                active.note = Some(label);
                active.goal = p.percent() as f32;
            }
        }
    }
    pub(crate) fn stop_material(&mut self, id: i64) -> Task<Message> {
        self.work.queue.retain(|q| *q != id);
        let Some(active) = self.work.running(id) else {
            return Task::none();
        };
        active.token.cancel();
        if let Some(job) = active.job {
            self.session.engine.cancel(job);
        }
        Task::none()
    }
    /// A finished engine job: keep its result, then continue the chain or the queue.
    pub(crate) fn job_done(
        &mut self,
        job: i64,
        status: Status,
        result: Result<PathBuf, String>,
        has_next: bool,
    ) -> Task<Message> {
        if self.work.active.as_ref().is_none_or(|a| a.job != Some(job)) {
            return self.pump();
        }
        if has_next && self.close_after_write.is_none() {
            // The file is safe already even if its processing fails.
            if let Ok(path) = &result {
                self.store(job, path.clone());
            }
            return self.advance(job);
        }
        match (status, result) {
            (Status::Done, Ok(path)) => self.finished(job, path),
            (Status::Cancelled, _) => self.halted(),
            (_, Err(e)) => self.failed(e),
            _ => self.failed("Не удалось завершить этап. Повторите попытку.".into()),
        }
    }
    /// The processing step after a download was accepted, skipped or refused.
    pub(crate) fn job_continued(
        &mut self,
        parent: i64,
        result: Result<Option<crate::engine::Ticket>, &'static str>,
    ) -> Task<Message> {
        if self
            .work
            .active
            .as_ref()
            .is_none_or(|a| a.job != Some(parent))
        {
            return self.start_next();
        }
        match result {
            Ok(Some(ticket)) => {
                if let Some(a) = &mut self.work.active {
                    a.note = Some("Обработка файла".into());
                    a.goal = 0.;
                    a.shown = 0.;
                }
                self.track(ticket)
            }
            Ok(None) => match self.session.engine.job(parent) {
                Some(job) => {
                    let path = job.snapshot.destination.clone();
                    self.finished(parent, path)
                }
                None => self.halted(),
            },
            Err(_)
                if self
                    .work
                    .active
                    .as_ref()
                    .is_some_and(|a| a.token.cancelled()) =>
            {
                self.halted()
            }
            Err(e) => self.failed(e.into()),
        }
    }
    fn store(&mut self, job: i64, path: PathBuf) {
        let Some((id, stage)) = self.work.active.as_ref().map(|a| (a.material, a.stage)) else {
            return;
        };
        let detected = (stage == Stage::Text)
            .then(|| {
                self.session
                    .engine
                    .profile
                    .as_ref()?
                    .result_info(job)
                    .ok()?
                    .1
            })
            .flatten();
        let prefs = &self.session.prefs;
        let Some(m) = self.work.get_mut(id) else {
            return;
        };
        let note = match stage {
            Stage::Video => video_note(m),
            Stage::Text => m.text_format.label().to_owned(),
            Stage::Translation => format!("{}, {}", m.to, m.translated_format().label()),
        };
        m.faults[stage as usize] = None;
        m.made[stage as usize] = Some(Made { job, path, note });
        if stage == Stage::Translation {
            m.saved = None;
        }
        if let Some(language) = detected
            && m.from == "Авто"
        {
            m.set_from(language);
            if m.to == m.from {
                m.to = crate::engine::target_language(language, prefs.target);
            }
        }
    }
    fn finished(&mut self, job: i64, path: PathBuf) -> Task<Message> {
        self.store(job, path);
        let Some(active) = self.work.active.take() else {
            return self.pump();
        };
        let id = active.material;
        self.keep(id);
        let count = self.count_text(id, active.stage);
        let watching = self.work.selected == Some(id) && self.session.page == crate::Page::Task;
        let on_clip = watching && self.work.clip == active.stage;
        let next = self.work.get(id).and_then(Material::next_stage);
        let step = if self.close_after_write.is_some() {
            Task::none()
        } else if next.is_some() {
            let clip = self.work.clip;
            let task = self.begin(id);
            // Someone reading another clip stays there.
            if !on_clip {
                self.work.clip = clip;
            }
            task
        } else {
            let said = if watching {
                Task::none()
            } else if self.work.get(id).is_some_and(|m| m.output() == 4) {
                self.say("Обложка сохранена")
            } else {
                let title = self.work.get(id).map(|m| m.title.clone());
                self.say(format!("Готово: {}", title.unwrap_or_default()))
            };
            Task::batch([said, self.pump()])
        };
        Task::batch([count, step, self.read_text(true)])
    }
    /// Stopped by the user. Finished translation blocks can be continued later.
    fn halted(&mut self) -> Task<Message> {
        let Some(active) = self.work.active.take() else {
            return self.pump();
        };
        if let Some(m) = self.work.get_mut(active.material)
            && active.stage == Stage::Translation
        {
            m.saved = active.blocks.filter(|b| b.0 > 0);
        }
        self.keep(active.material);
        Task::batch([self.say("Остановлено"), self.pump(), self.read_text(true)])
    }
    pub(super) fn failed(&mut self, error: String) -> Task<Message> {
        let Some(active) = self.work.active.take() else {
            return self.pump();
        };
        if let Some(m) = self.work.get_mut(active.material) {
            let i = active.stage as usize;
            m.faults[i] = Some(error);
            // A download whose processing failed is kept in the folder.
            m.made[i] = None;
            if active.stage == Stage::Translation {
                m.saved = active.blocks.filter(|b| b.0 > 0);
            }
            if active.stage == Stage::Video {
                m.picks.stale = true;
            }
        }
        self.keep(active.material);
        let notice = if self.work.selected != Some(active.material)
            && self
                .work
                .get(active.material)
                .is_some_and(|m| m.output() == 4)
        {
            self.say("Не удалось скачать обложку")
        } else {
            Task::none()
        };
        Task::batch([notice, self.pump(), self.read_text(true)])
    }
    /// Look the link up again. Existing choices are applied to the new list.
    pub(crate) fn inspect(&mut self, id: i64, anonymous: bool) -> Task<Message> {
        let access = if anonymous {
            Default::default()
        } else {
            self.session.prefs.access.clone()
        };
        let Some(m) = self.work.get_mut(id) else {
            return Task::none();
        };
        if m.checking.is_some() {
            return Task::none();
        }
        let link = match m.link.as_deref().ok_or(LINK).and_then(Link::parse) {
            Ok(link) => link,
            Err(e) => {
                m.faults[0] = Some(e.into());
                self.work.queue.retain(|q| *q != id);
                self.keep(id);
                return Task::none();
            }
        };
        if m.picks.info.is_some() {
            m.kept = Kept::of(&m.picks);
        }
        m.faults[0] = None;
        let token = Arc::new(Control::default());
        m.checking = Some(token.clone());
        self.session.inspections += 1;
        let done = token.clone();
        Task::perform(
            crate::desktop::probe_job(move || link.inspect(access, &token)),
            move |r| Message::Work(Event::Checked(id, done.clone(), r.and_then(|v| v))),
        )
    }
}
type Plan = Result<Box<dyn FnOnce() -> Result<Ready, String> + Send>, String>;
const GONE: &str = "Материал уже удалён.";
const LINK: &str = "Ссылка не сохранилась. Вставьте её ещё раз.";
pub const MISSING: &str =
    "Файл не найден или недоступен. Укажите новое место через «Найти исходный файл».";

/// The translator of the material, or the reason why it cannot start.
pub fn translation_config(session: &Session, m: &Material) -> Result<Config, String> {
    let config = m.config(&session.prefs);
    if m.from == "Авто" {
        return Err("Укажите, с какого языка переводить.".into());
    }
    if m.from == m.to {
        return Err("Выберите другой язык перевода.".into());
    }
    if let Some(kind) = config.engine()
        && !kind.supports(m.from, m.to)
    {
        return Err(kind.direction().into());
    }
    if !session.ready(&config) {
        return Err(match config.engine() {
            Some(kind) => kind.missing().into(),
            None => format!(
                "{} не подключён. Откройте настройки переводчика.",
                config.label()
            ),
        });
    }
    if config.style == STYLES[3] && session.instruction().trim().is_empty() {
        return Err("Напишите инструкцию переводчику или выберите другой стиль.".into());
    }
    Ok(config)
}
/// "1080p · Full HD, MP4" and the like.
pub fn video_note(m: &Material) -> String {
    let known = m.picks.info.is_some();
    let quality = if known {
        m.picks.video.as_ref().map(ToString::to_string)
    } else {
        Some(m.kept.video.clone()).filter(|v| !v.is_empty())
    };
    match m.output() {
        0 => format!(
            "{}, {}",
            quality.unwrap_or_else(|| "Лучшее качество".into()),
            m.extension().to_uppercase()
        ),
        1 => format!(
            "{}, без звука",
            quality.unwrap_or_else(|| "Лучшее качество".into())
        ),
        2 => m.extension().to_uppercase(),
        3 => {
            let name = m.picks.sub.as_ref().map(ToString::to_string).or(m
                .kept
                .caption
                .as_ref()
                .map(|(code, auto)| crate::download::caption_name(code, *auto)));
            format!(
                "{}, {}",
                name.unwrap_or_else(|| "Субтитры".into()),
                m.extension().to_uppercase()
            )
        }
        _ => "JPG".into(),
    }
}
