use super::*;
use crate::Profile;
#[cfg(feature = "desktop")]
use crate::{
    Action,
    desktop::tests::{Screen, open, run},
    work::Event as Work,
};
#[cfg(feature = "desktop")]
use std::fs;

/// Save a copy of the document into the export folder, like the dialog does.
#[cfg(feature = "desktop")]
fn export(app: &mut App, path: &Path) {
    app.session.prefs.folders[0] = path.parent().map(Path::to_owned);
    run(app, Message::Work(Work::Dropped(path.to_owned())));
    run(app, Message::Work(Work::SaveAs));
    run(app, Message::Work(Work::SaveNow));
}

#[cfg(feature = "desktop")]
#[test]
fn report_and_storage_only_contain_fixed_labels_even_on_errors() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let path = dir.path().join("private-source-name.txt");
    fs::write(&path, "Personal_document_402").unwrap();
    export(&mut app, &path);
    let _timer = app.edit_instruction("Private_instructions_294".to_owned());
    app.session.prefs.folders[0] = Some(dir.path().join("missing-folder"));
    run(&mut app, Message::Work(Work::SaveAs));
    run(&mut app, Message::Work(Work::SaveNow));
    assert_eq!(fs::read_to_string(path).unwrap(), "Personal_document_402");
    let latest: Vec<_> = app
        .session
        .engine
        .log
        .rows
        .iter()
        .filter(|r| r.area == Area::Export)
        .map(|r| r.outcome)
        .collect();
    assert_eq!(latest, [Outcome::Folder, Outcome::Done]);
    app.session.engine.log.result(
        Area::Connection,
        &Err::<(), _>("https://private-host/?token=my_token Cookie: auth_value Bearer sk-test-398"),
    );
    app.session.engine.log.result(
        Area::Translate,
        &Err::<(), _>("Не удалось подключиться к sk-test-398"),
    );
    run(&mut app, Message::Session(Action::Page(Page::Diagnostics)));
    assert!(!app.diagnostics.running && !app.diagnostics.checks.is_empty());
    let report = app.diagnostic_report();
    assert!(report.contains("Проверьте подключение к сети"));
    crate::i18n::Language::English.activate();
    let en = app.diagnostic_report();
    crate::i18n::Language::Russian.activate();
    assert!(en.contains("Component check"));
    assert!(en.contains("Local profile"));
    assert!(en.contains("Log · Local time"));
    assert!(en.contains("Check your network connection"));
    assert!(!en.contains(|c: char| ('А'..='я').contains(&c)));
    let db = app.session.engine.profile.as_ref().unwrap();
    let stored = serde_json::to_string(&db.read_log().unwrap().0).unwrap();
    for secret in [
        "Personal_document_402",
        "private-source-name",
        "Private_instructions_294",
        "private-host",
        "my_token",
        "auth_value",
        "sk-test-398",
        dir.path().to_str().unwrap(),
    ] {
        assert!(!report.contains(secret) && !en.contains(secret) && !stored.contains(secret));
    }
    let dest = dir.path().join("report.txt");
    save(&dest, &report).unwrap();
    assert!(save(&dest, "different").is_err());
    assert_eq!(fs::read_to_string(dest).unwrap(), report);
    assert!(save(&dir.path().join("report.exe"), &report).is_err());
}

#[cfg(feature = "desktop")]
#[test]
fn retention_and_clear_are_separate_from_history_and_require_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let input = dir.path().join("input.txt");
    fs::write(&input, "Sample").unwrap();
    export(&mut app, &input);
    for i in 1..=LIMIT + 2 {
        app.session
            .engine
            .log
            .record(Area::Chain, Outcome::Done, Some(i as i64));
    }
    let db = app.session.engine.profile.clone().unwrap();
    assert_eq!(app.session.engine.log.rows.len(), LIMIT);
    let stored = db.read_log().unwrap().0;
    assert_eq!(stored.len(), LIMIT);
    assert_eq!(stored.back().unwrap().job, Some(3));
    app.session.page = Page::Diagnostics;
    let _ = app.update(Message::Diagnostics(Event::Clear));
    assert_eq!(app.session.engine.log.rows.len(), LIMIT);
    let _ = app.update(Message::Diagnostics(Event::Ask));
    let _ = app.update(Message::Escape);
    assert!(!app.diagnostics.confirm);
    let _ = app.update(Message::Diagnostics(Event::Ask));
    let _ = app.update(Message::Diagnostics(Event::Clear));
    assert!(app.session.engine.log.rows.is_empty() && db.read_log().unwrap().0.is_empty());
    assert_eq!(db.materials().unwrap().len(), 1);
    assert!(dir.path().join("input (2).txt").is_file());
}

