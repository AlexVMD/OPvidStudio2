//! A window for tests. Buttons are found by their visible text, background work
//! runs to its end and the clipboard of the computer is never touched.
use super::*;
use iced::{
    Event, Point, Rectangle, Vector,
    futures::{
        FutureExt, StreamExt,
        executor::block_on,
        future::{Either, select},
        stream::SelectAll,
    },
    keyboard,
    mouse::{self, Button, Cursor},
};
use iced_runtime::{
    Action as Effect, UserInterface,
    clipboard::Action as Clip,
    core::{
        clipboard::Null,
        widget::operation::{Operation, Scrollable},
    },
    task::into_stream,
    user_interface::Cache,
};
use std::{path::Path, time::Duration};

pub(crate) fn open(root: &Path) -> App {
    let mut app = App {
        session: Session::initialized(Profile::open(root).unwrap()),
        ..App::default()
    };
    app.load_materials();
    app
}

/// What the finished tasks did outside of the program.
#[derive(Default)]
pub(crate) struct Desk {
    pub clipboard: Option<String>,
    pub exited: bool,
}
impl Desk {
    pub fn run(&mut self, app: &mut App, message: Message) {
        let task = app.update(message);
        self.drive(app, task);
    }
    pub fn drive(&mut self, app: &mut App, task: Task<Message>) {
        let mut events = SelectAll::new();
        events.extend(into_stream(task));
        let mut waits = 0;
        loop {
            // Notices wait for seconds. They end a test only when nothing else is left.
            let quiet = futures_timer::Delay::new(Duration::from_millis(400));
            let next = match block_on(select(events.next(), quiet)) {
                Either::Left((next, _)) => next,
                Either::Right(_)
                    if app.unfinished() || app.work.reader.loading || app.diagnostics.running =>
                {
                    waits += 1;
                    assert!(waits < 700, "a task never ends");
                    continue;
                }
                Either::Right(_) => return,
            };
            match next {
                None => return,
                Some(Effect::Output(message)) => {
                    let task = app.update(message);
                    events.extend(into_stream(task));
                }
                Some(Effect::Clipboard(Clip::Read { channel, .. })) => {
                    let _ = channel.send(self.clipboard.clone());
                }
                Some(Effect::Clipboard(Clip::Write { contents, .. })) => {
                    self.clipboard = Some(contents);
                }
                Some(Effect::Exit) => self.exited = true,
                Some(_) => {}
            }
        }
    }
}
pub(crate) fn run(app: &mut App, message: Message) {
    Desk::default().run(app, message);
}
/// Only what is ready at once. The background work of the task is dropped.
pub(crate) fn send(app: &mut App, message: Message) -> Vec<Message> {
    let mut ready = vec![];
    if let Some(mut events) = into_stream(app.update(message)) {
        while let Some(Some(event)) = events.next().now_or_never() {
            if let Effect::Output(message) = event {
                ready.push(message);
            }
        }
    }
    ready
}

#[derive(Default)]
struct Texts {
    found: Vec<(String, Rectangle)>,
    offset: Vector,
    clip: Option<Rectangle>,
    next: Option<(Vector, Rectangle, bool)>,
    /// Inside of a line that scrolls sideways.
    wide: bool,
}
impl Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let (offset, clip, wide) = (self.offset, self.clip, self.wide);
        if let Some((moved, bounds, sideways)) = self.next.take() {
            self.wide |= sideways;
            let bounds = bounds - offset;
            self.offset = offset + moved;
            self.clip = Some(clip.map_or(bounds, |c| {
                c.intersection(&bounds).unwrap_or(Rectangle {
                    width: 0.,
                    height: 0.,
                    ..bounds
                })
            }));
        }
        operate(self);
        (self.offset, self.clip, self.wide) = (offset, clip, wide);
        self.next = None;
    }
    fn scrollable(
        &mut self,
        _: Option<&iced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        self.next = Some((translation, bounds, content.width > bounds.width + 1.));
    }
    fn text(&mut self, _: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
        let mut bounds = bounds - self.offset;
        if let Some(clip) = self.clip.filter(|_| self.wide) {
            bounds = bounds.intersection(&clip).unwrap_or_default();
        }
        if self.clip.is_none_or(|c| c.contains(bounds.center())) {
            self.found.push((text.trim().to_owned(), bounds));
        }
    }
}

