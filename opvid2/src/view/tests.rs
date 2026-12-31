//! Every screen is laid out at the sizes of the design.
use super::*;
use crate::{
    codex::STYLES,
    desktop::tests::{Screen, open as profile, run, send},
    local::Local,
    profile::Choice,
    provider::Service,
    work::Stage,
};
use std::fs;

const SIZES: [(f32, f32); 8] = [
    (1520., 940.),
    (1180., 760.),
    (1001., 700.),
    (1000., 700.),
    (860., 700.),
    (760., 700.),
    (460., 800.),
    (420., 480.),
];
/// No text may leave the window or lose its place completely.
fn inside(screen: &mut Screen, app: &mut App, what: &str) {
    for (width, height) in SIZES {
        app.viewport = Size::new(width, height);
        let texts = screen.texts(app);
        assert!(!texts.is_empty(), "{what} {width}");
        for (text, bounds) in texts {
            assert!(
                bounds.x >= -0.5 && bounds.x + bounds.width <= width + 0.5,
                "{what} {width}x{height}: «{text}» {bounds:?}"
            );
            assert!(
                text.is_empty() || bounds.width > 2.,
                "{what} {width}x{height}: «{text}» is squeezed"
            );
        }
    }
    app.viewport = Size::new(1520., 940.);
}
const PAGES: [Page; 12] = [
    Page::Folders,
    Page::Speech,
    Page::Conversion,
    Page::Codex,
    Page::Api(Service::OpenAi),
    Page::Api(Service::Qwen),
    Page::Local(Local::Argos),
    Page::Youtube,
    Page::Models,
    Page::Updates,
    Page::Diagnostics,
    Page::Mcp,
];
#[test]
fn instruction_scroll_keeps_both_margins_clear() {
    use iced::{mouse::Cursor, widget::text_editor};
    use iced_runtime::{
        UserInterface,
        core::renderer::{Headless, Style},
    };
    let dir = tempfile::tempdir().unwrap();
    let mut app = profile(dir.path());
    app.work.instruction = text_editor::Content::with_text(
        &"Длинная инструкция для проверки прокрутки. ДдЦц Уру \n".repeat(45),
    );
    let mut renderer = iced::Renderer::new(FONT, iced::Pixels(16.));
    let mut cache = Default::default();
    let width = 640;
    for (height, scale) in [(92., 1.), (213., 1.25), (147., 1.5)] {
        app.work.instruction_height = height;
        let top = ((SMALL * LH + 6.) * scale).round() as usize;
        let bottom = top + (height * scale).round() as usize;
        for lines in [0, 1, 9, 100, -1, -8, -100] {
            if lines != 0 {
                app.work
                    .instruction
                    .perform(text_editor::Action::Scroll { lines });
            }
            let mut ui = UserInterface::build(
                forms::instruction(&app),
                Size::new(width as f32, 320.),
                cache,
                &mut renderer,
            );
            ui.draw(
                &mut renderer,
                &Theme::Dark,
                &Style::default(),
                Cursor::Unavailable,
            );
            let stride = (width as f32 * scale) as usize;
            let pixels =
                renderer.screenshot(Size::new(stride as u32, (320. * scale) as u32), scale, BG);
            let bright =
                |y: usize| (20..stride - 48).any(|x| pixels[(y * stride + x) * 4 + 1] > 170);
            assert!((top + 12..bottom - 12).any(bright));
            let leaked = (top + 2..top + 8)
                .chain(bottom - 8..bottom - 2)
                .filter(|y| bright(*y))
                .collect::<Vec<_>>();
            assert!(
                leaked.is_empty(),
                "scroll {lines}: text in padding at {leaked:?}"
            );
            cache = ui.into_cache();
        }
    }
}

