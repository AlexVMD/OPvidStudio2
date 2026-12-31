//! Files on the disk: open, show, save a copy, delete with undo.
use super::{event::expire, run::translation_config, *};
use crate::{
    App, Message,
    diagnostics::Area,
    document::Document,
    engine::available_path,
    export, io_job,
    profile::{self, Status},
    source,
};
use iced::Task;

const INVALID: &str = "Путь результата недоступен. Проверьте файл в папке.";
/// Only ordinary files of the types that OPvid itself makes.
fn erasable(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    path.is_absolute()
        && matches!(
            ext.as_str(),
            "mp4"
                | "webm"
                | "mkv"
                | "mov"
                | "m4a"
                | "mp3"
                | "opus"
                | "ogg"
                | "aac"
                | "flac"
                | "wav"
                | "jpg"
                | "png"
                | "srt"
                | "vtt"
                | "txt"
        )
        && path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !m.is_symlink())
}
#[cfg(windows)]
fn launch(path: &Path) -> Result<(), &'static str> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: absolute UTF-16 path lives through this call. No arguments or command shell.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            windows_sys::w!("open"),
            wide.as_ptr(),
            ptr::null(),
            ptr::null(),
            1,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err("Не удалось открыть файл. Проверьте приложение по умолчанию.")
    }
}
#[cfg(not(windows))]
fn launch(_: &Path) -> Result<(), &'static str> {
    Err("Операция доступна в Windows.")
}

