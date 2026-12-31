//! Everything the user can do with a material and every background answer.
use super::{
    reader::{Pages, letters},
    run::{Once, Ready, take, video_note},
    *,
};
use crate::{
    Action, App, Message, Page,
    diagnostics::Area,
    download::{self, Caption, Catalog, Link},
    source,
};
use iced::{Task, widget::text_editor};
use std::time::Duration;

#[derive(Clone)]
pub(crate) enum Event {
    // Adding
    Url(String),
    Submit,
    Paste,
    Pasted(Option<String>),
    Browse,
    Picked(Option<PathBuf>),
    Dropped(PathBuf),
    Hover(bool),
    Opened(i64, Arc<Control>, Result<Arc<Opened>, String>),
    Checked(i64, Arc<Control>, Result<Arc<Catalog>, &'static str>),
    Cover(i64, Option<Arc<Vec<u8>>>),
    // List
    Select(i64),
    Search(String),
    Filter(Filter),
    More,
    List,
    /// Show or hide the list beside the material.
    Panel,
    /// Stages of the next link, chosen before it is added.
    Chain(Stage, bool),
    // The open material
    Clip(Stage),
    Menu,
    Home,
    Read(u64, Result<Arc<Pages>, String>),
    Counted(i64, Stage, i64, Option<usize>),
    MoreText,
    Copy(bool),
    What(usize),
    Quality(Stream),
    MainAudio(Stream),
    Multi(bool),
    Track(Stream),
    Caption(Caption),
    Ext(&'static str),
    Processing,
    Convert(convert::Change),
    Name(String),
    Folder,
    FolderPicked(i64, Option<PathBuf>),
    Want(Stage, bool),
    Language(&'static str),
    TextFormat(Format),
    Unit(&'static str),
    Model(&'static str),
    Engine(&'static str),
    Threads(u32),
    AudioTrack(Option<usize>),
    Remember(bool),
    From(&'static str),
    To(&'static str),
    Style(&'static str),
    TranslateTitle(bool),
    Format(Format),
    Charset(&'static str),
    Instruction(text_editor::Action),
    ResizeInstruction(f32),
    // Running
    Launch,
    Stop,
    Unqueue,
    Restart,
    Retry,
    SignIn(&'static str),
    Anonymous,
    Redo(Stage),
    /// Read the formats of the link again.
    Recheck,
    Quick(usize),
    Add(Stage),
    Prepared(i64, Arc<Control>, Once<Result<Ready, String>>),
    Tick,
    // Files and dialogs
    Remove(i64),
    Erase,
    RemoveEntry,
    Undo,
    Forget,
    Expire(u64),
    Deleted(Box<(usize, i64, bool)>, Result<(), &'static str>),
    Open(PathBuf),
    Reveal(PathBuf),
    Opening(Result<(), &'static str>),
    Info,
    FindSource,
    PickSource,
    SourcePicked(i64, Option<PathBuf>),
    Found(i64, PathBuf, Result<(), String>),
    SaveAs,
    SaveName(String),
    SaveWhat(bool),
    SaveFormat(Format),
    SaveNow,
    Exported(Result<PathBuf, String>),
    Propose,
    Proposed(Arc<Control>, Result<String, &'static str>),
    CloseDialog,
    Help,
    Main,
    FocusSearch,
}
// Addresses, names and the instruction never reach a log.
impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Work")
    }
}
#[derive(Debug)]
pub(crate) struct Opened {
    media: Option<Arc<speech::Media>>,
    print: [u8; 32],
}
impl Event {
    /// Answers of background work that must arrive before the window closes.
    pub fn answer(&self) -> bool {
        matches!(
            self,
            Self::Opened(..)
                | Self::Checked(..)
                | Self::Prepared(..)
                | Self::Deleted(..)
                | Self::Found(..)
                | Self::Exported(..)
                | Self::Proposed(..)
                | Self::Counted(..)
        )
    }
}
pub(crate) const SEARCH: &str = "opvid-search";
pub(crate) const URL: &str = "opvid-url";

fn links(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for word in text.split_whitespace() {
        // Two links can be pasted without a space between them.
        let lower = word.to_ascii_lowercase();
        let mut starts: Vec<usize> = lower
            .match_indices("http")
            .map(|(i, _)| i)
            .filter(|i| {
                let rest = &lower[*i..];
                (rest.starts_with("http://") || rest.starts_with("https://"))
                    && (*i == 0 || !matches!(lower.as_bytes()[i - 1], b'=' | b'/' | b'%' | b'&'))
            })
            .collect();
        if starts.first() != Some(&0) {
            starts.insert(0, 0);
        }
        starts.push(word.len());
        found.extend(starts.windows(2).map(|w| word[w[0]..w[1]].to_owned()));
    }
    found
}
#[test]
fn several_links_are_split_but_addresses_inside_parameters_stay_whole() {
    assert_eq!(
        links("https://a.org/1https://b.org/2 http://c.org/?u=https://d.org/3\nx"),
        [
            "https://a.org/1",
            "https://b.org/2",
            "http://c.org/?u=https://d.org/3",
            "x"
        ]
    );
}
pub(crate) fn site(link: &Link) -> &'static str {
    let host = link.host().trim_end_matches('.');
    [
        ("youtube.com", "YouTube"),
        ("vkvideo.ru", "VK Видео"),
        ("vk.com", "VK Видео"),
        ("rutube.ru", "Rutube"),
        ("ok.ru", "ОК"),
        ("odnoklassniki.ru", "ОК"),
        ("facebook.com", "Facebook"),
        ("fb.watch", "Facebook"),
        ("twitch.tv", "Twitch"),
        ("dailymotion.com", "Dailymotion"),
        ("dai.ly", "Dailymotion"),
        ("vimeo.com", "Vimeo"),
        ("reddit.com", "Reddit"),
        ("redd.it", "Reddit"),
        ("tiktok.com", "TikTok"),
        ("instagram.com", "Instagram"),
        ("tmz.com", "TMZ"),
        ("x.com", "X"),
        ("twitter.com", "X"),
    ]
    .into_iter()
    .find(|(domain, _)| {
        host.strip_suffix(*domain)
            .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
    })
    .map_or("Сайт", |(_, name)| name)
}

impl App {
    /// Save one material. A failure is shown once in the window.
    pub(crate) fn keep(&mut self, id: i64) {
        let Some(m) = self.work.get(id) else { return };
        let saved = self
            .session
            .engine
            .profile
            .as_ref()
            .is_some_and(|db| db.save_material(id, &m.encode()).is_ok());
        if !saved {
            self.session.engine.warning =
                Some("Список материалов не сохраняется. Проверьте свободное место на диске.");
        }
    }
    pub(crate) fn say(&mut self, text: impl Into<String>) -> Task<Message> {
        // The deletion that can still be undone is finished first.
        let expired = self.finish_deletion();
        let serial = self.work.say(text, false);
        Task::batch([expired, expire(serial, 2600)])
    }
    fn add(&mut self, mut m: Material) -> Result<i64, &'static str> {
        const ERROR: &str = "Не удалось сохранить материал. Проверьте доступ к профилю.";
        let db = self.session.engine.profile.as_ref().ok_or(ERROR)?;
        let link = m.link.as_deref().and_then(crate::vault::link::seal);
        let (id, created) = db
            .add_material(&m.encode(), link.as_deref(), None)
            .map_err(|_| ERROR)?;
        m.id = id;
        m.created = created;
        if let Ok(days) = db.days() {
            self.work.days = days;
        }
        self.work.items.insert(0, m);
        self.work.filter = Filter::All;
        self.work.search.clear();
        Ok(id)
    }
    pub(crate) fn add_links(&mut self, text: &str) -> Task<Message> {
        let mut tasks = vec![];
        let mut wrong = None;
        let mut added = vec![];
        for address in links(text).into_iter().take(50) {
            // The link is still in the field: the same button does not add it twice.
            let known = self.work.added.iter().find(|(a, _)| *a == address);
            if let Some(id) = known.map(|k| k.1).filter(|id| self.work.get(*id).is_some()) {
                added.push((address, id));
                tasks.push(self.select(id));
                wrong = Some("Эта ссылка уже в списке");
                continue;
            }
            let link = match Link::parse(&address) {
                Ok(link) => link,
                Err(e) => {
                    wrong = Some(e);
                    continue;
                }
            };
            let mut m = Material::new(Kind::Link, &self.session.prefs);
            m.title = "Новая ссылка".into();
            m.site = site(&link).into();
            m.link = Some(address.clone());
            let [text, translation] = self.work.chain;
            m.want = [true, text || translation, translation];
            match self.add(m) {
                Ok(id) => {
                    added.push((address, id));
                    tasks.push(self.inspect(id, false));
                    self.work.selected = Some(id);
                    self.work.clip = Stage::Video;
                    self.show_work();
                }
                Err(e) => wrong = Some(e),
            }
        }
        if !added.is_empty() {
            self.work.added = added;
        }
        if let Some(e) = wrong {
            tasks.push(self.say(e));
        }
        Task::batch(tasks)
    }
    pub(crate) fn add_file(&mut self, path: PathBuf) -> Task<Message> {
        let Ok(path) = std::path::absolute(path) else {
            return self.say("Не удалось определить путь к файлу.");
        };
        let Some(kind) = source::Kind::of(&path) else {
            return self
                .say("Формат не поддерживается. Выберите видео, аудио, текст или субтитры.");
        };
        // The same file opens its existing material.
        if let Some(id) = self
            .work
            .items
            .iter()
            .find(|m| m.kind != Kind::Link && m.source.as_ref() == Some(&path))
            .map(|m| m.id)
        {
            return self.select(id);
        }
        let prefs = &self.session.prefs;
        let mut m = Material::new(
            if kind.is_document() {
                Kind::Doc
            } else {
                Kind::Media
            },
            prefs,
        );
        m.title = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        m.name = m.title.clone();
        m.site = "Файл с диска".into();
        m.author = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase();
        if kind.is_document() {
            m.want[2] = true;
            let from = crate::document_language(&path);
            m.set_from(from);
            m.to = crate::engine::target_language(from, prefs.target);
        } else {
            m.want[1] = true;
            if kind == source::Kind::Audio {
                let language = prefs.audio;
                m.set_language(language);
                m.to = crate::engine::target_language(language, prefs.target);
            }
        }
        m.source = Some(path);
        match self.add(m) {
            Ok(id) => {
                let read = self.open_source(id);
                Task::batch([self.select(id), read])
            }
            Err(e) => self.say(e),
        }
    }
    /// Backfill a page of older local videos one at a time, without hashing them.
    pub(crate) fn history_previews(&self, offset: usize) -> Task<Message> {
        self.work
            .filtered()
            .into_iter()
            .skip(offset)
            .take(PAGE)
            .filter(|m| m.checking.is_none())
            .fold(Task::none(), |tasks, m| {
                tasks.chain(m.local_preview(Arc::default()))
            })
    }

    /// Read the user's file in the background: streams, length and hash.
    pub(crate) fn open_source(&mut self, id: i64) -> Task<Message> {
        let Some(m) = self.work.get_mut(id) else {
            return Task::none();
        };
        let Some(path) = m.source.clone() else {
            return Task::none();
        };
        let doc = m.kind == Kind::Doc;
        let token = Arc::new(Control::default());
        m.checking = Some(token.clone());
        m.faults[0] = None;
        self.session.inspections += 1;
        let done = token.clone();
        let preview = m.local_preview(token.clone());
        let inspect = Task::perform(
            crate::desktop::probe_job(move || {
                let file = source::open(path)?;
                if doc {
                    let print = crate::profile::file_hash(&file.path)
                        .map_err(|_| "Не удалось прочитать файл.")?;
                    return Ok(Arc::new(Opened { media: None, print }));
                }
                let media = speech::inspect(&file, &token)?;
                Ok(Arc::new(Opened {
                    print: media.fingerprint,
                    media: Some(Arc::new(media)),
                }))
            }),
            move |r: Result<Result<_, &'static str>, _>| {
                Message::Work(Event::Opened(
                    id,
                    done.clone(),
                    r.and_then(|v| v).map_err(String::from),
                ))
            },
        );
        Task::batch([inspect, preview])
    }
    fn show_work(&mut self) {
        self.work.menu = false;
        self.work.remembered = false;
        self.work.processing = false;
        self.work.multi = false;
        self.work.list = false;
        self.work.dialog = None;
        if self.session.page != Page::Task {
            self.leave_settings();
        }
    }
    pub(crate) fn select(&mut self, id: i64) -> Task<Message> {
        self.flush_instruction();
        let Some(m) = self.work.get(id) else {
            return Task::none();
        };
        let clip = self.work.best_clip(m);
        // Formats of an unfinished link are not stored, look them up once more.
        let refresh = m.kind == Kind::Link
            && m.made[0].is_none()
            && m.want[0]
            && m.picks.info.is_none()
            && m.checking.is_none()
            && m.faults[0].is_none()
            && m.link.is_some();
        let measure = m.kind == Kind::Media
            && m.media.is_none()
            && m.checking.is_none()
            && m.faults[0].is_none()
            && self.work.running(id).is_none();
        self.work.selected = Some(id);
        self.work.clip = clip;
        self.show_work();
        let check = if refresh {
            self.inspect(id, false)
        } else if measure {
            self.open_source(id)
        } else {
            Task::none()
        };
        Task::batch([check, self.read_text(false)])
    }
    pub(super) fn select_near(&mut self, index: usize) -> Task<Message> {
        let next = self
            .work
            .items
            .get(index.min(self.work.items.len().saturating_sub(1)))
            .map(|m| m.id);
        self.work.selected = None;
        match next {
            Some(id) => {
                let list = self.work.list;
                let task = self.select(id);
                self.work.list = list;
                task
            }
            None => self.read_text(true),
        }
    }
    /// The formats that the access check on the YouTube page has already read.
    pub(crate) fn use_catalog(&mut self, id: i64, info: Arc<Catalog>) -> Task<Message> {
        let Some(m) = self.work.get_mut(id) else {
            return self.say("Материал уже удалён.");
        };
        if m.checking.is_none() && m.made[0].is_none() {
            m.faults[0] = None;
            let read = self.catalog(id, info);
            let open = self.select(id);
            self.work.clip = Stage::Video;
            return Task::batch([read, open]);
        }
        self.select(id)
    }
    fn catalog(&mut self, id: i64, info: Arc<Catalog>) -> Task<Message> {
        let url = info.cover_url();
        let running = self.work.running(id).is_some();
        let Some(m) = self.work.get_mut(id) else {
            return Task::none();
        };
        m.access = match info.access.mode {
            "Браузер" => format!("со входом из {}", info.access.browser),
            "Файл cookies" => "со входом из файла cookies".into(),
            _ => "без входа в аккаунт".into(),
        };
        let fresh = m.name.is_empty() || m.name == m.title;
        m.title = info.title.trim().to_owned();
        if m.title.is_empty() {
            m.title = "Без названия".into();
        }
        if fresh {
            m.name = safe_name(&m.title);
        }
        m.author = info.author.clone();
        m.duration = Some(info.duration).filter(|d| *d > 0);
        let mut picks = Selection::recommended(info);
        if m.kept != Kept::default() {
            m.kept.apply(&mut picks);
        }
        if !running {
            m.picks = picks;
            m.follow_output();
        }
        let cover = m.cover.is_none();
        self.keep(id);
        match url.filter(|_| cover) {
            Some(url) => Task::perform(
                crate::desktop::probe_job(move || download::fetch_cover(url)),
                move |r| Message::Work(Event::Cover(id, r.ok().flatten().map(Arc::new))),
            ),
            None => Task::none(),
        }
    }
    /// Change the settings of the open material unless they are fixed by a running stage.
    fn change(&mut self, stage: Stage, edit: impl FnOnce(&mut Material)) {
        let Some(id) = self.work.selected else { return };
        if self
            .work
            .running(id)
            .is_some_and(|a| a.stage as usize >= stage as usize || stage != Stage::Video)
        {
            return;
        }
        if let Some(m) = self.work.get_mut(id) {
            edit(m);
            self.keep(id);
        }
    }
    fn translation_change(&mut self, edit: impl FnOnce(&mut Material)) -> Task<Message> {
        self.change(Stage::Translation, |m| {
            let before = (m.from, m.to, m.style);
            edit(m);
            if (m.from, m.to, m.style) != before {
                m.saved = None;
                m.faults[2] = None;
            }
        });
        self.read_text(true)
    }
    pub(crate) fn work_event(&mut self, event: Event) -> Task<Message> {
        use Event as E;
        let id = self.work.selected;
        match event {
            E::Url(s) => {
                self.work.url = s.chars().take(8193).collect();
                if self.work.url.is_empty() {
                    self.work.added.clear();
                }
            }
            // The link stays in the field, so it is visible what has been added.
            E::Submit => {
                let text = self.work.url.clone();
                if text.trim().is_empty() {
                    return self.work_event(E::Paste);
                }
                return self.add_links(&text);
            }
            E::Paste => {
                return iced::clipboard::read().map(|v| Message::Work(E::Pasted(v)));
            }
            E::Pasted(text) => {
                let found: Vec<String> = links(text.as_deref().unwrap_or_default())
                    .into_iter()
                    .filter(|s| Link::parse(s).is_ok())
                    .collect();
                if found.is_empty() {
                    return self.say("В буфере нет ссылки на видео");
                }
                self.work.url = found.join(" ").chars().take(8193).collect();
                return self.add_links(&found.join(" "));
            }
            E::Browse if !self.choosing => {
                self.choosing = true;
                return Task::perform(crate::desktop::choose(), |p| Message::Work(E::Picked(p)));
            }
            E::Browse => {}
            E::Picked(path) => {
                self.choosing = false;
                if let Some(path) = path {
                    return self.add_file(path);
                }
            }
            E::Dropped(path) => {
                self.work.dragging = false;
                return self.add_file(path);
            }
            E::Hover(on) => self.work.dragging = on,
            E::Opened(id, token, result) => {
                self.session.inspections = self.session.inspections.saturating_sub(1);
                self.session.engine.log.result(Area::Source, &result);
                let Some(m) = self.work.get_mut(id).filter(|m| m.waits(&token)) else {
                    return Task::none();
                };
                m.checking = None;
                match result {
                    Ok(file) => {
                        m.print = Some(file.print);
                        if let Some(media) = &file.media {
                            m.duration = media.duration.map(|ms| ms.div_ceil(1000));
                            m.silent = media.tracks.is_empty();
                            m.media = Some(media.clone());
                            if m.silent {
                                m.want = [true, false, false];
                            }
                            if !media.installed.engines.contains(&m.speech.engine)
                                && !m.speech.is_tinyasr()
                                && let Some(&engine) = media.installed.engines.first()
                            {
                                m.speech.choose_engine(engine);
                            }
                        }
                    }
                    Err(e) => {
                        m.faults[0] = Some(e);
                        // The reason and "Найти исходный файл" are on the first clip.
                        if self.work.selected == Some(id) {
                            self.work.clip = Stage::Video;
                        }
                    }
                }
                self.keep(id);
                return self.pump();
            }
            E::Checked(id, token, result) => {
                self.session.inspections = self.session.inspections.saturating_sub(1);
                self.session.engine.log.result(Area::Link, &result);
                let asked = self.work.asked.take_if(|a| *a == id).is_some();
                let Some(m) = self.work.get_mut(id).filter(|m| m.waits(&token)) else {
                    return Task::none();
                };
                m.checking = None;
                let ready = m.made[0].is_some();
                let cover = !ready && m.output() == 4;
                // A refreshed catalog must never substitute a video for a thumbnail.
                let result = match result {
                    Ok(info) if cover && !info.cover => Err("У этого видео нет обложки"),
                    other => other,
                };
                let task = match result {
                    Ok(info) => {
                        let read = self.catalog(id, info);
                        if asked {
                            Task::batch([read, self.say("Форматы обновлены")])
                        } else {
                            read
                        }
                    }
                    // The downloaded file does not depend on the site any more.
                    Err(e) if ready => self.say(e),
                    Err(e) => {
                        m.faults[0] = Some(e.into());
                        m.want[0] = true;
                        if m.title == "Новая ссылка" {
                            m.title = m
                                .link
                                .as_deref()
                                .and_then(|l| Link::parse(l).ok())
                                .map(|l| l.host().trim_start_matches("www.").to_owned())
                                .unwrap_or_default();
                        }
                        self.work.queue.retain(|q| *q != id);
                        self.keep(id);
                        if cover && self.work.selected != Some(id) {
                            self.say(e)
                        } else {
                            Task::none()
                        }
                    }
                };
                return Task::batch([task, self.pump()]);
            }
            E::Cover(id, Some(bytes)) => {
                if let Some(m) = self.work.get_mut(id)
                    && let Some(handle) = download::decode_cover(&bytes)
                {
                    m.cover = Some(handle);
                    if let Some(db) = &self.session.engine.profile {
                        let _ = db.save_cover(id, &bytes);
                    }
                }
            }
            E::Cover(_, None) => {}
            E::Select(id) => return self.select(id),
            E::Search(s) => {
                self.work.search = s;
                self.work.visible = PAGE;
            }
            E::Filter(f) => {
                self.work.filter = f;
                self.work.visible = PAGE;
            }
            E::More => {
                let offset = self.work.visible;
                self.work.visible += PAGE;
                return self.history_previews(offset);
            }
            E::List => self.work.list = !self.work.list,
            E::Panel => {
                let away = self.session.page != Page::Task;
                if away {
                    self.leave_settings();
                }
                if crate::view::single(self.viewport) {
                    self.work.list = away || !self.work.list;
                } else {
                    self.work.panel = away || !self.work.panel;
                    self.keep_layout();
                }
            }
            E::Chain(stage, on) => {
                let [text, translation] = &mut self.work.chain;
                match stage {
                    Stage::Video => {}
                    Stage::Text => {
                        *text = on;
                        *translation &= on;
                    }
                    Stage::Translation => {
                        *translation = on;
                        *text |= on;
                    }
                }
                self.keep_layout();
            }
            E::Clip(stage) => {
                self.work.clip = stage;
                self.work.menu = false;
                return self.read_text(false);
            }
            E::Menu => self.work.menu = !self.work.menu,
            E::Home => {
                self.flush_instruction();
                self.work.selected = None;
                self.work.clip = Stage::Video;
                self.work.reader.clear();
                // Keep any new, unsubmitted input in the link field.
                if links(&self.work.url)
                    .iter()
                    .all(|url| self.work.added.iter().any(|(added, _)| added == url))
                {
                    self.work.url.clear();
                    self.work.added.clear();
                }
                self.show_work();
            }
            E::Read(serial, result) => {
                self.text_read(serial, result);
                // Results of earlier versions come without the size of the text.
                if let Some(m) = self.work.current() {
                    let blank = |s: &Stage| {
                        m.made[*s as usize]
                            .as_ref()
                            .is_some_and(|f| !f.note.contains(" знак"))
                    };
                    let id = m.id;
                    let stages = [Stage::Text, Stage::Translation];
                    return Task::batch(
                        stages
                            .iter()
                            .filter(|s| blank(s))
                            .map(|s| self.count_text(id, *s)),
                    );
                }
            }
            E::Counted(id, stage, job, Some(n)) => {
                if let Some(m) = self.work.get_mut(id)
                    && let Some(made) = m.made[stage as usize].as_mut().filter(|f| f.job == job)
                    && !made.note.contains(" знак")
                {
                    let size = format!("{} {}", grouped(n), letters(n));
                    made.note = if made.note.is_empty() {
                        size
                    } else {
                        format!("{}, {size}", made.note)
                    };
                    self.keep(id);
                }
            }
            E::Counted(..) => {}
            E::MoreText => self.work.reader.more(),
            E::Copy(translated) => {
                let text = self.work.reader.text(translated);
                if text.is_empty() {
                    return Task::none();
                }
                let said = self.say(if translated {
                    "Перевод скопирован"
                } else {
                    "Текст скопирован"
                });
                return Task::batch([iced::clipboard::write(text), said]);
            }
            E::What(kind) => {
                let mut wrong = false;
                self.change(Stage::Video, |m| {
                    if m.picks.info.is_some() {
                        wrong = m.picks.choose(OUTPUTS[kind.min(4)]).is_err();
                    } else {
                        m.kept.kind = kind.min(4);
                    }
                    m.follow_output();
                });
                if wrong {
                    return self.say("Для этого видео такой вариант недоступен");
                }
            }
            E::Quality(v) => self.change(Stage::Video, |m| {
                let _ = m.picks.select_video(v);
            }),
            E::MainAudio(a) => self.change(Stage::Video, |m| {
                let list = &mut m.picks.audio;
                if let Some(i) = list.iter().position(|t| *t == a) {
                    list.swap(0, i);
                } else if list.is_empty() {
                    list.push(a);
                } else {
                    list[0] = a;
                }
            }),
            E::Multi(on) => {
                self.work.multi = on;
                if !on {
                    self.change(Stage::Video, |m| m.picks.audio.truncate(1));
                }
            }
            E::Track(a) => self.change(Stage::Video, |m| {
                if m.picks.audio.first() != Some(&a) {
                    let _ = m.picks.toggle_track(a);
                }
            }),
            E::Caption(c) => self.change(Stage::Video, |m| {
                let _ = m.picks.select_caption(c);
                m.follow_output();
            }),
            E::Ext(ext) => self.change(Stage::Video, |m| {
                let _ = m.picks.set_extension(ext);
            }),
            E::Processing => self.work.processing = !self.work.processing,
            E::Convert(change) => {
                self.change(Stage::Video, |m| m.conversion = m.conversion.with(change));
            }
            E::Name(name) => self.change(Stage::Video, |m| {
                m.name = name.chars().take(180).collect();
            }),
            E::Folder if !self.choosing => {
                let Some(m) = self.work.current() else {
                    return Task::none();
                };
                self.choosing = true;
                let id = m.id;
                let dir = run::folder(m, Stage::Video, &self.session.prefs);
                return Task::perform(crate::desktop::choose_folder(dir), move |p| {
                    Message::Work(E::FolderPicked(id, p))
                });
            }
            E::Folder => {}
            E::FolderPicked(id, path) => {
                self.choosing = false;
                if let Some(path) = path
                    && let Some(m) = self.work.get_mut(id)
                {
                    m.folder = Some(path);
                    self.keep(id);
                }
            }
            E::Want(stage, on) => return self.want(stage, on),
            E::Language(v) => {
                self.change(Stage::Text, |m| {
                    m.set_language(v);
                    m.saved = None;
                });
            }
            E::TextFormat(v) => self.change(Stage::Text, |m| m.text_format = v),
            E::Unit(v) => self.change(Stage::Text, |m| m.speech.unit = v),
            E::Model(v) => self.change(Stage::Text, |m| {
                m.speech.choose_model(v);
                if !m.speech.is_tinyasr()
                    && let Some(media) = &m.media
                    && !media.installed.engines.contains(&m.speech.engine)
                    && let Some(&engine) = media.installed.engines.first()
                {
                    m.speech.choose_engine(engine);
                }
            }),
            E::Engine(v) => self.change(Stage::Text, |m| m.speech.choose_engine(v)),
            E::Threads(v) => self.change(Stage::Text, |m| m.speech.threads = v),
            E::AudioTrack(track) => self.change(Stage::Text, |m| {
                m.track = track;
                let language =
                    track.and_then(|i| m.media.as_ref()?.tracks.get(i)?.spoken_language());
                if let Some(language) = language {
                    m.set_language(language);
                }
            }),
            E::Remember(on) => {
                self.work.remembered = on;
                if on && let Some(m) = self.work.current() {
                    let mut prefs = self.session.prefs.clone();
                    prefs.speech = m.speech;
                    prefs.format = m.text_format;
                    let audio = m
                        .media_path()
                        .and_then(source::Kind::of)
                        .is_some_and(|k| k == source::Kind::Audio)
                        || m.output() == 2;
                    if audio {
                        prefs.audio = m.language;
                    } else {
                        prefs.video = m.language;
                    }
                    if self.save_prefs(prefs) {
                        return self.say("Параметры распознавания запомнены");
                    }
                    self.work.remembered = false;
                }
            }
            E::From(v) => return self.translation_change(|m| m.set_from(v)),
            E::To(v) => {
                return self.translation_change(|m| {
                    if m.from == v {
                        m.from = m.to;
                    }
                    m.to = v;
                });
            }
            E::Style(v) => return self.translation_change(|m| m.style = v),
            E::TranslateTitle(v) => return self.translation_change(|m| m.translate_title = v),
            E::Format(v) => return self.translation_change(|m| m.format = v),
            E::Charset(v) => return self.translation_change(|m| m.charset = v),
            E::ResizeInstruction(height) => {
                self.work.instruction_height = height.round().clamp(
                    MIN_INSTRUCTION_HEIGHT,
                    (self.viewport.height - 160.).max(MIN_INSTRUCTION_HEIGHT),
                );
            }
            E::Instruction(action) => {
                let edited = action.is_edit();
                let limit = crate::vault::instruction::LIMIT;
                if let text_editor::Action::Edit(text_editor::Edit::Paste(text)) = &action
                    && self.work.instruction.text().chars().count() + text.chars().count() > limit
                {
                    return self.say(format!(
                        "Инструкция может быть до {} знаков",
                        grouped(limit)
                    ));
                }
                if let text_editor::Action::Edit(text_editor::Edit::Insert(_)) = &action
                    && self.work.instruction.text().trim_end().chars().count() >= limit
                {
                    return Task::none();
                }
                self.work.instruction.perform(action);
                if edited {
                    let text = self.work.instruction.text();
                    if let Some(m) = self.work.current_mut() {
                        m.saved = None;
                    }
                    return self.edit_instruction(text.trim_end().to_owned());
                }
            }
            E::Launch => {
                if let Some(id) = id {
                    return self.launch(id);
                }
            }
            E::Main => return self.main_action(),
            E::Stop => {
                if let Some(id) = id {
                    return self.stop_material(id);
                }
            }
            E::Unqueue => {
                if let Some(id) = id {
                    self.work.queue.retain(|q| *q != id);
                }
            }
            E::Restart => {
                if let Some(id) = id {
                    if let Some(m) = self.work.get_mut(id) {
                        m.saved = None;
                        m.faults[2] = None;
                    }
                    self.keep(id);
                    return self.launch(id);
                }
            }
            E::Retry => {
                let Some(m) = self.work.current() else {
                    return Task::none();
                };
                if m.faults[0].is_none() {
                    return self.launch(m.id);
                }
                let id = m.id;
                return if m.kind == Kind::Link {
                    self.inspect(id, false)
                } else {
                    self.open_source(id)
                };
            }
            E::Recheck => {
                self.work.menu = false;
                let Some(m) = self.work.current() else {
                    return Task::none();
                };
                if self.work.running(m.id).is_some() {
                    return self.say("Сначала остановите задачу");
                }
                let id = m.id;
                self.work.clip = Stage::Video;
                self.work.asked = Some(id);
                return self.inspect(id, false);
            }
            E::Anonymous => {
                if let Some(id) = id {
                    return self.inspect(id, true);
                }
            }
            E::SignIn(browser) => {
                let mut prefs = self.session.prefs.clone();
                prefs.access = download::Access {
                    mode: download::MODES[1],
                    browser,
                    file: None,
                };
                if self.save_prefs(prefs)
                    && let Some(id) = id
                {
                    return self.inspect(id, false);
                }
            }
            E::Redo(stage) => {
                self.work.menu = false;
                let Some(id) = id.filter(|id| self.work.running(*id).is_none()) else {
                    return self.say("Сначала остановите задачу");
                };
                let last = self.session.engine.jobs.iter().map(|j| j.id).max();
                if let Some(m) = self.work.get_mut(id) {
                    if stage == Stage::Video && m.link.is_none() {
                        return self.say("Ссылка не сохранилась. Вставьте её ещё раз");
                    }
                    let i = stage as usize;
                    m.made[i] = None;
                    m.faults[i] = None;
                    m.want[i] = true;
                    m.redone = last.unwrap_or(m.redone);
                    if stage == Stage::Translation {
                        m.saved = None;
                    }
                }
                self.work.clip = stage;
                self.keep(id);
                let check = if stage == Stage::Video {
                    self.inspect(id, false)
                } else {
                    Task::none()
                };
                return Task::batch([check, self.read_text(true)]);
            }
            E::Quick(kind) => return self.quick(kind),
            E::Add(stage) => {
                let task = self.want(stage, true);
                self.work.clip = stage;
                return Task::batch([task, self.read_text(true)]);
            }
            E::Prepared(id, token, cell) => {
                let current = self
                    .work
                    .running(id)
                    .is_some_and(|a| Arc::ptr_eq(&a.token, &token));
                if current && let Some(ready) = take(&cell) {
                    return self.enqueue(ready);
                }
            }
            E::Tick => {
                if let Some(a) = &mut self.work.active {
                    a.glide();
                }
            }
            other => return self.file_event(other),
        }
        Task::none()
    }
    /// The switch on a clip. A stage that has not started yet can still be
    /// switched while an earlier one is running.
    fn want(&mut self, stage: Stage, on: bool) -> Task<Message> {
        let Some(id) = self.work.selected else {
            return Task::none();
        };
        if self
            .work
            .running(id)
            .is_some_and(|a| a.stage as usize >= stage as usize)
        {
            return Task::none();
        }
        let Some(m) = self.work.get_mut(id) else {
            return Task::none();
        };
        let i = stage as usize;
        let mut said = None;
        m.want[i] = on;
        if !on {
            m.faults[i] = None;
        }
        let read = m.text_path().is_some();
        let loaded = m.media_path().is_some();
        if on {
            if stage == Stage::Translation && !read && !m.absent(Stage::Text) && !m.want[1] {
                m.want[1] = true;
                said = Some("Текст тоже включён: перевод делается по нему");
            }
            // The text of a link comes from its file.
            if stage != Stage::Video && m.kind == Kind::Link && !loaded && !read {
                m.want[0] = true;
            }
        } else {
            let before = m.want;
            if stage == Stage::Video && !loaded && !read {
                m.want = [false; 3];
            }
            if stage == Stage::Text && !read {
                m.want[2] = false;
            }
            if m.want != before {
                said = Some(if stage == Stage::Video {
                    "Остальные этапы тоже выключены: им нужен файл"
                } else {
                    "Перевод тоже выключен: ему нужен текст"
                });
            }
        }
        // The next link starts with the same stages.
        let chain =
            (m.kind == Kind::Link && stage != Stage::Video && !loaded && !m.absent(Stage::Text))
                .then_some([m.want[1], m.want[2]]);
        self.keep(id);
        if let Some(chain) = chain
            && chain != self.work.chain
        {
            self.work.chain = chain;
            self.keep_layout();
        }
        let read = self.read_text(true);
        match said {
            Some(text) => Task::batch([read, self.say(text)]),
            None => read,
        }
    }
    pub(crate) fn keep_layout(&self) {
        if let Some(db) = &self.session.engine.profile {
            let _ = db.save_layout(self.work.panel, self.work.chain);
        }
    }
    /// The link of a removed material leaves the field with it.
    pub(super) fn forget_link(&mut self, id: i64) {
        let before = self.work.added.len();
        self.work.added.retain(|(_, i)| *i != id);
        if self.work.added.is_empty() && before > 0 {
            self.work.url.clear();
        }
    }
    /// A second material from the same link: only the cover or the subtitles.
    fn quick(&mut self, kind: usize) -> Task<Message> {
        self.work.menu = false;
        let Some(m) = self.work.current() else {
            return Task::none();
        };
        let Some(link) = m.link.clone() else {
            return self.say("Ссылка не сохранилась. Вставьте её ещё раз");
        };
        let cover = kind == 4;
        if cover
            && self.work.items.iter().any(|item| {
                item.link == m.link
                    && item.output() == 4
                    && (item.checking.is_some()
                        || self.work.running(item.id).is_some()
                        || self.work.queue.contains(&item.id))
            })
        {
            return self.say("Обложка уже в работе");
        }
        let mut new = Material::new(Kind::Link, &self.session.prefs);
        if cover {
            new.folder = m.made[0]
                .as_ref()
                .and_then(|file| file.path.parent().map(Path::to_owned))
                .or_else(|| m.folder.clone());
        }
        new.title = m.title.clone();
        new.name = m.name.clone();
        new.author = m.author.clone();
        new.site = m.site.clone();
        new.duration = m.duration;
        new.cover = m.cover.clone();
        new.access = m.access.clone();
        new.link = Some(link);
        new.want[0] = true;
        new.kept.kind = kind;
        let info = m.picks.info.clone().filter(|_| !m.picks.stale);
        if let Some(info) = info {
            let mut picks = Selection::recommended(info);
            if picks.choose(OUTPUTS[kind.min(4)]).is_err() {
                return self.say(if kind == 3 {
                    "У этого видео нет субтитров"
                } else {
                    "У этого видео нет обложки"
                });
            }
            new.picks = picks;
            new.follow_output();
        }
        match self.add(new) {
            Ok(id) if cover => {
                let start = self.launch(id);
                if self.work.running(id).is_some()
                    || self.work.get(id).is_some_and(|m| m.checking.is_some())
                {
                    Task::batch([start, self.say("Скачиваю обложку…")])
                } else {
                    start
                }
            }
            Ok(id) => self.select(id),
            Err(e) => self.say(e),
        }
    }
    /// Ctrl+Enter presses the main button of the bottom panel.
    fn main_action(&mut self) -> Task<Message> {
        if self.session.page != Page::Task || self.work.dialog.is_some() {
            return Task::none();
        }
        let Some(m) = self.work.current() else {
            return Task::none();
        };
        if m.checking.is_some()
            || self.work.running(m.id).is_some()
            || self.work.queue.contains(&m.id)
            || m.idle()
        {
            return Task::none();
        }
        let id = m.id;
        if m.faults[0].is_some() {
            return self.work_event(Event::Retry);
        }
        if m.next_stage().is_some() {
            return self.launch(id);
        }
        // The same offer as on the main button of a finished material.
        let off = |s| m.state(s, None) == State::Off;
        let event = if off(Stage::Translation) && m.text_path().is_some() {
            Event::Add(Stage::Translation)
        } else if off(Stage::Text) {
            Event::Add(Stage::Text)
        } else if let Some(path) = m.result_path(self.work.clip).or_else(|| m.main_path()) {
            Event::Reveal(path.to_owned())
        } else {
            return Task::none();
        };
        self.work_event(event)
    }
    /// Settings are saved at once. The previous values stay available for "Undo".
    pub(crate) fn save_prefs(&mut self, prefs: Preferences) -> bool {
        if prefs == self.session.prefs {
            return true;
        }
        let saved = self
            .session
            .engine
            .profile
            .as_ref()
            .is_some_and(|db| db.apply(&prefs).is_ok());
        if saved {
            let before = std::mem::replace(&mut self.session.prefs, prefs.clone());
            self.session.draft = prefs;
            if self.session.page != Page::Task {
                self.session.before.get_or_insert_with(|| before.clone());
            }
            self.error = None;
            self.sync_preferences(&before);
        } else {
            self.error = Some("Не удалось сохранить настройки. Проверьте доступ к профилю.");
        }
        saved
    }
    pub(crate) fn escape(&mut self) -> Task<Message> {
        if self.work.help {
            self.work.help = false;
        } else if self.diagnostics.confirm {
            self.diagnostics.confirm = false;
        } else if self.work.dialog.is_some() {
            return self.work_event(Event::CloseDialog);
        } else if self.work.menu {
            self.work.menu = false;
        } else if self.session.page != Page::Task {
            return self.session_action(Action::Page(Page::Task));
        } else {
            return self.work_event(Event::Url(String::new()));
        }
        Task::none()
    }
}
impl Material {
    fn local_preview(&self, token: Arc<Control>) -> Task<Message> {
        let Some(path) = self.source.as_ref().filter(|p| {
            self.kind == Kind::Media
                && self.cover.is_none()
                && source::Kind::of(p) == Some(source::Kind::Video)
        }) else {
            return Task::none();
        };
        let path = path.clone();
        let id = self.id;
        Task::perform(
            crate::desktop::probe_job(move || speech::first_frame(&path, &token)),
            move |r| Message::Work(Event::Cover(id, r.ok().flatten().map(Arc::new))),
        )
    }
    fn waits(&self, token: &Arc<Control>) -> bool {
        self.checking
            .as_ref()
            .is_some_and(|t| Arc::ptr_eq(t, token))
    }
    pub fn clip_name(&self) -> &'static str {
        if self.kind != Kind::Link {
            return "Файл";
        }
        ["Видео", "Видео без звука", "Аудио", "Субтитры", "Обложка"][self.output()]
    }
    pub fn clip_note(&self, stage: Stage, active: Option<&Active>, translator: &str) -> String {
        let state = self.state(stage, active);
        if state == State::Fault {
            return fault_label(self, stage);
        }
        if state == State::Run
            && let Some(a) = active
        {
            return a.title();
        }
        if let Some(made) = &self.made[stage as usize]
            && !made.note.is_empty()
        {
            return made.note.clone();
        }
        match stage {
            Stage::Video => match self.kind {
                Kind::Doc => "Документ с диска".into(),
                Kind::Media => "Файл с диска".into(),
                Kind::Link => video_note(self),
            },
            Stage::Text => match state {
                State::Done => format!("Готовый {}", self.author),
                State::Na if self.output() == 3 && self.kind == Kind::Link => {
                    "Не нужен, есть субтитры".into()
                }
                State::Na => "Не нужен".into(),
                State::Off => "Распознать речь".into(),
                _ => format!("{}, {}", self.language, self.text_format.label()),
            },
            Stage::Translation => match state {
                State::Na => "Не нужен".into(),
                State::Off => "Перевести текст".into(),
                State::Pause => {
                    let (done, all) = self.saved.unwrap_or_default();
                    format!("Сохранено {done} из {all}")
                }
                _ => format!("{}, {translator}", self.to),
            },
        }
    }
}
pub(crate) fn expire(serial: u64, ms: u64) -> Task<Message> {
    Task::perform(
        futures_timer::Delay::new(Duration::from_millis(ms)),
        move |()| Message::Work(Event::Expire(serial)),
    )
}
