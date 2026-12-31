//! The only network input is a loopback copy of the synthetic speech fixture.
//! Only live_pipeline permits a cloud translation request, after the simulated restart.
use super::{OUTPUTS, server::Server};
use crate::{
    App, Format, Message, Outcome,
    codex::Account,
    convert::Change,
    desktop::tests::{Screen, open, run, send},
    diagnostics::Area,
    local::Local,
    profile::{Choice, Status},
    session::{Action, Page},
    work::{Event as Work, Stage, State},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

const FIXTURE_SHA256: &str = "f444fbf6f185c9c866f1563ce6e73cf9e04b2b5e4e7835bc2d28d93e99d64c99";
const ENGLISH: &str = "This morning we opened the window and heard the birds singing. After breakfast we took the camera and went for a walk in the park.";

fn act(app: &mut App, event: Work) {
    let _ = send(app, Message::Work(event));
}
fn timestamps(text: &str) -> Vec<&str> {
    text.lines().filter(|line| line.contains("-->")).collect()
}
fn fixture() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa07/media/compatible.mp4");
    fs::read(path).expect("run scripts/conversion-fixtures.ps1 first")
}
#[derive(PartialEq)]
enum Translator {
    OfflineStub,
    Local(Local),
    Codex,
}
fn configure(app: &mut App, dir: &Path, missing: &Path, translator: &Translator) {
    match translator {
        Translator::Codex => {
            run(app, Message::Session(Action::Page(Page::Codex)));
            run(
                app,
                Message::Account(crate::account::Action::Check(Account::Check)),
            );
            assert!(!app.session.prefs.codex.model.is_empty());
        }
        Translator::Local(kind) => {
            run(app, Message::Session(Action::Page(Page::Codex)));
            run(
                app,
                Message::Session(Action::Translator(Choice::Local(*kind))),
            );
            assert_eq!(app.session.page, Page::Local(*kind));
            assert_eq!(app.session.prefs.translator().engine(), Some(*kind));
        }
        // The local profile has no login, even if the host has a shared session.
        Translator::OfflineStub => {
            app.session.prefs.codex.shared = false;
            app.session.prefs.codex.model = "offline-test-model".into();
        }
    }
    run(app, Message::Session(Action::Page(Page::Task)));
    let mut prefs = app.session.prefs.clone();
    prefs.speech.engine = "CUDA";
    prefs.folders[1] = Some(dir.to_owned());
    prefs.folders[2] = Some(dir.to_owned());
    prefs.folders[3] = Some(missing.to_owned());
    assert!(app.save_prefs(prefs));
}
fn check_files(app: &App) {
    let db = app.session.engine.profile.as_ref().unwrap();
    for made in app.work.current().unwrap().made.iter().flatten() {
        assert_eq!(
            crate::profile::file_hash(&made.path).unwrap(),
            db.result_info(made.job).unwrap().0
        );
    }
}
fn pipeline(dir: &Path, translator: Translator) {
    let bytes = fixture();
    if translator == Translator::Codex {
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), FIXTURE_SHA256);
    }
    let missing = dir.join("Перевод");
    let mut app = open(dir);
    configure(&mut app, dir, &missing, &translator);
    let server = Server::compatible(bytes);
    run(
        &mut app,
        Message::Work(Work::Url(server.url("compatible.mp4"))),
    );
    run(&mut app, Message::Work(Work::Submit));
    let m = app.work.current().unwrap();
    assert!(m.picks.info.is_some(), "{:?}", m.faults);
    assert_eq!(m.output(), 0);
    for event in [
        Work::Convert(Change::Container("MKV")),
        Work::Convert(Change::Mode("Всегда")),
        Work::Want(Stage::Translation, true),
        Work::Language("Английский"),
        Work::TextFormat(Format::Srt),
        Work::To("Русский"),
    ] {
        act(&mut app, event);
    }
    assert_eq!(app.work.current().unwrap().want, [true; 3]);
    run(&mut app, Message::Work(Work::Launch));
    assert_eq!(app.session.engine.pending(), 0);
    // The translation could not start, everything before it is safe.
    assert!(!missing.try_exists().unwrap());
    let m = app.work.current().unwrap();
    assert!(
        m.faults[2].as_ref().is_some_and(|e| e.contains("Перевод")),
        "{:?}",
        m.faults
    );
    assert_eq!(app.work.clip, Stage::Translation);
    assert_eq!(m.made[0].as_ref().unwrap().path.extension().unwrap(), "mkv");
    for (job, area) in
        app.session
            .engine
            .jobs
            .iter()
            .zip([Area::Speech, Area::Convert, Area::Download])
    {
        assert_eq!(job.status, Status::Done);
        let records: Vec<_> = app
            .session
            .engine
            .log
            .rows
            .iter()
            .filter(|row| row.job == Some(job.id) && row.area == area)
            .map(|row| row.outcome)
            .collect();
        assert_eq!(records, [Outcome::Done, Outcome::Started, Outcome::Queued]);
    }
    check_files(&app);
    let speech = m.made[1].clone().unwrap().path;
    // The server stops, so nothing after the restart can depend on the link.
    drop(server);
    drop(app);

    let mut app = open(dir);
    let id = app.work.items[0].id;
    run(&mut app, Message::Work(Work::Select(id)));
    let m = app.work.current().unwrap();
    assert_eq!(m.made[1].as_ref().unwrap().path, speech);
    assert_eq!(m.state(Stage::Translation, None), State::Fault);
    check_files(&app);
    let srt = fs::read_to_string(&speech).unwrap();
    let text: Vec<_> = srt
        .lines()
        .filter(|line| line.chars().any(char::is_alphabetic))
        .collect();
    assert_eq!(text.join(" "), ENGLISH);
    assert_eq!(
        crate::document::Document::parse(srt.clone(), Format::Srt)
            .unwrap()
            .count(),
        2
    );
    if translator == Translator::OfflineStub {
        return;
    }
    let before = app.session.engine.jobs.len();
    fs::create_dir(&missing).unwrap();
    run(&mut app, Message::Work(Work::Launch));
    assert_eq!(app.session.engine.jobs.len(), before + 1);
    let m = app.work.current().unwrap();
    let made = m.made[2]
        .as_ref()
        .unwrap_or_else(|| panic!("{:?}", m.faults));
    assert_eq!(made.path.parent(), Some(missing.as_path()));
    let translated = fs::read_to_string(&made.path).unwrap();
    assert_eq!(timestamps(&translated), timestamps(&srt));
    let lower = translated.to_lowercase();
    assert!(
        lower.contains("окн") && lower.contains("парк"),
        "{translated}"
    );
    assert_eq!(fs::read_to_string(&speech).unwrap(), srt);
    check_files(&app);
    drop(app);
    let app = open(dir);
    assert!(app.work.items[0].next_stage().is_none());
}

