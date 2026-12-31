//! Materials: one entry for each link or file, with its own chain
//! "video, text, translation". The engine still runs a single job at a time.
mod adopt;
mod event;
mod files;
mod keep;
mod reader;
pub(crate) mod run;
#[cfg(test)]
mod tests;

use crate::{
    Format, LANGUAGES, convert,
    download::{AUDIO, OUTPUTS, Selection, Stream},
    export::Control,
    profile::Preferences,
    provider::{Config, STYLES},
    source::Kind as FileKind,
    speech,
};
pub(crate) use event::{Event, SEARCH, URL};
pub(crate) use reader::Reader;
pub(crate) use run::Active;
pub(crate) use run::{MISSING, folder, translation_config, video_note};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Stage {
    Video,
    Text,
    Translation,
}
pub const STAGES: [Stage; 3] = [Stage::Video, Stage::Text, Stage::Translation];
impl Stage {
    pub fn label(self) -> &'static str {
        ["Видео", "Текст", "Перевод"][self as usize]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// This material cannot have the stage.
    Na,
    Off,
    Set,
    Wait,
    Run,
    Done,
    Fault,
    Pause,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Link,
    Media,
    Doc,
}
/// A file created by a finished stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub job: i64,
    pub path: PathBuf,
    pub note: String,
}
/// The chosen streams by name. They are applied again after a new inspection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub kind: usize,
    pub video: String,
    pub audio: Vec<String>,
    pub caption: Option<(String, bool)>,
    pub ext: String,
}
impl Kept {
    pub fn of(s: &Selection) -> Self {
        Self {
            kind: OUTPUTS.iter().position(|k| *k == s.kind).unwrap_or(0),
            video: s
                .video
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            audio: s.audio.iter().map(Stream::audio_label).collect(),
            caption: s.sub.as_ref().map(|c| (c.code().to_owned(), c.automatic())),
            ext: s.ext.to_owned(),
        }
    }
    /// Missing variants keep the recommended choice of the new catalog.
    pub fn apply(&self, s: &mut Selection) {
        if s.choose(OUTPUTS[self.kind.min(4)]).is_err() {
            return;
        }
        if let Some(v) = s
            .videos()
            .iter()
            .find(|v| v.to_string() == self.video)
            .cloned()
        {
            let _ = s.select_video(v);
        }
        let choices = s.choices();
        let tracks: Vec<_> = self
            .audio
            .iter()
            .filter_map(|name| choices.iter().find(|a| a.audio_label() == *name))
            .cloned()
            .collect();
        if !tracks.is_empty() && matches!(self.kind, 0 | 2) {
            s.audio = tracks;
        }
        if let Some((code, auto)) = &self.caption
            && let Some(sub) = s.info.as_ref().and_then(|c| {
                c.subs
                    .iter()
                    .find(|c| c.code() == code && c.automatic() == *auto)
                    .cloned()
            })
        {
            let _ = s.select_caption(sub);
        }
        let _ = s.set_extension(&self.ext);
    }
}
pub struct Material {
    pub id: i64,
    pub created: String,
    pub kind: Kind,
    pub link: Option<String>,
    pub title: String,
    pub author: String,
    pub site: String,
    pub duration: Option<u64>,
    /// File name without extension.
    pub name: String,
    pub folder: Option<PathBuf>,
    /// The user's own file. It is never changed or deleted.
    pub source: Option<PathBuf>,
    pub picks: Selection,
    pub kept: Kept,
    pub conversion: convert::Settings,
    pub media: Option<Arc<speech::Media>>,
    pub silent: bool,
    pub speech: speech::Settings,
    pub language: &'static str,
    pub track: Option<usize>,
    pub text_format: Format,
    pub from: &'static str,
    pub to: &'static str,
    pub style: &'static str,
    pub translate_title: bool,
    pub format: Format,
    pub charset: &'static str,
    pub want: [bool; 3],
    pub made: [Option<Made>; 3],
    pub faults: [Option<String>; 3],
    /// Translated blocks that can be continued.
    pub saved: Option<(usize, usize)>,
    pub checking: Option<Arc<Control>>,
    pub cover: Option<iced::widget::image::Handle>,
    pub access: String,
    /// Jobs up to this one were replaced by a new run and are not picked up again.
    pub redone: i64,
    /// Hash of the user's file, to recognise it in another folder.
    pub print: Option<[u8; 32]>,
}
impl Material {
    pub fn new(kind: Kind, prefs: &Preferences) -> Self {
        let format = prefs.format;
        let from = if prefs.video == "Авто" {
            "Авто"
        } else {
            prefs.video
        };
        Self {
            id: 0,
            created: String::new(),
            kind,
            link: None,
            title: String::new(),
            author: String::new(),
            site: String::new(),
            duration: None,
            name: String::new(),
            folder: None,
            source: None,
            picks: Selection::default(),
            kept: Kept::default(),
            conversion: prefs.conversion,
            media: None,
            silent: false,
            speech: prefs.speech,
            language: prefs.video,
            track: None,
            text_format: format,
            from,
            to: crate::engine::target_language(from, prefs.target),
            style: prefs.translator().style,
            translate_title: kind == Kind::Link,
            format,
            charset: "Авто",
            want: [false; 3],
            made: Default::default(),
            faults: Default::default(),
            saved: None,
            checking: None,
            cover: None,
            access: String::new(),
            redone: 0,
            print: None,
        }
    }
    pub fn output(&self) -> usize {
        if self.picks.info.is_some() {
            OUTPUTS
                .iter()
                .position(|k| *k == self.picks.kind)
                .unwrap_or(0)
        } else {
            self.kept.kind
        }
    }
    /// The stage has nothing to do for this kind of material.
    pub fn absent(&self, stage: Stage) -> bool {
        match (self.kind, stage) {
            (Kind::Link, Stage::Text) => matches!(self.output(), 1 | 3 | 4) || self.silent,
            (Kind::Link, Stage::Translation) => matches!(self.output(), 1 | 4) || self.silent,
            (Kind::Media, Stage::Text | Stage::Translation) => self.silent,
            _ => false,
        }
    }
    pub fn state(&self, stage: Stage, active: Option<&Active>) -> State {
        let i = stage as usize;
        if active.is_some_and(|a| a.material == self.id && a.stage == stage) {
            return State::Run;
        }
        if self.kind != Kind::Link && stage == Stage::Video && self.faults[0].is_some() {
            return State::Fault;
        }
        if self.made[i].is_some()
            || self.kind != Kind::Link && stage == Stage::Video
            || self.kind == Kind::Doc && stage == Stage::Text
        {
            return State::Done;
        }
        if self.absent(stage) {
            return State::Na;
        }
        if self.faults[i].is_some() {
            return State::Fault;
        }
        if !self.want[i] {
            return State::Off;
        }
        if active.is_some_and(|a| a.material == self.id) {
            State::Wait
        } else if stage == Stage::Translation && self.saved.is_some_and(|s| s.0 > 0) {
            State::Pause
        } else {
            State::Set
        }
    }
    /// Nothing is made and every stage of the link is switched off.
    pub fn idle(&self) -> bool {
        self.kind == Kind::Link && self.want == [false; 3] && self.made.iter().all(Option::is_none)
    }
    /// The position of the switch on the clip. A finished stage has none.
    pub fn switch(&self, stage: Stage, state: State) -> Option<bool> {
        if stage == Stage::Video && self.kind != Kind::Link {
            return None;
        }
        match state {
            State::Off => Some(false),
            State::Set | State::Wait | State::Fault | State::Pause => Some(true),
            State::Na | State::Run | State::Done => None,
        }
    }
    /// The next stage for the main button.
    pub fn next_stage(&self) -> Option<Stage> {
        STAGES.into_iter().find(|s| {
            matches!(
                self.state(*s, None),
                State::Set | State::Fault | State::Pause
            ) && self.want[*s as usize]
        })
    }
    /// A text file that can be translated and shown.
    pub fn text_path(&self) -> Option<&Path> {
        if self.kind == Kind::Doc {
            return self.source.as_deref();
        }
        self.made[1]
            .as_ref()
            .or(self.made[0]
                .as_ref()
                .filter(|m| FileKind::of(&m.path).is_some_and(FileKind::is_document)))
            .map(|m| m.path.as_path())
    }
    /// The media file for recognition.
    pub fn media_path(&self) -> Option<&Path> {
        match self.kind {
            Kind::Media => self.source.as_deref(),
            Kind::Link => self.made[0].as_ref().map(|m| m.path.as_path()),
            Kind::Doc => None,
        }
    }
    /// A document belongs in the text slot even when downloaded directly.
    pub fn result_path(&self, stage: Stage) -> Option<&Path> {
        match stage {
            Stage::Video => self
                .media_path()
                .filter(|p| !FileKind::of(p).is_some_and(FileKind::is_document)),
            Stage::Text => self.text_path(),
            Stage::Translation => self.made[2].as_ref().map(|m| m.path.as_path()),
        }
    }
    /// Plain text has no time marks, so only plain text can be made from it.
    pub fn formats(&self) -> &'static [Format] {
        let plain = match self.text_path() {
            Some(path) => FileKind::of(path) != Some(FileKind::Subtitles),
            None if self.output() == 3 && self.kind == Kind::Link => false,
            None => matches!(self.text_format, Format::Text | Format::TimedText),
        };
        if plain { &[Format::Text] } else { &Format::ALL }
    }
    pub fn translated_format(&self) -> Format {
        if self.formats().contains(&self.format) {
            self.format
        } else {
            Format::Text
        }
    }
    pub fn charset(&self) -> &'static str {
        if self.kind == Kind::Doc {
            self.charset
        } else {
            "Авто"
        }
    }
    pub fn config(&self, prefs: &Preferences) -> Config {
        let active = prefs.translator();
        Config {
            style: if active.fixed_style() {
                STYLES[0]
            } else {
                self.style
            },
            ..active.clone()
        }
    }
    /// The main file of the material for "Open" and "Show in folder".
    pub fn main_path(&self) -> Option<&Path> {
        self.made[0]
            .as_ref()
            .map(|m| m.path.as_path())
            .or(self.source.as_deref())
            .or(self.made.iter().flatten().next().map(|m| m.path.as_path()))
    }
    pub fn extension(&self) -> String {
        // A link that is downloaded again may still have its earlier translation.
        let known = self.kind != Kind::Link || self.made[0].is_some();
        if let Some(path) = self.main_path().filter(|_| known) {
            return path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        match self.output() {
            0 | 1 => match self.conversion.container {
                "MKV" => "mkv",
                _ => "mp4",
            },
            2 => AUDIO
                .into_iter()
                .find(|e| *e == self.picks.ext || *e == self.kept.ext)
                .unwrap_or("mp3"),
            3 => {
                if self.picks.ext == "vtt" || self.kept.ext == "vtt" {
                    "vtt"
                } else {
                    "srt"
                }
            }
            _ => "jpg",
        }
        .into()
    }
    pub fn length(&self) -> String {
        self.duration.map(clock).unwrap_or_default()
    }
    pub fn set_language(&mut self, language: &'static str) {
        self.language = language;
        self.set_from(language);
    }
    pub fn set_from(&mut self, from: &'static str) {
        let old = std::mem::replace(&mut self.from, from);
        if self.from == self.to {
            self.to = if old != "Авто" && old != from {
                old
            } else {
                crate::engine::target_language(from, self.to)
            };
        }
    }
    /// The output kind decides which later stages are possible.
    pub fn follow_output(&mut self) {
        for stage in [Stage::Text, Stage::Translation] {
            if self.absent(stage) {
                self.want[stage as usize] =
                    stage == Stage::Translation && !self.absent(Stage::Translation) && self.want[2];
            }
        }
        if self.output() == 3
            && let Some(language) = self.picks.sub.as_ref().and_then(|s| s.language())
        {
            self.set_from(language);
        }
        if matches!(self.output(), 0 | 2)
            && self.want[2]
            && self.made[1].is_none()
            && self.made[2].is_none()
        {
            self.want[1] = true;
        }
    }
    pub fn login_needed(&self) -> bool {
        self.faults[0]
            .as_deref()
            .is_some_and(crate::download::account_error)
    }
}
pub fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}
pub fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}
/// Turn a title into a file name that Windows accepts.
pub fn safe_name(title: &str) -> String {
    let name: String = title
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .take(120)
        .collect();
    let name = name.trim().trim_end_matches(['.', ' ']);
    let base = name.split('.').next().unwrap_or_default().to_uppercase();
    let reserved = matches!(base.as_str(), "" | "CON" | "AUX" | "NUL" | "PRN")
        || base.chars().count() == 4 && (base.starts_with("COM") || base.starts_with("LPT"));
    if reserved {
        format!("OPvid-{name}")
    } else {
        name.to_owned()
    }
}
pub fn code(language: &str) -> &'static str {
    LANGUAGES
        .iter()
        .position(|l| *l == language)
        .map_or("auto", |i| crate::CODES[i])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Work,
    Done,
    Bad,
}
#[derive(Clone, Debug)]
pub enum Dialog {
    Save(Saving),
    Info,
    Find,
    Erase(Erasing),
}
/// "Remove from the computer": the files that are about to disappear.
#[derive(Clone, Debug)]
pub struct Erasing {
    pub id: i64,
    pub title: String,
    pub files: Vec<PathBuf>,
    /// The material was made from the user's own file, which stays.
    pub own: bool,
}
/// The "Save as" window.
#[derive(Clone, Debug)]
pub struct Saving {
    pub name: String,
    pub proposed: String,
    pub translated: bool,
    pub format: Format,
    pub naming: Option<Arc<Control>>,
    pub error: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub undo: bool,
    serial: u64,
}
pub struct Work {
    pub items: Vec<Material>,
    pub selected: Option<i64>,
    pub clip: Stage,
    pub active: Option<Active>,
    pub queue: VecDeque<i64>,
    pub jobs: HashMap<i64, i64>,
    pub days: (String, String),
    pub url: String,
    /// Links of the field that are in the list already.
    pub added: Vec<(String, i64)>,
    /// The list beside the material is open. Narrow windows keep this choice too.
    pub panel: bool,
    /// Text and translation of the next link are switched on.
    pub chain: [bool; 2],
    pub search: String,
    pub filter: Filter,
    pub visible: usize,
    pub menu: bool,
    pub processing: bool,
    pub list: bool,
    pub help: bool,
    pub remembered: bool,
    pub multi: bool,
    pub dialog: Option<Dialog>,
    pub toast: Option<Toast>,
    pub gone: Option<(usize, Material)>,
    /// The user asked to read the formats of this material again.
    pub asked: Option<i64>,
    /// Being moved to the recycle bin right now.
    pub leaving: Vec<Material>,
    pub instruction: iced::widget::text_editor::Content,
    pub instruction_height: f32,
    pub dragging: bool,
    /// Programs and models for recognition on this computer.
    pub installed: speech::Installed,
    pub reader: Reader,
    serial: u64,
}
impl Default for Work {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            selected: None,
            clip: Stage::Video,
            active: None,
            queue: VecDeque::new(),
            jobs: HashMap::new(),
            days: Default::default(),
            url: String::new(),
            added: Vec::new(),
            panel: true,
            chain: [false; 2],
            search: String::new(),
            filter: Filter::All,
            visible: PAGE,
            menu: false,
            processing: false,
            list: false,
            help: false,
            remembered: false,
            multi: false,
            dialog: None,
            toast: None,
            gone: None,
            asked: None,
            leaving: Vec::new(),
            instruction: Default::default(),
            instruction_height: MIN_INSTRUCTION_HEIGHT,
            dragging: false,
            installed: speech::Installed::default(),
            reader: Reader::default(),
            serial: 0,
        }
    }
}
pub const PAGE: usize = 25;
pub const MIN_INSTRUCTION_HEIGHT: f32 = 92.;
impl Work {
    /// "Suggest a name" is asking the translator right now.
    pub fn naming(&self) -> bool {
        matches!(&self.dialog, Some(Dialog::Save(s)) if s.naming.is_some())
    }
    /// Another account can see other formats, they are read again before a download.
    pub fn expire_formats(&mut self) {
        for m in &mut self.items {
            if m.picks.info.as_ref().is_some_and(|c| c.is_youtube()) {
                m.picks.stale = true;
            }
        }
    }
    pub fn stop_checks(&self) {
        for token in self.items.iter().filter_map(|m| m.checking.as_ref()) {
            token.cancel();
        }
        if let Some(active) = &self.active {
            active.token.cancel();
        }
    }
    pub fn get(&self, id: i64) -> Option<&Material> {
        self.items.iter().find(|m| m.id == id)
    }
    pub fn get_mut(&mut self, id: i64) -> Option<&mut Material> {
        self.items.iter_mut().find(|m| m.id == id)
    }
    pub fn current(&self) -> Option<&Material> {
        self.get(self.selected?)
    }
    pub fn current_mut(&mut self) -> Option<&mut Material> {
        self.get_mut(self.selected?)
    }
    pub fn running(&self, id: i64) -> Option<&Active> {
        self.active.as_ref().filter(|a| a.material == id)
    }
    pub fn group(&self, m: &Material) -> Filter {
        let state = |s| m.state(s, self.active.as_ref());
        if STAGES.into_iter().any(|s| state(s) == State::Fault) {
            Filter::Bad
        } else if m.checking.is_some() || self.running(m.id).is_some() || self.queue.contains(&m.id)
        {
            Filter::Work
        } else if STAGES
            .into_iter()
            .any(|s| matches!(state(s), State::Set | State::Pause))
            || m.idle()
        {
            Filter::All
        } else {
            Filter::Done
        }
    }
    pub fn count(&self, filter: Filter) -> usize {
        self.items
            .iter()
            .filter(|m| self.group(m) == filter)
            .count()
    }
    /// The short line under the name in the list.
    pub fn status(&self, m: &Material) -> (String, Filter) {
        let state = |s| m.state(s, self.active.as_ref());
        if m.checking.is_some() {
            let text = if m.kind == Kind::Link {
                "Проверяю ссылку…"
            } else {
                "Читаю файл…"
            };
            return (text.into(), Filter::Work);
        }
        if let Some(stage) = STAGES.into_iter().find(|s| state(*s) == State::Fault) {
            return (fault_label(m, stage), Filter::Bad);
        }
        if let Some(a) = self.running(m.id) {
            return (format!("{}, {}%", a.title(), a.shown.round()), Filter::Work);
        }
        if self.queue.contains(&m.id) {
            return ("В очереди".into(), Filter::All);
        }
        if state(Stage::Translation) == State::Pause {
            return (
                format!("Перевод остановлен, {}%", percent(m.saved).round()),
                Filter::All,
            );
        }
        if STAGES.into_iter().any(|s| state(s) == State::Set) {
            return ("Готово к запуску".into(), Filter::All);
        }
        if m.idle() {
            return ("Этапы выключены".into(), Filter::All);
        }
        ("Готово".into(), Filter::Done)
    }
    pub fn filtered(&self) -> Vec<&Material> {
        let search = self.search.trim().to_lowercase();
        self.items
            .iter()
            .filter(|m| self.filter == Filter::All || self.group(m) == self.filter)
            .filter(|m| search.is_empty() || m.title.to_lowercase().contains(&search))
            .collect()
    }
    pub fn day(&self, m: &Material) -> String {
        let date = m.created.get(..10).unwrap_or_default();
        if date == self.days.0 {
            return "Сегодня".into();
        }
        if date == self.days.1 {
            return "Вчера".into();
        }
        const MONTHS: [&str; 12] = [
            "января",
            "февраля",
            "марта",
            "апреля",
            "мая",
            "июня",
            "июля",
            "августа",
            "сентября",
            "октября",
            "ноября",
            "декабря",
        ];
        let mut parts = date.split('-');
        let year = parts.next().unwrap_or_default();
        let month = parts.next().and_then(|m| m.parse::<usize>().ok());
        let day = parts.next().and_then(|d| d.parse::<u32>().ok());
        match (month.and_then(|m| MONTHS.get(m.wrapping_sub(1))), day) {
            (Some(month), Some(day)) if self.days.0.starts_with(year) => format!("{day} {month}"),
            (Some(month), Some(day)) => format!("{day} {month} {year}"),
            _ => "Раньше".into(),
        }
    }
    /// The clip that matters most when a material is opened.
    pub fn best_clip(&self, m: &Material) -> Stage {
        if let Some(a) = self.running(m.id) {
            return a.stage;
        }
        let state = |s| m.state(s, None);
        STAGES
            .into_iter()
            .find(|s| matches!(state(*s), State::Fault | State::Pause | State::Set))
            .unwrap_or(if m.made[2].is_some() {
                Stage::Translation
            } else if m.text_path().is_some() {
                Stage::Text
            } else {
                Stage::Video
            })
    }
    pub fn say(&mut self, text: impl Into<String>, undo: bool) -> u64 {
        self.serial += 1;
        self.toast = Some(Toast {
            text: text.into(),
            undo,
            serial: self.serial,
        });
        self.serial
    }
}
pub fn percent(blocks: Option<(usize, usize)>) -> f32 {
    blocks.map_or(0., |(done, all)| done as f32 * 100. / all.max(1) as f32)
}
/// Up to a line: the rest of the reason is shown in the panel.
pub fn fault_label(m: &Material, stage: Stage) -> String {
    if stage == Stage::Video && m.login_needed() {
        return "Нужен вход в YouTube".into();
    }
    m.faults[stage as usize].clone().unwrap_or_default()
}