/// The drawn window. The state of its widgets lives between the calls.
pub(crate) struct Screen {
    renderer: iced::Renderer,
    cache: Option<Cache>,
}
impl Default for Screen {
    fn default() -> Self {
        Self {
            renderer: iced::Renderer::new(view::FONT, iced::Pixels(16.)),
            cache: Some(Cache::default()),
        }
    }
}
impl Screen {
    fn ui<'a, T>(
        &mut self,
        app: &'a App,
        act: impl FnOnce(
            &mut UserInterface<'a, Message, iced::Theme, iced::Renderer>,
            &mut iced::Renderer,
        ) -> T,
    ) -> T {
        let mut ui = UserInterface::build(
            view::screen(app),
            app.viewport,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let out = act(&mut ui, &mut self.renderer);
        self.cache = Some(ui.into_cache());
        out
    }
    pub fn texts(&mut self, app: &App) -> Vec<(String, Rectangle)> {
        let window = Rectangle::with_size(app.viewport);
        let mut texts = Texts::default();
        self.ui(app, |ui, renderer| ui.operate(renderer, &mut texts));
        texts.found.retain(|t| window.contains(t.1.center()));
        texts.found
    }
    pub fn shows(&mut self, app: &App, label: &str) -> bool {
        self.texts(app).iter().any(|t| t.0.contains(label))
    }
    pub fn events(&mut self, app: &App, at: Option<Point>, events: &[Event]) -> Vec<Message> {
        let mut messages = vec![];
        let cursor = at.map_or(Cursor::Unavailable, Cursor::Available);
        self.ui(app, |ui, renderer| {
            for event in events {
                let _ = ui.update(
                    std::slice::from_ref(event),
                    cursor,
                    renderer,
                    &mut Null,
                    &mut messages,
                );
            }
        });
        messages
    }
    pub fn click(&mut self, app: &App, x: f32, y: f32) -> Vec<Message> {
        let position = Point::new(x, y);
        self.events(
            app,
            Some(position),
            &[
                Event::Mouse(mouse::Event::CursorMoved { position }),
                Event::Mouse(mouse::Event::ButtonPressed(Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(Button::Left)),
            ],
        )
    }
    /// Click the visible text. `n` selects one of several equal labels.
    pub fn press_nth(&mut self, app: &App, label: &str, n: usize) -> Vec<Message> {
        let texts = self.texts(app);
        let Some((_, bounds)) = texts.iter().filter(|t| t.0 == label).nth(n) else {
            let all: Vec<_> = texts.iter().map(|t| t.0.as_str()).collect();
            panic!("«{label}» is not visible: {all:?}");
        };
        let at = bounds.center();
        self.click(app, at.x, at.y)
    }
    pub fn press(&mut self, app: &App, label: &str) -> Vec<Message> {
        self.press_nth(app, label, 0)
    }
    /// The button in the same line as another text.
    pub fn press_in(&mut self, app: &App, row: &str, label: &str) -> Vec<Message> {
        let texts = self.texts(app);
        let line = texts
            .iter()
            .find(|t| t.0 == row)
            .unwrap_or_else(|| panic!("«{row}» is not visible"))
            .1
            .center_y();
        let at = texts
            .iter()
            .filter(|t| t.0 == label)
            .map(|t| t.1.center())
            .min_by(|a, b| (a.y - line).abs().total_cmp(&(b.y - line).abs()))
            .filter(|at| (at.y - line).abs() < 40.)
            .unwrap_or_else(|| panic!("«{row}» has no «{label}»"));
        self.click(app, at.x, at.y)
    }
    /// Click and deliver what the button sent, without its background work.
    pub fn act(&mut self, app: &mut App, label: &str) {
        let messages = self.press(app, label);
        assert!(!messages.is_empty(), "«{label}» does nothing");
        for message in messages {
            let _ = send(app, message);
        }
    }
}

fn key(code: keyboard::key::Code, modifiers: keyboard::Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Unidentified,
        modified_key: keyboard::Key::Unidentified,
        physical_key: keyboard::key::Physical::Code(code),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}
#[test]
fn shortcuts_reach_their_actions_and_leave_the_paste_of_a_field_alone() {
    use iced::event::Status::{Captured, Ignored};
    use keyboard::{Modifiers, key::Code};
    use work::Event as E;
    let hit = |code, modifiers, status| shortcut(&key(code, modifiers), status);
    let work = |code, status| match hit(code, Modifiers::CTRL, status) {
        Some(Message::Work(event)) => Some(event),
        None => None,
        Some(other) => panic!("{other:?}"),
    };
    assert!(matches!(work(Code::KeyV, Ignored), Some(E::Paste)));
    assert!(work(Code::KeyV, Captured).is_none());
    for status in [Ignored, Captured] {
        assert!(matches!(work(Code::KeyO, status), Some(E::Browse)));
        assert!(matches!(work(Code::KeyS, status), Some(E::SaveAs)));
        assert!(matches!(work(Code::KeyF, status), Some(E::FocusSearch)));
        assert!(matches!(work(Code::KeyB, status), Some(E::Panel)));
        assert!(matches!(work(Code::Enter, status), Some(E::Main)));
        assert!(matches!(work(Code::NumpadEnter, status), Some(E::Main)));
        assert!(matches!(
            hit(Code::Escape, Modifiers::empty(), status),
            Some(Message::Escape)
        ));
        assert!(matches!(
            hit(Code::F1, Modifiers::empty(), status),
            Some(Message::Work(E::Help))
        ));
    }
    // AltGr types letters, a plain Enter belongs to the focused field.
    assert!(hit(Code::KeyS, Modifiers::CTRL | Modifiers::ALT, Ignored).is_none());
    assert!(hit(Code::KeyV, Modifiers::CTRL | Modifiers::SHIFT, Ignored).is_none());
    assert!(hit(Code::Enter, Modifiers::empty(), Ignored).is_none());
}
#[test]
fn files_dragged_over_the_window_are_announced_and_added() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let path = dir.path().join("Прогулка.ru.srt");
    std::fs::write(&path, "1\n00:00:01,000 --> 00:00:02,000\nУтро\n").unwrap();
    let mut screen = Screen::default();
    let hover = dropped(&window::Event::FileHovered(path.clone())).unwrap();
    run(&mut app, hover);
    assert!(app.work.dragging);
    run(&mut app, dropped(&window::Event::FilesHoveredLeft).unwrap());
    assert!(!app.work.dragging && app.work.items.is_empty());
    let message = dropped(&window::Event::FileDropped(path.clone())).unwrap();
    run(&mut app, message.clone());
    let m = app.work.current().unwrap();
    assert_eq!((m.from, m.to), ("Русский", "Английский"));
    assert_eq!(m.source.as_ref(), Some(&path));
    assert!(screen.shows(&app, "Прогулка.ru"));
    // The same file opens the material that is already there.
    run(&mut app, message);
    assert_eq!(app.work.items.len(), 1);
    assert!(dropped(&window::Event::Focused).is_none());
}
#[test]
fn closing_waits_for_running_work_and_ignores_new_commands() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    app.session.inspections = 1;
    let mut desk = Desk::default();
    let id = window::Id::unique();
    let _ = app.update(Message::Close(id));
    assert_eq!(app.close_after_write, Some(id));
    let _ = send(&mut app, Message::Work(work::Event::Help));
    assert!(!app.work.help);
    app.session.inspections = 0;
    desk.run(&mut app, Message::Resized(Size::new(900., 700.)));
    assert!(desk.exited && app.close_after_write.is_none());
}
#[test]
fn changing_interface_language_preserves_media_preferences() {
    use crate::i18n::Language;
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let target = app.session.prefs.target;
    let mut screen = Screen::default();
    run(&mut app, Message::Language(Language::English));
    assert_eq!(Language::read(dir.path()), Language::English);
    let mut missed = Vec::new();
    app.viewport = Size::new(1360., 1650.);
    for page in [
        Page::Task,
        Page::Folders,
        Page::Youtube,
        Page::Conversion,
        Page::Speech,
        Page::Local(Local::Argos),
        Page::Codex,
        Page::Models,
        Page::Updates,
        Page::Diagnostics,
        Page::Mcp,
    ] {
        app.session.page = page;
        if page == Page::Models {
            app.session.page = Page::Local(Local::Argos);
            run(&mut app, Message::PrepareModel(Local::Argos));
            assert_eq!(app.session.page, Page::Models);
            assert_eq!(app.session.models.confirm_install, Some(models::Id::Argos));
            assert!(!app.session.models.busy());
        }
        let texts = screen.texts(&app);
        if page != Page::Task {
            assert!(texts.iter().any(|(s, _)| s == "Interface language"));
        }
        for (s, _) in texts {
            if s.contains(|c| ('А'..='я').contains(&c)) && !s.contains(":\\") {
                missed.push((page, s));
            }
        }
    }
    run(&mut app, Message::Language(Language::Russian));
    assert_eq!(Language::read(dir.path()), Language::Russian);
    assert_eq!(target, app.session.prefs.target);
    assert!(
        screen
            .texts(&app)
            .iter()
            .any(|(s, _)| s == "Язык интерфейса")
    );
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn command_line_opens_pages_links_and_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.en.txt");
    std::fs::write(&file, "Good morning").unwrap();
    for (flag, page) in [
        ("--youtube", Page::Youtube),
        ("--conversion", Page::Conversion),
        ("--speech-settings", Page::Speech),
        ("--mcp", Page::Mcp),
        ("--system", Page::Folders),
        ("--codex", Page::Codex),
        ("--qwen", Page::Api(Service::Qwen)),
        ("--argos", Page::Local(Local::Argos)),
        ("--updates", Page::Updates),
    ] {
        let mut app = open(dir.path());
        let _ = app.start(Some(flag.into()), None);
        assert_eq!(app.session.page, page, "{flag}");
    }
    let mut app = open(dir.path());
    let task = app.start(Some(file.clone().into()), None);
    Desk::default().drive(&mut app, task);
    assert_eq!(app.work.current().unwrap().source.as_ref(), Some(&file));
    drop(app);
    let mut app = open(dir.path());
    assert!(app.work.selected.is_none());
    let task = app.start(None, None);
    Desk::default().drive(&mut app, task);
    assert_eq!(app.work.current().unwrap().title, "note.en");
}