#[test]
fn damaged_entries_are_ignored_and_unwritable_log_does_not_stop_work() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profile::open(dir.path()).unwrap().0;
    let connection = rusqlite::Connection::open(dir.path().join("profile.sqlite3")).unwrap();
    connection
        .execute(
            "INSERT INTO activity(data) VALUES(?1)",
            [r#"{"area":"Source","stamp":0,"job":null,"outcome":"Done","note":"private"}"#],
        )
        .unwrap();
    assert!(db.read_log().unwrap().0.is_empty());
    connection.execute_batch("CREATE TRIGGER reject_log BEFORE INSERT ON activity BEGIN SELECT RAISE(FAIL, 'test'); END;").unwrap();
    let log = Journal::open(&db);
    assert!(!log.persistent);
    assert_eq!(log.rows.len(), 1);
    assert!(db.history().is_ok());
}

#[cfg(feature = "desktop")]
#[test]
fn console_close_keeps_pending_export_and_resets_preference() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    app.main_window = Some(window::Id::unique());
    let _ = app.console(true, true);
    let id = app.diagnostics.console.unwrap();
    assert!(
        app.session
            .engine
            .profile
            .as_ref()
            .unwrap()
            .read_log()
            .unwrap()
            .1
    );
    let file = dir.path().join("input.txt");
    fs::write(&file, "Temporary").unwrap();
    app.session.prefs.folders[0] = Some(dir.path().into());
    run(&mut app, Message::Work(Work::Dropped(file)));
    let _ = app.update(Message::Work(Work::SaveAs));
    let task = app.update(Message::Work(Work::SaveNow));
    let _ = app.update(Message::Close(id));
    assert!(app.close_after_write.is_none() && app.diagnostics.console.is_none());
    assert_eq!(app.session.inspections, 1);
    crate::desktop::tests::Desk::default().drive(&mut app, task);
    assert!(dir.path().join("input (2).txt").is_file());
    drop(app);
    let session = open(dir.path()).session;
    assert!(!session.engine.log.show_console);
    assert!(
        session
            .engine
            .log
            .rows
            .iter()
            .any(|e| e.area == Area::Export && e.outcome == Outcome::Done)
    );
}

#[cfg(feature = "desktop")]
#[test]
fn diagnostics_buttons_dispatch_and_filter_without_losing_events() {
    let mut app = App::default();
    let mut screen = Screen::default();
    run(&mut app, Message::Session(Action::Page(Page::Diagnostics)));
    app.session
        .engine
        .log
        .record(Area::Source, Outcome::Failed, None);
    let n = app.session.engine.log.rows.len();
    for (label, tab) in [
        ("Требуют внимания", Tab::Problems),
        ("Компоненты", Tab::Checks),
        ("События", Tab::All),
    ] {
        let messages = screen.press(&app, label);
        assert!(matches!(messages.as_slice(), [Message::Diagnostics(Event::Tab(t))] if *t == tab));
        run(&mut app, messages[0].clone());
        assert_eq!(app.diagnostics.tab, tab);
        assert_eq!(app.session.engine.log.rows.len(), n);
    }
    for (label, event) in [
        ("Окно консоли", Event::Console(true)),
        ("Очистить журнал", Event::Ask),
        ("Скопировать отчёт", Event::Copy),
        ("Сохранить", Event::Save),
        ("Проверить снова", Event::Check),
    ] {
        let messages = screen.press(&app, label);
        assert!(
            matches!(messages.as_slice(), [Message::Diagnostics(e)]
                if std::mem::discriminant(e) == std::mem::discriminant(&event)),
            "{label}: {messages:?}"
        );
    }
}

#[cfg(feature = "desktop")]
#[test]
fn stale_results_cannot_generate_false_errors() {
    let mut app = App::default();
    let n = app.session.engine.log.rows.len();
    let _ = app.update(Message::Saved(33, Err("stale".into())));
    assert_eq!(app.session.engine.log.rows.len(), n);
}