#[test]
#[ignore = "Локальный yt-dlp, FFmpeg, CUDA, small и синтетические дорожки. Без входа в Codex."]
fn local_pipeline() {
    let temp = tempfile::tempdir().unwrap();
    pipeline(temp.path(), Translator::OfflineStub);
}
#[test]
#[ignore = "Использует квоту Codex только для двух проверенных синтетических фраз."]
fn live_pipeline() {
    let dir = PathBuf::from(
        std::env::var_os("OPVID2_TEST_PROFILE")
            .expect("Specify a fresh OPVID2_TEST_PROFILE directory"),
    );
    assert!(dir.is_absolute());
    fs::create_dir_all(&dir).unwrap();
    assert!(
        fs::read_dir(&dir).unwrap().next().is_none(),
        "Test profile must be empty"
    );
    pipeline(&dir, Translator::Codex);
}
#[test]
#[ignore = "Локальная цепочка с распознаванием CUDA и переводом Argos без облака"]
fn native_argos_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    pipeline(dir.path(), Translator::Local(Local::Argos));
}
#[test]
#[ignore = "Локальная цепочка с распознаванием CUDA и тестовым NLLB"]
fn native_nllb_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    pipeline(dir.path(), Translator::Local(Local::Nllb));
}
#[test]
#[ignore = "Цепочка с Whisper CUDA и Gemma 4 E4B"]
fn native_gemma_e4b_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    pipeline(dir.path(), Translator::Local(Local::GemmaE4b));
}
#[test]
#[ignore = "Цепочка с Whisper CUDA и Gemma 4 26B A4B"]
fn native_gemma_26b_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    pipeline(dir.path(), Translator::Local(Local::Gemma26b));
}

/// The same path as the user takes: only visible buttons are pressed.
#[test]
#[ignore = "Нажатия в окне, локальный HTTP, yt-dlp, FFmpeg, Whisper CUDA и Argos"]
fn pointer_download_transcribe_translate() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    configure(
        &mut app,
        dir.path(),
        dir.path(),
        &Translator::Local(Local::Argos),
    );
    let mut screen = Screen::default();
    let mut press = |app: &mut App, label: &str| {
        for message in screen.press(app, label) {
            run(app, message);
        }
    };
    let server = Server::compatible(fixture());
    let url = Work::Url(server.url("compatible.mp4"));
    let _ = send(&mut app, Message::Work(url));
    run(&mut app, Message::Work(Work::Submit));
    assert_eq!(
        app.work.current().unwrap().picks.kind,
        OUTPUTS[0],
        "{:?}",
        app.work.current().unwrap().faults
    );
    act(&mut app, Work::Want(Stage::Translation, true));
    act(&mut app, Work::Language("Английский"));
    act(&mut app, Work::TextFormat(Format::Srt));
    press(&mut app, "Скачать, распознать и перевести");
    let m = app.work.current().unwrap();
    assert!(m.made.iter().all(Option::is_some), "{:?}", m.faults);
    for made in m.made.iter().flatten() {
        assert_eq!(made.path.parent(), Some(dir.path()));
    }
    let reader = &app.work.reader;
    let (speech, translated) = (reader.text(false), reader.text(true));
    assert!(speech.contains("morning"));
    assert!(translated.chars().any(|c| ('а'..='я').contains(&c)));
    assert_eq!(speech.lines().count(), translated.lines().count());
}