#[test]
fn instruction_corner_resizes_in_the_material_and_settings() {
    use iced::{
        Event::Mouse,
        Point,
        mouse::{Button::Left, Event::*},
    };
    let dir = tempfile::tempdir().unwrap();
    let mut app = profile(dir.path());
    app.viewport = Size::new(1420., 1650.);
    app.session.prefs.selected = Choice::Codex;
    app.session.prefs.codex.style = STYLES[3];
    let path = dir.path().join("note.txt");
    fs::write(&path, "Hello").unwrap();
    run(&mut app, Message::Work(Do::Dropped(path)));
    run(&mut app, Message::Work(Do::Clip(Stage::Translation)));
    run(&mut app, Message::Work(Do::Style(STYLES[3])));
    let mut screen = Screen::default();
    for (page, delta) in [(Page::Task, 148.), (Page::Codex, -52.)] {
        app.session.page = page;
        let delete = |screen: &mut Screen, app: &App| {
            screen
                .texts(app)
                .into_iter()
                .find(|(text, _)| text == "Удалить инструкцию")
                .unwrap_or_else(|| panic!("{page:?} {:?}", screen.texts(app)))
                .1
        };
        let before = delete(&mut screen, &app);
        let start = Point::new(before.x + before.width + 2., before.center().y - 36.);
        let end = Point::new(start.x, start.y + delta);
        for (at, event) in [
            (start, ButtonPressed(Left)),
            (end, CursorMoved { position: end }),
            (end, ButtonReleased(Left)),
        ] {
            for msg in screen.events(&app, Some(at), &[Mouse(event)]) {
                let _ = send(&mut app, msg);
            }
        }
        let after = delete(&mut screen, &app);
        assert!(
            (after.y - before.y - delta).abs() < 1.,
            "{page:?} {before:?} {after:?}"
        );
    }
}

