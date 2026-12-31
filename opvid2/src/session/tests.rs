//! Settings are saved at once and can be taken back as a whole.
use super::*;
use crate::{
    codex,
    desktop::tests::{Desk, Screen, open, run},
    profile::Profile,
    speech::MODELS,
};
use std::fs;

fn act(app: &mut App, action: Action) {
    run(app, Message::Session(action));
}
#[test]
fn every_change_is_saved_at_once_and_undone_together() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let first = app.session.prefs.clone();
    act(&mut app, Action::Page(Page::Speech));
    assert!(app.session.before.is_none());
    for action in [
        Action::Video("Немецкий"),
        Action::Audio("Японский"),
        Action::Format(Format::Vtt),
        Action::Model(MODELS[1]),
        Action::Unit("Слова"),
        Action::Threads(4),
        Action::Convert(Change::Container("MKV")),
        Action::Chosen(2, Some(dir.path().to_owned())),
    ] {
        act(&mut app, action);
        assert_eq!(
            Profile::saved_preferences(dir.path()).unwrap(),
            app.session.prefs
        );
    }
    let p = &app.session.prefs;
    assert_eq!(
        (p.video, p.audio, p.format),
        ("Немецкий", "Японский", Format::Vtt)
    );
    assert_eq!((p.speech.unit, p.speech.threads), ("Слова", 4));
    assert_eq!(p.folders[2].as_deref(), Some(dir.path()));
    let mut screen = Screen::default();
    assert!(screen.shows(&app, "Сохранено"));
    screen.act(&mut app, "Отменить");
    assert_eq!(app.session.prefs, first);
    assert_eq!(Profile::saved_preferences(dir.path()).unwrap(), first);
    assert!(app.session.before.is_none());
    // Another page starts its own list of changes.
    act(&mut app, Action::Video("Немецкий"));
    act(&mut app, Action::Page(Page::Folders));
    assert!(app.session.before.is_none());
    act(&mut app, Action::Undo);
    assert_eq!(app.session.prefs.video, "Немецкий");
    // A closed dialog changes nothing.
    act(&mut app, Action::Chosen(1, None));
    assert!(app.session.before.is_none());
}
#[test]
fn new_materials_take_the_settings_and_the_old_ones_keep_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let add = |app: &mut App, name: &str| {
        let path = dir.path().join(name);
        fs::write(&path, "Good morning").unwrap();
        run(app, Message::Work(crate::work::Event::Dropped(path)));
        app.work.current().unwrap().to
    };
    assert_eq!(add(&mut app, "one.en.txt"), "Русский");
    act(&mut app, Action::Target("Французский"));
    assert_eq!(add(&mut app, "two.en.txt"), "Французский");
    assert_eq!(app.work.items[1].to, "Русский");
    // The style belongs to the translator and follows it.
    act(&mut app, Action::Style(STYLES[2]));
    assert!(app.work.items.iter().all(|m| m.style == STYLES[2]));
    act(&mut app, Action::Translator(Choice::Local(Local::Argos)));
    act(&mut app, Action::Style(STYLES[1]));
    assert_eq!(app.session.prefs.codex.style, STYLES[2]);
    act(&mut app, Action::Translator(Choice::Codex));
    assert_eq!(app.session.prefs.translator().style, STYLES[2]);
}
#[test]
fn the_instruction_is_kept_in_its_file_and_never_in_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let task = app.edit_instruction("Кратко и точно".to_owned());
    // A new edit replaces the timer of the previous one.
    let later = app.edit_instruction("Кратко и вежливо".to_owned());
    let mut desk = Desk::default();
    desk.drive(&mut app, task);
    assert_eq!(app.session.instruction(), "");
    desk.drive(&mut app, later);
    assert_eq!(app.session.instruction(), "Кратко и вежливо");
    assert!(app.session.instruction_revision().is_some());
    let bytes = fs::read(dir.path().join("profile.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("вежливо"));
    drop(app);
    let mut app = open(dir.path());
    assert_eq!(app.session.instruction(), "Кратко и вежливо");
    // An unfinished edit is written when the window is closed.
    let _timer = app.edit_instruction("Последняя правка".to_owned());
    let _ = app.update(Message::Close(iced::window::Id::unique()));
    drop(app);
    let mut app = open(dir.path());
    assert_eq!(app.session.instruction(), "Последняя правка");
    act(&mut app, Action::RemoveInstruction);
    drop(app);
    assert_eq!(open(dir.path()).session.instruction(), "");
}
#[test]
fn a_locked_profile_reports_the_failure_and_keeps_the_old_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let old = app.session.prefs.clone();
    let lock = rusqlite::Connection::open(dir.path().join("profile.sqlite3")).unwrap();
    lock.execute_batch("CREATE TRIGGER no_settings BEFORE UPDATE ON preferences BEGIN SELECT RAISE(FAIL,'x'); END; CREATE TRIGGER no_insert BEFORE INSERT ON preferences BEGIN SELECT RAISE(FAIL,'x'); END;").unwrap();
    act(&mut app, Action::Page(Page::Speech));
    act(&mut app, Action::Video("Немецкий"));
    assert_eq!(app.session.prefs, old);
    assert!(app.error.unwrap().contains("Не удалось сохранить"));
    assert!(app.session.before.is_none());
}
#[test]
fn settings_of_the_account_are_saved_without_a_separate_button() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    act(&mut app, Action::Page(Page::Codex));
    app.session.install_codex(codex::Catalog {
        shared: true,
        models: vec!["alpha".into(), "beta".into()],
        reasoning: Default::default(),
    });
    run(
        &mut app,
        Message::Account(crate::account::Action::Model("beta".into())),
    );
    drop(app);
    assert_eq!(open(dir.path()).session.prefs.codex.model, "beta");
}