impl App {
    /// Jobs of a material and every file they left on the disk, earlier attempts
    /// included.
    fn traces(&self, id: i64) -> (Vec<i64>, Vec<PathBuf>) {
        let jobs = &self.work.jobs;
        let own = |job: &i64| jobs.get(job) == Some(&id);
        let mine = jobs.keys().copied().filter(|j| own(j)).collect();
        let done = |j: &&crate::profile::Job| {
            j.status == Status::Done && !self.session.removed.contains(&j.id)
        };
        let mut files: Vec<PathBuf> = vec![];
        let Some(m) = self.work.get(id) else {
            return (mine, files);
        };
        let all = &self.session.engine.jobs;
        let made = m.made.iter().flatten().map(|f| (f.job, &f.path));
        let earlier = all.iter().filter(done).filter(|j| own(&j.id));
        for (job, path) in made.chain(earlier.map(|j| (j.id, &j.snapshot.destination))) {
            // The name was free again and now belongs to a file of another material.
            let taken = all
                .iter()
                .filter(done)
                .any(|j| j.id > job && !own(&j.id) && j.snapshot.destination == *path);
            let input = self.work.items.iter().any(|other| {
                other.source.as_ref().is_some_and(|source| {
                    source == path
                        || source.to_string_lossy().to_lowercase()
                            == path.to_string_lossy().to_lowercase()
                })
            });
            if !taken && !input && !files.contains(path) && erasable(path) {
                files.push(path.clone());
            }
        }
        (mine, files)
    }
    /// The six seconds have passed, or another message replaced the notice.
    pub(crate) fn finish_deletion(&mut self) -> Task<Message> {
        match self.work.gone.take() {
            Some((index, m)) => self.purge(index, m, vec![]),
            None => Task::none(),
        }
    }
    /// Delete the files for good, then everything the profile knows about them.
    fn purge(&mut self, index: usize, m: Material, files: Vec<PathBuf>) -> Task<Message> {
        let Some(db) = self.session.engine.profile.clone() else {
            self.work.items.insert(index.min(self.work.items.len()), m);
            return Task::none();
        };
        let id = m.id;
        let (jobs, _) = self.traces(id);
        let outputs: Vec<_> = m
            .made
            .iter()
            .flatten()
            .map(|f| (f.job, f.path.clone()))
            .chain(
                self.session
                    .engine
                    .jobs
                    .iter()
                    .filter(|j| jobs.contains(&j.id) && j.status == Status::Done)
                    .map(|j| (j.id, j.snapshot.destination.clone())),
            )
            .collect();
        let deleting_files = !files.is_empty();
        let part = m.text_path().filter(|_| m.saved.is_some()).map(|path| {
            (
                path.to_owned(),
                m.charset(),
                self.unfinished_translation(&m),
            )
        });
        self.forget_link(id);
        self.work.leaving.push(m);
        self.session.inspections += 1;
        Task::perform(
            io_job(move || {
                // Verify the entire selection before touching any result, including previous attempts.
                for path in &files {
                    let expected = outputs
                        .iter()
                        .filter(|(_, p)| p == path)
                        .map(|(job, _)| *job)
                        .max()
                        .and_then(|job| db.result_info(job).ok())
                        .map(|r| r.0);
                    if !erasable(path)
                        || expected.is_none()
                        || profile::file_hash(path).ok() != expected
                    {
                        return Err(
                            "Файл изменился или недоступен. Проверьте его или выберите «Только из списка».",
                        );
                    }
                }
                if let Some((path, charset, request)) = part
                    && let Ok(file) = source::open(path)
                    && let Ok(doc) = Document::read(&file, charset)
                {
                    crate::translate::discard(&db.root, &doc, &request);
                }
                for path in &files {
                    match std::fs::remove_file(path) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            return Err(
                                "Не все файлы удалены. Закройте программы, где они открыты, и повторите.",
                            );
                        }
                        _ => {}
                    }
                }
                db.purge_material(id, &jobs)
                    .map_err(|_| "Файлы удалены. Не удалось обновить список.")
            }),
            move |r| {
                Message::Work(Event::Deleted(
                    Box::new((index, id, deleting_files)),
                    r.and_then(|v| v),
                ))
            },
        )
    }
    /// Take the material out of the list. The open one gives way to its neighbour.
    fn take_out(&mut self, id: i64) -> Option<(usize, Material, Task<Message>)> {
        let index = self.work.items.iter().position(|m| m.id == id)?;
        self.work.queue.retain(|q| *q != id);
        let m = self.work.items.remove(index);
        if let Some(token) = &m.checking {
            token.cancel();
        }
        let next = if self.work.selected == Some(id) {
            self.select_near(index)
        } else {
            Task::none()
        };
        Some((index, m, next))
    }
    pub(super) fn file_event(&mut self, event: Event) -> Task<Message> {
        use Event as E;
        match event {
            E::Remove(id) => {
                self.work.menu = false;
                if self.work.running(id).is_some() {
                    return self.say("Сначала остановите задачу");
                }
                let previous = self.finish_deletion();
                let (_, files) = self.traces(id);
                let Some(m) = self.work.get(id) else {
                    return previous;
                };
                if !files.is_empty() {
                    self.work.dialog = Some(Dialog::Erase(Erasing {
                        id,
                        title: m.title.clone(),
                        files,
                        own: m.source.is_some(),
                    }));
                    return previous;
                }
                // Nothing on the disk: no question, only a few seconds to undo.
                let Some((index, m, next)) = self.take_out(id) else {
                    return previous;
                };
                self.work.gone = Some((index, m));
                let serial = self
                    .work
                    .say("Материал исчезнет из списка через 6 секунд", true);
                return Task::batch([previous, next, expire(serial, 6000)]);
            }
            E::Erase | E::RemoveEntry => {
                let Some(Dialog::Erase(e)) = self.work.dialog.take() else {
                    return Task::none();
                };
                if self.work.running(e.id).is_some() {
                    return self.say("Сначала остановите задачу");
                }
                let files = if matches!(event, E::Erase) {
                    let (_, current) = self.traces(e.id);
                    if current != e.files {
                        return self.say("Состав файлов изменился. Проверьте список ещё раз.");
                    }
                    e.files
                } else {
                    vec![]
                };
                let Some((index, m, next)) = self.take_out(e.id) else {
                    return Task::none();
                };
                // The files are still known to the material in this moment.
                let gone = self.purge(index, m, files);
                return Task::batch([gone, next]);
            }
            E::Undo => {
                self.work.toast = None;
                if let Some((index, mut m)) = self.work.gone.take() {
                    m.checking = None;
                    let id = m.id;
                    self.work.items.insert(index.min(self.work.items.len()), m);
                    return self.select(id);
                }
            }
            // "Cancel the check" removes the link that has not been found yet.
            E::Forget => {
                let Some(id) = self.work.selected else {
                    return Task::none();
                };
                let Some(index) = self.work.items.iter().position(|m| m.id == id) else {
                    return Task::none();
                };
                let m = &self.work.items[index];
                if let Some(token) = &m.checking {
                    token.cancel();
                }
                if m.made.iter().flatten().next().is_some() || m.kind != Kind::Link {
                    self.work.items[index].checking = None;
                    return Task::none();
                }
                self.work.queue.retain(|q| *q != id);
                self.work.items.remove(index);
                self.forget_link(id);
                if let Some(db) = &self.session.engine.profile {
                    let _ = db.remove_material(id);
                }
                return self.select_near(index);
            }
            E::Expire(serial) => {
                if self.work.toast.as_ref().is_some_and(|t| t.serial == serial) {
                    self.work.toast = None;
                    return self.finish_deletion();
                }
            }
            E::Deleted(place, result) => {
                self.session.inspections = self.session.inspections.saturating_sub(1);
                let (index, id, deleting_files) = *place;
                let position = self.work.leaving.iter().position(|m| m.id == id);
                if let (Err(e), Some(i)) = (result, position) {
                    let m = self.work.leaving.remove(i);
                    self.work.items.insert(index.min(self.work.items.len()), m);
                    return self.say(e);
                }
                if let Some(i) = position {
                    self.work.leaving.remove(i);
                    let jobs = &self.work.jobs;
                    self.session
                        .engine
                        .jobs
                        .retain(|j| jobs.get(&j.id) != Some(&id));
                    if deleting_files {
                        return self.say("Удалено с компьютера");
                    }
                }
            }
            E::Open(path) => {
                self.work.menu = false;
                return Task::perform(
                    io_job(move || {
                        // Only known media and text types can be started.
                        if !path.is_absolute()
                            || source::Kind::of(&path).is_none()
                                && !path
                                    .extension()
                                    .is_some_and(|e| e.eq_ignore_ascii_case("jpg"))
                        {
                            return Err(INVALID);
                        }
                        if !path.is_file() {
                            return Err("Файл не найден. Возможно, его переместили.");
                        }
                        launch(&path)
                    }),
                    |r| Message::Work(E::Opening(r.and_then(|v| v))),
                );
            }
            E::Reveal(path) => {
                if !path.is_file() {
                    return self.say("Файл не найден. Возможно, его переместили.");
                }
                crate::download::reveal(&path);
            }
            E::Opening(Err(e)) => return self.say(e),
            E::Opening(Ok(())) => {}
            E::Info => {
                self.work.menu = false;
                self.work.dialog = Some(Dialog::Info);
            }
            E::FindSource => {
                self.work.menu = false;
                self.work.dialog = Some(Dialog::Find);
            }
            E::PickSource if !self.choosing => {
                let Some(id) = self.work.selected else {
                    return Task::none();
                };
                self.choosing = true;
                return Task::perform(crate::desktop::choose(), move |p| {
                    Message::Work(E::SourcePicked(id, p))
                });
            }
            E::PickSource => {}
            E::SourcePicked(id, path) => {
                self.choosing = false;
                let Some(path) = path else {
                    return Task::none();
                };
                self.work.dialog = None;
                return self.check_moved(id, path);
            }
            E::Found(id, path, result) => {
                self.session.inspections = self.session.inspections.saturating_sub(1);
                if let Err(e) = result {
                    return self.say(e);
                }
                if let Some(m) = self.work.get_mut(id) {
                    if m.kind == Kind::Link {
                        if let Some(made) = &mut m.made[0] {
                            made.path = path;
                        }
                    } else {
                        m.source = Some(path);
                        m.faults[0] = None;
                    }
                    for fault in &mut m.faults[1..] {
                        *fault = None;
                    }
                }
                self.keep(id);
                let read = self.read_text(true);
                return Task::batch([read, self.say("Файл найден и проверен")]);
            }
            E::CloseDialog => {
                if let Some(Dialog::Save(Saving {
                    naming: Some(token),
                    ..
                })) = self.work.dialog.take()
                {
                    token.cancel();
                }
            }
            E::Help => {
                self.work.help = !self.work.help;
                self.work.menu = false;
            }
            E::FocusSearch => {
                if self.session.page != crate::Page::Task {
                    self.leave_settings();
                }
                self.work.list = true;
                if !self.work.panel && !crate::view::single(self.viewport) {
                    self.work.panel = true;
                    self.keep_layout();
                }
                return iced::widget::operation::focus(super::event::SEARCH);
            }
            E::SaveAs => {
                let translated = self.work.clip == Stage::Translation;
                self.open_save(translated);
            }
            E::SaveWhat(translated) => self.open_save(translated),
            E::SaveName(name) => {
                if let Some(Dialog::Save(s)) = &mut self.work.dialog {
                    s.name = name.chars().take(180).collect();
                    s.error = None;
                }
            }
            E::SaveFormat(format) => {
                if let Some(Dialog::Save(s)) = &mut self.work.dialog {
                    s.format = format;
                    s.error = None;
                }
            }
            E::SaveNow => return self.export_copy(),
            E::Exported(result) => {
                self.session.inspections = self.session.inspections.saturating_sub(1);
                self.session.engine.log.result(Area::Export, &result);
                match result {
                    Ok(_) => {
                        self.work.dialog = None;
                        return self.say("Файл сохранён");
                    }
                    Err(e) => match &mut self.work.dialog {
                        Some(Dialog::Save(s)) => s.error = Some(e),
                        _ => return self.say(e),
                    },
                }
            }
            E::Propose => return self.propose_name(),
            E::Proposed(token, result) => {
                self.session.inspections = self.session.inspections.saturating_sub(1);
                if let Some(Dialog::Save(s)) = &mut self.work.dialog
                    && s.naming.as_ref().is_some_and(|t| Arc::ptr_eq(t, &token))
                {
                    s.naming = None;
                    match result {
                        Ok(name) => {
                            s.name = safe_name(&name);
                            s.proposed = s.name.clone();
                        }
                        Err(e) => s.error = Some(e.into()),
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }
    /// The moved file must have the same content as the one the material remembers.
    fn check_moved(&mut self, id: i64, path: PathBuf) -> Task<Message> {
        let Some(m) = self.work.get(id) else {
            return Task::none();
        };
        let old = if m.kind == Kind::Link {
            m.made[0].as_ref().map(|f| f.path.clone())
        } else {
            m.source.clone()
        };
        let Some(old) = old else {
            return self.say("Сначала скачайте файл");
        };
        let expected = if m.kind == Kind::Link {
            m.made[0].as_ref().and_then(|f| {
                let db = self.session.engine.profile.as_ref()?;
                Some(db.result_info(f.job).ok()?.0)
            })
        } else {
            m.print
        };
        if source::Kind::of(&old) != source::Kind::of(&path) {
            return self.say("Выберите файл в том же формате");
        }
        self.session.inspections += 1;
        let found = path.clone();
        Task::perform(
            io_job(move || {
                let actual = profile::file_hash(&path)
                    .map_err(|_| "Не удалось прочитать файл.".to_owned())?;
                match expected {
                    Some(hash) if hash != actual => {
                        Err("Содержимое файла другое. Откройте его отдельно.".to_owned())
                    }
                    _ => Ok(()),
                }
            }),
            move |r| {
                Message::Work(Event::Found(
                    id,
                    found.clone(),
                    r.unwrap_or_else(|e| Err(e.into())),
                ))
            },
        )
    }
    /// The file that "Save as" copies, and its formats.
    pub(crate) fn save_source(&self, translated: bool) -> Option<(&Path, &'static str)> {
        let m = self.work.current()?;
        if translated {
            m.made[2].as_ref().map(|f| (f.path.as_path(), "Авто"))
        } else {
            m.text_path().map(|p| (p, m.charset()))
        }
    }
    pub(crate) fn save_formats(&self, translated: bool) -> &'static [Format] {
        let plain = self
            .save_source(translated)
            .is_none_or(|(path, _)| source::Kind::of(path) != Some(source::Kind::Subtitles));
        if plain { &[Format::Text] } else { &Format::ALL }
    }
    /// The export folder, by default the one with the source file.
    pub(crate) fn save_folder(&self) -> Option<PathBuf> {
        let Some(Dialog::Save(s)) = &self.work.dialog else {
            return None;
        };
        let (path, _) = self.save_source(s.translated)?;
        self.session.prefs.folders[0].clone().or_else(|| {
            let own = self.work.current().and_then(|m| m.source.as_deref());
            own.unwrap_or(path).parent().map(Path::to_owned)
        })
    }
    fn open_save(&mut self, translated: bool) {
        let translated = translated && self.save_source(true).is_some();
        if self.save_source(translated).is_none() {
            return;
        }
        let plain = self.save_formats(translated).len() == 1;
        let Some(m) = self.work.current() else { return };
        let base = if m.name.trim().is_empty() {
            &m.title
        } else {
            &m.name
        };
        let base = safe_name(base);
        // The file of the translation is named in its own language already.
        let named = m.made[2]
            .as_ref()
            .filter(|_| translated)
            .map(|f| result_name(&f.path));
        let name = match named {
            Some(name) if name != base => name,
            Some(_) => format!("{base} ({})", m.to.to_lowercase()),
            None => base,
        };
        let format = if plain {
            Format::Text
        } else if translated {
            m.translated_format()
        } else {
            m.text_format
        };
        self.work.dialog = Some(Dialog::Save(Saving {
            proposed: name.clone(),
            name,
            translated,
            format,
            naming: None,
            error: None,
        }));
    }
    fn export_copy(&mut self) -> Task<Message> {
        let Some(Dialog::Save(s)) = &self.work.dialog else {
            return Task::none();
        };
        let (name, format) = (s.name.trim().to_owned(), s.format);
        let Some((path, charset)) = self.save_source(s.translated) else {
            return Task::none();
        };
        let path = path.to_owned();
        let dir = self.save_folder();
        if name.is_empty() {
            if let Some(Dialog::Save(s)) = &mut self.work.dialog {
                s.error = Some("Введите имя файла.".into());
            }
            return Task::none();
        }
        self.session.inspections += 1;
        Task::perform(
            io_job(move || {
                let file = source::open(path)?;
                let doc = Document::read(&file, charset)?;
                let dir = dir
                    .filter(|d| d.is_dir())
                    .ok_or("Папка для сохранения недоступна. Выберите её в настройках.")?;
                let path = available_path(&dir, &safe_name(&name), format.extension())?;
                export::save(&doc, format, &path, &Control::default())
                    .map_err(crate::engine::explain)
            }),
            |r| Message::Work(Event::Exported(r.unwrap_or_else(|e| Err(e.into())))),
        )
    }
    /// The first suggestion comes from the file. For a translation the chosen
    /// translator is asked for a title, but only after this button is pressed.
    fn propose_name(&mut self) -> Task<Message> {
        let Some(m) = self.work.current() else {
            return Task::none();
        };
        let config = translation_config(&self.session, m);
        let (from, to) = (m.from, m.to);
        let source = PathBuf::from(format!("{}.txt", safe_name(&m.title)));
        let Some(Dialog::Save(s)) = &mut self.work.dialog else {
            return Task::none();
        };
        if s.naming.is_some() {
            return Task::none();
        }
        if !s.translated || s.name.trim() != s.proposed || config.is_err() {
            s.name = s.proposed.clone();
            return Task::none();
        }
        let (Ok(config), Some(db)) = (config, &self.session.engine.profile) else {
            return Task::none();
        };
        let token = Arc::new(Control::default());
        s.naming = Some(token.clone());
        s.error = None;
        let root = db.root.clone();
        let worker = token.clone();
        self.session.inspections += 1;
        Task::perform(
            io_job(move || {
                crate::translate::filename::suggest(&root, &config, &source, from, to, &worker)
            }),
            move |r| Message::Work(Event::Proposed(token.clone(), r.and_then(|v| v))),
        )
    }
}

/// "Утро (2).ru.srt" and "Утро.ru (2).srt" are both called "Утро".
fn result_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut name = stem.as_ref();
    if let Some((rest, n)) = name.strip_suffix(')').and_then(|s| s.rsplit_once(" ("))
        && n.bytes().all(|c| c.is_ascii_digit())
    {
        name = rest;
    }
    name.rsplit_once('.')
        .filter(|(_, code)| crate::CODES.contains(code))
        .map_or(name, |(title, _)| title)
        .to_owned()
}
#[test]
fn names_of_results_lose_the_language_and_the_number() {
    for (file, name) in [
        ("Утро.ru.srt", "Утро"),
        ("Утро.ru (2).srt", "Утро"),
        ("Часть 2.5.txt", "Часть 2.5"),
    ] {
        assert_eq!(result_name(Path::new(file)), name);
    }
}