#[test]
fn settings_fit_every_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = profile(dir.path());
    let mut screen = Screen::default();
    for page in PAGES {
        let _ = send(&mut app, Message::Session(Action::Page(page)));
        let choice = match page {
            Page::Api(service) => Choice::Api(service),
            Page::Local(kind) => Choice::Local(kind),
            _ => Choice::Codex,
        };
        app.session.prefs.selected = choice;
        app.session.draft.selected = choice;
        inside(&mut screen, &mut app, &format!("{page:?}"));
        assert!(screen.shows(&app, "Готово"), "{page:?}");
    }
}
#[test]
fn materials_and_their_dialogs_fit_every_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = profile(dir.path());
    let mut screen = Screen::default();
    inside(&mut screen, &mut app, "start");
    let name = "Очень длинное название записи, которое не помещается ни в одну строку.ru.srt";
    let path = dir.path().join(name);
    let body = (0..40)
        .map(|i| format!("{}\n00:00:{i:02},000 --> 00:00:{i:02},900\nФраза номер {i} и ещё немного текста, чтобы строка перенеслась\n\n", i + 1))
        .collect::<String>();
    fs::write(&path, body).unwrap();
    run(&mut app, Message::Work(Do::Dropped(path)));
    for stage in [Stage::Video, Stage::Text, Stage::Translation] {
        run(&mut app, Message::Work(Do::Clip(stage)));
        inside(&mut screen, &mut app, &format!("{stage:?}"));
    }
    run(&mut app, Message::Work(Do::Style(STYLES[3])));
    inside(&mut screen, &mut app, "instruction");
    app.work.current_mut().unwrap().saved = Some((7, 40));
    inside(&mut screen, &mut app, "paused");
    app.work.current_mut().unwrap().faults[2] =
        Some("Переводчик не ответил. Проверьте подключение к сети и повторите попытку.".into());
    inside(&mut screen, &mut app, "failed");
    for event in [
        Do::Menu,
        Do::Info,
        Do::CloseDialog,
        Do::FindSource,
        Do::CloseDialog,
        Do::SaveAs,
        Do::CloseDialog,
        Do::Help,
        Do::Help,
        Do::List,
        Do::List,
        Do::Panel,
        Do::Panel,
    ] {
        let what = format!("{:?}", app.work.dialog.is_some());
        let _ = send(&mut app, Message::Work(event));
        inside(&mut screen, &mut app, &what);
    }
    // The switches of a link, with and without the list beside it.
    let _checking = app.update(Message::Work(Do::Pasted(Some(
        "https://example.org/a-long-address-of-a-video".into(),
    ))));
    for on in [true, false] {
        for stage in [Stage::Translation, Stage::Text, Stage::Video] {
            let _ = send(&mut app, Message::Work(Do::Want(stage, on)));
            inside(&mut screen, &mut app, &format!("{stage:?} {on}"));
        }
        let _ = send(&mut app, Message::Work(Do::Panel));
    }
    app.work.dialog = Some(crate::work::Dialog::Erase(crate::work::Erasing {
        id: 1,
        title: name.into(),
        files: vec![dir.path().join(name); 8],
        own: true,
    }));
    inside(&mut screen, &mut app, "erase");
    app.work.dialog = None;
    app.work.dragging = true;
    inside(&mut screen, &mut app, "drop");
    app.work.dragging = false;
    app.work.say("Файл уйдёт в корзину через 6 секунд", true);
    inside(&mut screen, &mut app, "notice");
}
#[test]
fn buttons_send_what_they_say() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = profile(dir.path());
    let mut screen = Screen::default();
    type Check = fn(&Message) -> bool;
    let start: [(&str, Check); 2] = [
        ("Вставить ссылку", |m| {
            matches!(m, Message::Work(Do::Paste))
        }),
        ("Открыть файл", |m| {
            matches!(m, Message::Work(Do::Browse))
        }),
    ];
    for (label, right) in start {
        let sent = screen.press(&app, label);
        assert!(
            matches!(sent.as_slice(), [m] if right(m)),
            "{label} {sent:?}"
        );
    }
    let path = dir.path().join("a.ru.srt");
    fs::write(&path, "1\n00:00:01,000 --> 00:00:02,000\nУтро\n").unwrap();
    run(&mut app, Message::Work(Do::Dropped(path)));
    run(&mut app, Message::Work(Do::Clip(Stage::Text)));
    let text: [(&str, Check); 3] = [
        ("Копировать", |m| {
            matches!(m, Message::Work(Do::Copy(false)))
        }),
        ("Сохранить как", |m| {
            matches!(m, Message::Work(Do::SaveAs))
        }),
        ("Перевести", |m| {
            matches!(m, Message::Work(Do::Launch))
        }),
    ];
    for (label, right) in text {
        let sent = screen.press(&app, label);
        assert!(
            matches!(sent.as_slice(), [m] if right(m)),
            "{label} {sent:?}"
        );
    }
    let _ = send(&mut app, Message::Session(Action::Page(Page::Folders)));
    for (label, page) in [
        ("Распознавание", Page::Speech),
        ("Обновления", Page::Updates),
        ("Журнал и проверка", Page::Diagnostics),
    ] {
        let sent = screen.press(&app, label);
        assert!(
            matches!(sent.as_slice(), [Message::Session(Action::Page(p))] if *p == page),
            "{label} {sent:?}"
        );
    }
    let done = screen.press(&app, "Готово");
    assert!(matches!(
        done.as_slice(),
        [Message::Session(Action::Page(Page::Task))]
    ));
}
#[test]
fn a_click_beside_a_dialog_closes_it_and_the_page_behind_stays_quiet() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = profile(dir.path());
    let mut screen = Screen::default();
    let _ = send(&mut app, Message::Work(Do::Help));
    let sent = screen.click(&app, 12., 500.);
    assert!(
        matches!(sent.as_slice(), [Message::Work(Do::Help)]),
        "{sent:?}"
    );
}
#[test]
fn escape_closes_an_open_list_before_the_page() {
    use iced::keyboard::{self, Key, key};
    let dir = tempfile::tempdir().unwrap();
    let mut app = profile(dir.path());
    let _ = send(&mut app, Message::Session(Action::Page(Page::Speech)));
    let mut screen = Screen::default();
    let escape = iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(key::Named::Escape),
        modified_key: Key::Named(key::Named::Escape),
        physical_key: key::Physical::Code(key::Code::Escape),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::default(),
        text: None,
        repeat: false,
    });
    let events = [escape];
    assert!(screen.events(&app, None, &events).is_empty());
    let list = |screen: &mut Screen, app: &App| screen.shows(app, "Японский");
    assert!(!list(&mut screen, &app));
    assert!(screen.press(&app, "Русский").is_empty());
    assert!(list(&mut screen, &app));
    let chosen = screen.press(&app, "Японский");
    assert!(
        matches!(
            chosen.as_slice(),
            [Message::Session(Action::Video("Японский"))]
        ),
        "{chosen:?}"
    );
    assert!(!list(&mut screen, &app));
    assert!(screen.press(&app, "Русский").is_empty());
    assert!(list(&mut screen, &app));
    let closed = screen.events(&app, None, &events);
    assert!(
        matches!(closed.as_slice(), [Message::ListClosed]),
        "{closed:?}"
    );
    assert!(screen.events(&app, None, &events).is_empty());
    for (message, page) in [
        (Message::ListClosed, Page::Speech),
        (Message::Escape, Page::Speech),
        (Message::Escape, Page::Task),
    ] {
        let _ = send(&mut app, message);
        assert_eq!(app.session.page, page);
    }
}
