//! The list, the chain of stages and the queue without external programs.
use super::*;
use crate::{
    App, Message,
    convert::Change,
    desktop::tests::{Desk, Screen, open, run, send},
    download::{Catalog, Link},
    profile::{Choice, Status},
    session::{Action, Page},
};
use event::Event as E;
use std::fs;

const SRT: &str = "1\r\n00:00:01,000 --> 00:00:02,500\r\nДоброе утро\r\n\r\n2\r\n00:01:03,000 --> 00:01:04,000\r\nПтицы поют\r\n";

fn catalog() -> Arc<Catalog> {
    Catalog::fixture(r#"{"title":"Утро: часть 1","id":"x","uploader":"Канал","duration":84,"formats":[{"format_id":"a","language":"ru","format_note":"dub","vcodec":"none","acodec":"mp4a","ext":"m4a"},{"format_id":"b","language":"en","format_note":"original","vcodec":"none","acodec":"mp4a","ext":"m4a"},{"format_id":"v","height":720,"width":1280,"vcodec":"avc1","acodec":"none","ext":"mp4"},{"format_id":"w","height":1080,"width":1920,"vcodec":"avc1","acodec":"none","ext":"mp4"}],"subtitles":{"ru":[{"ext":"vtt"}],"en":[{"ext":"vtt"}]}}"#.as_bytes())
}
fn act(app: &mut App, event: E) {
    let _ = send(app, Message::Work(event));
}
/// A link with known formats. Nothing is requested from the network.
fn link(app: &mut App) -> i64 {
    act(app, E::Url(String::new()));
    act(app, E::Url("https://example.org/clip".into()));
    let _checking = app.update(Message::Work(E::Submit));
    let id = app.work.selected.unwrap();
    let token = app.work.get(id).unwrap().checking.clone().unwrap();
    act(app, E::Checked(id, token, Ok(catalog())));
    id
}
#[test]
fn english_media_cards_preserve_source_titles_and_track_metadata() {
    use crate::i18n::Language;
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let mut screen = Screen::default();
    app.viewport = iced::Size::new(1420., 1600.);
    run(&mut app, Message::Language(Language::English));
    link(&mut app);
    app.work.current_mut().unwrap().title = "Скачать".into();
    let filename = app.work.current().unwrap().name.clone();
    let mut missed = Vec::new();
    for stage in [Stage::Video, Stage::Text, Stage::Translation] {
        act(&mut app, E::Want(stage, true));
        act(&mut app, E::Clip(stage));
        let labels = screen.texts(&app);
        assert!(labels.iter().any(|(s, _)| s == "Скачать"));
        for (s, _) in labels {
            if s.contains(|c| ('А'..='я').contains(&c))
                && s != "Скачать"
                && s != filename
                && !s.contains("Канал")
                && !s.contains(":\\")
            {
                missed.push((stage, s));
            }
        }
    }
    run(&mut app, Message::Language(Language::Russian));
    assert!(missed.is_empty(), "{missed:#?}");
}

fn folders(app: &mut App, dir: &Path) {
    let mut prefs = app.session.prefs.clone();
    prefs.folders = std::array::from_fn(|_| Some(dir.to_owned()));
    assert!(app.save_prefs(prefs));
}
fn text_file(app: &mut App, dir: &Path, name: &str) -> i64 {
    fs::write(dir.join(name), SRT).unwrap();
    run(app, Message::Work(E::Dropped(dir.join(name))));
    app.work.selected.unwrap()
}
/// Start the download and stop right before the external program.
fn downloading(app: &mut App, id: i64, path: &Path) -> i64 {
    let _plan = app.update(Message::Work(E::Launch));
    let request = run::request(app.work.get(id).unwrap()).unwrap();
    let _work = app.enqueue(Ok(run::Ready::Download(request, path.to_owned(), None)));
    app.work.active.as_ref().unwrap().job.unwrap()
}
/// The external program has written its file.
fn finished(app: &mut App, job: i64, path: &Path) {
    fs::write(path, b"result").unwrap();
    let db = app.session.engine.profile.clone().unwrap();
    let hash = crate::profile::file_hash(path).unwrap();
    db.mark(job, Status::Publishing, Some(hash)).unwrap();
    let _next = app.update(Message::Saved(job, Ok(path.to_owned())));
}

#[test]
fn every_choice_of_a_material_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = link(&mut app);
    let m = app.work.get(id).unwrap();
    assert_eq!(
        (m.title.as_str(), m.name.as_str()),
        ("Утро: часть 1", "Утро_ часть 1")
    );
    assert_eq!((m.length().as_str(), m.site.as_str()), ("01:24", "Сайт"));
    let low = m
        .picks
        .videos()
        .iter()
        .find(|v| v.to_string().contains("720"));
    let low = low.unwrap().clone();
    let english = m
        .picks
        .choices()
        .into_iter()
        .find(|a| a.id() == "b")
        .unwrap();
    for event in [
        E::Quality(low.clone()),
        E::MainAudio(english.clone()),
        E::Convert(Change::Container("MKV")),
        E::Name("Моё имя".into()),
        E::FolderPicked(id, Some(dir.path().to_owned())),
        E::Want(Stage::Translation, true),
        E::Language("Английский"),
        E::TextFormat(Format::Vtt),
        E::Unit("Слова"),
        E::To("Французский"),
        E::Style(STYLES[1]),
        E::TranslateTitle(false),
        E::Format(Format::Vtt),
    ] {
        act(&mut app, event);
    }
    let old = app.work.get(id).unwrap();
    assert_eq!(old.from, "Английский");
    let (saved, note) = (old.encode(), run::video_note(old));
    assert!(note.starts_with("720p"), "{note}");
    drop(app);
    let mut app = open(dir.path());
    let m = app.work.get(id).unwrap();
    assert_eq!(m.encode(), saved);
    assert_eq!(m.want, [true; 3]);
    assert_eq!(m.link.as_deref(), Some("https://example.org/clip"));
    assert!(m.picks.info.is_none() && run::video_note(m).starts_with("720p"));
    // The same choices are found in the formats that are read again.
    let _ = app.use_catalog(id, catalog());
    let m = app.work.get(id).unwrap();
    assert_eq!(m.picks.video.as_ref(), Some(&low));
    assert_eq!(m.picks.audio, [english]);
    assert_eq!(m.name, "Моё имя");
    // The link itself is never stored as plain text.
    let bytes = fs::read(dir.path().join("profile.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("example.org/clip"));
}

#[test]
fn a_finished_stage_leads_to_the_next_and_keeps_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let id = link(&mut app);
    act(&mut app, E::Want(Stage::Text, true));
    let path = dir.path().join("Утро_ часть 1.mp4");
    let job = downloading(&mut app, id, &path);
    let state = |app: &App, s| app.work.get(id).unwrap().state(s, app.work.active.as_ref());
    assert_eq!(state(&app, Stage::Video), State::Run);
    assert_eq!(state(&app, Stage::Text), State::Wait);
    // The settings of the running stage are fixed, the later ones are still open.
    act(&mut app, E::Name("Другое".into()));
    act(&mut app, E::What(2));
    let m = app.work.get(id).unwrap();
    assert_eq!((m.name.as_str(), m.output()), ("Утро_ часть 1", 0));
    // The bar only grows and follows the value in small steps.
    for done in [10, 40, 20] {
        act_progress(&mut app, job, done);
    }
    let a = app.work.active.as_mut().unwrap();
    assert_eq!(a.goal, 40.);
    assert!(a.shown < 40. && a.moving());
    for _ in 0..400 {
        a.glide();
    }
    assert_eq!(a.shown, 40.);
    assert_eq!(app.work.status(app.work.get(id).unwrap()).1, Filter::Work);
    finished(&mut app, job, &path);
    // The file is not a real video, so only its place in the chain matters here.
    let m = app.work.get(id).unwrap();
    assert_eq!(m.made[0].as_ref().unwrap().path, path);
    assert_eq!(app.work.active.as_ref().unwrap().stage, Stage::Text);
    assert_eq!(app.work.clip, Stage::Text);
    let _ = app.enqueue(Err("Запись повреждена.".into()));
    assert_eq!(state(&app, Stage::Text), State::Fault);
    assert_eq!(app.work.count(Filter::Bad), 1);
    let screen = &mut Screen::default();
    assert!(screen.shows(&app, "Запись повреждена."));
    // Turning the failed stage off takes the message away.
    act(&mut app, E::Want(Stage::Text, false));
    assert_eq!(app.work.count(Filter::Done), 1);
    drop(app);
    let app = open(dir.path());
    assert!(app.work.get(id).unwrap().made[0].is_some());
    assert_eq!(app.work.items.len(), 1);
}
fn act_progress(app: &mut App, job: i64, done: usize) {
    let _ = app.update(Message::Progress(job, done, 100));
}

#[test]
fn a_stopped_or_failed_download_can_be_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let id = link(&mut app);
    let path = dir.path().join("a.mp4");
    let job = downloading(&mut app, id, &path);
    act(&mut app, E::Stop);
    assert!(app.work.active.as_ref().unwrap().token.cancelled());
    let _ = app.update(Message::Saved(job, Err("Остановлено".into())));
    assert!(app.work.active.is_none());
    let m = app.work.get(id).unwrap();
    assert!(m.faults[0].is_none() && m.next_stage() == Some(Stage::Video));
    assert_eq!(app.work.toast.as_ref().unwrap().text, "Остановлено");
    let job = downloading(&mut app, id, &path);
    let _ = app.update(Message::Saved(job, Err("Сайт не отвечает.".into())));
    let m = app.work.get(id).unwrap();
    assert_eq!(m.faults[0].as_deref(), Some("Сайт не отвечает."));
    // The main button reads the link again before the next attempt.
    let _checking = app.update(Message::Work(E::Main));
    let m = app.work.get(id).unwrap();
    assert!(m.checking.is_some() && m.faults[0].is_none());
    act(&mut app, E::Launch);
    assert!(app.work.active.is_none());
}

#[test]
fn the_queue_runs_in_order_and_a_material_can_leave_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let first = link(&mut app);
    let job = downloading(&mut app, first, &dir.path().join("1.mp4"));
    let second = link(&mut app);
    act(&mut app, E::Launch);
    let third = link(&mut app);
    act(&mut app, E::Launch);
    act(&mut app, E::Launch);
    assert_eq!(app.work.queue, [second, third]);
    let status = |app: &App, id| app.work.status(app.work.get(id).unwrap()).0;
    assert_eq!(status(&app, second), "В очереди");
    act(&mut app, E::Select(second));
    let screen = &mut Screen::default();
    screen.act(&mut app, "Убрать из очереди");
    assert_eq!(app.work.queue, [third]);
    finished(&mut app, job, &dir.path().join("1.mp4"));
    assert_eq!(app.work.active.as_ref().unwrap().material, third);
    assert!(app.work.queue.is_empty());
    // The open material does not jump to the one that has started.
    assert_eq!(app.work.selected, Some(second));
    assert_eq!(status(&app, first), "Готово");
    assert_eq!(status(&app, second), "Готово к запуску");
}

#[test]
fn removing_waits_for_undo_and_then_forgets_the_material() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let ids: Vec<_> = (0..3).map(|_| link(&mut app)).collect();
    act(&mut app, E::Select(ids[1]));
    act(&mut app, E::Remove(ids[1]));
    assert_eq!(app.work.items.len(), 2);
    // The neighbour takes its place and the notice offers to undo.
    assert_eq!(app.work.selected, Some(ids[0]));
    let screen = &mut Screen::default();
    screen.act(&mut app, "Вернуть");
    let order: Vec<_> = app.work.items.iter().map(|m| m.id).collect();
    assert_eq!(order, [ids[2], ids[1], ids[0]]);
    assert_eq!(app.work.selected, Some(ids[1]));
    assert!(app.work.gone.is_none() && app.work.toast.is_none());
    // The program was closed before the time ran out: nothing is lost.
    act(&mut app, E::Remove(ids[1]));
    drop(app);
    let mut app = open(dir.path());
    assert_eq!(app.work.items.len(), 3);
    act(&mut app, E::Select(ids[1]));
    act(&mut app, E::Remove(ids[1]));
    let serial = app.work.toast.as_ref().unwrap().serial;
    act(&mut app, E::Expire(serial + 1));
    assert!(app.work.gone.is_some());
    run(&mut app, Message::Work(E::Expire(serial)));
    assert!(app.work.gone.is_none() && app.work.leaving.is_empty());
    drop(app);
    assert_eq!(open(dir.path()).work.items.len(), 2);
}
/// Three finished stages of one link, with their files on the disk.
fn complete(app: &mut App, dir: &Path) -> (i64, [PathBuf; 3]) {
    let id = link(app);
    act(app, E::Want(Stage::Translation, true));
    let files = ["a.mp4", "a.srt", "b.ru.srt"].map(|n| dir.join(n));
    let job = downloading(app, id, &files[0]);
    finished(app, job, &files[0]);
    let _ = app.enqueue(Err("Запись повреждена.".into()));
    for (i, path) in files.iter().enumerate().skip(1) {
        fs::write(path, SRT).unwrap();
        let db = app.session.engine.profile.clone().unwrap();
        let row = db
            .enqueue_download(path.clone(), "fixture".into(), None)
            .unwrap();
        db.mark(
            row.id,
            Status::Done,
            Some(crate::profile::file_hash(path).unwrap()),
        )
        .unwrap();
        db.assign_job(row.id, id).unwrap();
        app.work.jobs.insert(row.id, id);
        app.work.get_mut(id).unwrap().made[i] = Some(Made {
            job: row.id,
            path: path.clone(),
            note: "SRT".into(),
        });
    }
    app.keep(id);
    (id, files)
}
#[test]
fn result_buttons_reveal_three_distinct_files_in_one_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let (_, paths) = complete(&mut app, dir.path());
    let mut screen = Screen::default();
    use crate::i18n::Language;
    for (language, labels) in [
        (Language::Russian, ["Видео", "Транскрибация", "Перевод"]),
        (Language::English, ["Video", "Transcription", "Translation"]),
    ] {
        run(&mut app, Message::Language(language));
        for width in [420., 760., 860., 1001., 1180., 1520.] {
            app.viewport = iced::Size::new(width, 700.);
            let texts = screen.texts(&app);
            let mut right = 0.;
            let mut y = None;
            for (label, path) in labels.iter().zip(&paths) {
                let (_, rect) = texts.iter().rev().find(|(s, _)| s == label).unwrap();
                assert!(
                    rect.x >= right && rect.x + rect.width <= width,
                    "{width} {label}"
                );
                right = rect.x + rect.width;
                let at = rect.center();
                assert_eq!(*y.get_or_insert(at.y), at.y);
                let messages = screen.click(&app, at.x, at.y);
                assert!(
                    matches!(messages.as_slice(), [Message::Work(E::Reveal(p))] if p == path),
                    "{width} {label} {messages:?}"
                );
            }
        }
    }
    run(&mut app, Message::Language(Language::Russian));
}

#[test]
fn unfinished_translation_cannot_reveal_the_video_and_can_still_be_started() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let (id, paths) = complete(&mut app, dir.path());
    let m = app.work.get_mut(id).unwrap();
    m.made[2] = None;
    m.want[2] = false;
    let mut screen = Screen::default();
    for width in [420., 1000., 1520.] {
        app.viewport = iced::Size::new(width, 700.);
        let texts = screen.texts(&app);
        let click_last = |screen: &mut Screen, label| {
            let (_, rect) = texts.iter().rev().find(|(s, _)| s == label).unwrap();
            screen.click(&app, rect.center().x, rect.center().y)
        };
        assert!(click_last(&mut screen, "Перевод").is_empty());
        assert!(matches!(
            click_last(&mut screen, "Транскрибация").as_slice(),
            [Message::Work(E::Reveal(p))] if p == &paths[1]
        ));
        assert!(matches!(
            click_last(&mut screen, "Перевести").as_slice(),
            [Message::Work(E::Add(Stage::Translation))]
        ));
    }
}

#[test]
fn result_paths_distinguish_local_audio_and_documents_from_video() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = text_file(&mut app, dir.path(), "walk.srt");
    let m = app.work.get(id).unwrap();
    assert!(m.result_path(Stage::Video).is_none());
    assert_eq!(m.result_path(Stage::Text), m.source.as_deref());
    assert!(m.result_path(Stage::Translation).is_none());
    let path = dir.path().join("voice.wav");
    let _opening = app.update(Message::Work(E::Dropped(path.clone())));
    let m = app.work.current().unwrap();
    assert_eq!(m.result_path(Stage::Video), Some(path.as_path()));
    assert!(m.result_path(Stage::Text).is_none());
}

#[test]
fn the_bin_clears_the_computer_from_the_whole_material() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let other = text_file(&mut app, dir.path(), "own.ru.srt");
    let (id, files) = complete(&mut app, dir.path());
    // An earlier attempt of the same material has left a file as well.
    act(&mut app, E::Redo(Stage::Video));
    let token = app.work.get(id).unwrap().checking.clone().unwrap();
    act(&mut app, E::Checked(id, token, Ok(catalog())));
    let second = dir.path().join("second.mp4");
    let job = downloading(&mut app, id, &second);
    act(&mut app, E::Remove(id));
    assert_eq!(
        app.work.toast.as_ref().unwrap().text,
        "Сначала остановите задачу"
    );
    finished(&mut app, job, &second);
    // The files are named first, nothing disappears before the answer.
    act(&mut app, E::Remove(id));
    let screen = &mut Screen::default();
    for name in ["second.mp4", "a.mp4", "a.srt", "b.ru.srt"] {
        assert!(screen.shows(&app, name), "{name}");
    }
    act(&mut app, E::CloseDialog);
    assert!(files.iter().all(|f| f.is_file()) && app.work.get(id).is_some());
    act(&mut app, E::Remove(id));
    let erase = screen.press(&app, "Удалить навсегда").pop().unwrap();
    run(&mut app, erase);
    assert!(files.iter().chain([&second]).all(|f| !f.exists()));
    assert!(app.work.get(id).is_none() && app.work.leaving.is_empty());
    assert!(app.work.url.is_empty());
    // The user's own file has no results: it only leaves the list.
    act(&mut app, E::Remove(other));
    assert!(app.work.dialog.is_none() && app.work.gone.is_some());
    act(&mut app, E::Undo);
    assert!(dir.path().join("own.ru.srt").is_file());
    drop(app);
    let app = open(dir.path());
    assert_eq!(app.work.items.len(), 1);
    drop(app);
    let bytes = fs::read(dir.path().join("profile.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("second.mp4"));
}
#[test]
fn changed_output_stops_the_entire_erase_and_allows_list_only_removal() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let (id, files) = complete(&mut app, dir.path());
    act(&mut app, E::Remove(id));
    fs::write(&files[2], b"replacement").unwrap();
    run(&mut app, Message::Work(E::Erase));
    assert!(app.work.get(id).is_some());
    assert!(files.iter().all(|path| path.is_file()));
    assert_eq!(fs::read(&files[2]).unwrap(), b"replacement");
    act(&mut app, E::Remove(id));
    run(&mut app, Message::Work(E::RemoveEntry));
    assert!(app.work.get(id).is_none());
    assert!(files.iter().all(|path| path.is_file()));
}

#[test]
fn an_output_used_as_another_input_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let (id, files) = complete(&mut app, dir.path());
    run(&mut app, Message::Work(E::Dropped(files[1].clone())));
    assert_ne!(app.work.selected, Some(id));
    act(&mut app, E::Remove(id));
    run(&mut app, Message::Work(E::Erase));
    assert!(files[1].is_file());
    assert!(!files[0].exists());
}

#[test]
fn completed_model_download_does_not_pin_recognition_to_100() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let id = link(&mut app);
    let job = downloading(&mut app, id, &dir.path().join("test.mp4"));
    app.work.active.as_mut().unwrap().stage = Stage::Text;
    app.asset_progress(
        job,
        crate::models::Progress {
            file: "ggml-base.bin",
            phase: crate::models::Phase::Verify,
            done: 100,
            total: 100,
        },
    );
    let active = app.work.active.as_mut().unwrap();
    assert_eq!(active.goal, 100.);
    active.shown = 100.;
    act_progress(&mut app, job, 3);
    let active = app.work.active.as_ref().unwrap();
    assert_eq!((active.shown, active.goal), (0., 3.));
    assert!(active.note.is_none() && app.session.speech_asset.is_none());
}

#[test]
fn a_file_that_another_material_owns_now_is_never_erased() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let path = dir.path().join("1.mp4");
    let first = link(&mut app);
    let job = downloading(&mut app, first, &path);
    finished(&mut app, job, &path);
    fs::remove_file(&path).unwrap();
    let second = link(&mut app);
    let job = downloading(&mut app, second, &path);
    finished(&mut app, job, &path);
    act(&mut app, E::Remove(first));
    assert!(app.work.dialog.is_none() && app.work.gone.is_some());
    assert!(path.is_file());
    act(&mut app, E::Remove(second));
    assert!(matches!(&app.work.dialog, Some(Dialog::Erase(e)) if e.files == [path]));
}
#[test]
fn stages_are_switched_on_the_clips_and_the_next_link_repeats_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let id = link(&mut app);
    let want = |app: &App, id| app.work.get(id).unwrap().want;
    assert_eq!(want(&app, id), [true, false, false]);
    act(&mut app, E::Want(Stage::Translation, true));
    assert_eq!(want(&app, id), [true; 3]);
    // The clip that is open does not change.
    assert_eq!(app.work.clip, Stage::Video);
    act(&mut app, E::Want(Stage::Video, false));
    assert_eq!(want(&app, id), [false; 3]);
    assert_eq!(
        app.work.status(app.work.get(id).unwrap()).0,
        "Этапы выключены"
    );
    act(&mut app, E::Main);
    assert!(app.work.active.is_none() && want(&app, id) == [false; 3]);
    act(&mut app, E::Want(Stage::Text, true));
    assert_eq!(want(&app, id), [true, true, false]);
    let next = link(&mut app);
    assert_eq!(want(&app, next), [true, true, false]);
    // A later stage can still be added while the file is being downloaded.
    let path = dir.path().join("a.mp4");
    let job = downloading(&mut app, next, &path);
    act(&mut app, E::Want(Stage::Video, false));
    act(&mut app, E::Want(Stage::Translation, true));
    assert_eq!(want(&app, next), [true; 3]);
    let m = app.work.get(next).unwrap();
    let state = m.state(Stage::Translation, app.work.active.as_ref());
    assert_eq!(state, State::Wait);
    assert_eq!(m.switch(Stage::Translation, state), Some(true));
    assert_eq!(m.switch(Stage::Video, State::Run), None);
    finished(&mut app, job, &path);
    // Extra work with a finished file is not a habit.
    let _ = app.enqueue(Err("Запись повреждена.".into()));
    act(&mut app, E::Want(Stage::Text, false));
    assert_eq!(app.work.chain, [true; 2]);
    drop(app);
    let mut app = open(dir.path());
    assert_eq!(app.work.chain, [true; 2]);
    act(&mut app, E::Chain(Stage::Text, false));
    assert_eq!(app.work.chain, [false; 2]);
}
#[test]
fn the_list_beside_the_material_stays_as_it_was_left() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let screen = &mut Screen::default();
    let list = |screen: &mut Screen, app: &App| screen.shows(app, "Готовые");
    let sizes = [(1520., 940.), (900., 700.), (760., 700.)];
    for shown in [true, false] {
        for (w, h) in sizes {
            app.viewport = iced::Size::new(w, h);
            assert_eq!(list(screen, &app), shown, "{w}");
        }
        app.viewport = iced::Size::new(1520., 940.);
        act(&mut app, E::Panel);
    }
    act(&mut app, E::Panel);
    assert!(!app.work.panel);
    // A small window has room for one of them, the choice is not changed there.
    app.viewport = iced::Size::new(500., 700.);
    act(&mut app, E::Panel);
    assert!(list(screen, &app) && !app.work.panel);
    act(&mut app, E::Panel);
    assert!(!list(screen, &app));
    drop(app);
    let mut app = open(dir.path());
    app.viewport = iced::Size::new(1520., 940.);
    assert!(!list(screen, &app));
    // The search needs the list.
    act(&mut app, E::FocusSearch);
    assert!(list(screen, &app));
}
#[test]
#[ignore = "Локальный тестовый видеоролик и FFmpeg."]
fn local_video_preview_is_cached_and_old_history_is_backfilled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Первый кадр.mp4");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa06/media");
    fs::copy(fixture.join("clip.part.01.mp4"), &path).unwrap();
    let mut app = open(dir.path());
    run(&mut app, Message::Work(E::Dropped(path.clone())));
    let m = app.work.current().unwrap();
    assert!(m.cover.is_some() && m.faults[0].is_none());
    let id = m.id;
    let db = app.session.engine.profile.clone().unwrap();
    let jpeg = db.materials().unwrap().remove(0).cover.unwrap();
    let picture = image::load_from_memory(&jpeg).unwrap().to_rgb8();
    assert_eq!(picture.dimensions(), (320, 180));
    let first = image::open(fixture.join("cover.jpg"))
        .unwrap()
        .thumbnail(320, 180)
        .to_rgb8();
    let error = picture
        .iter()
        .zip(first.iter())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum::<u64>()
        / picture.len() as u64;
    assert!(error < 12, "first frame changed: {error}");
    drop(db);
    drop(app);
    let app = open(dir.path());
    assert!(app.work.get(id).unwrap().cover.is_some());
    app.session
        .engine
        .profile
        .as_ref()
        .unwrap()
        .save_cover(id, &[])
        .unwrap();
    drop(app);
    let mut app = open(dir.path());
    assert!(app.work.get(id).unwrap().cover.is_none());
    let backfill = app.history_previews(0);
    Desk::default().drive(&mut app, backfill);
    assert!(app.work.get(id).unwrap().cover.is_some());
    assert!(app.work.selected.is_none());
    assert_eq!(
        fs::read(path).unwrap(),
        fs::read(fixture.join("clip.part.01.mp4")).unwrap()
    );
}

#[test]
fn broom_returns_home_and_the_finished_material_reopens_from_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let id = link(&mut app);
    let path = dir.path().join("clip.mp4");
    let job = downloading(&mut app, id, &path);
    finished(&mut app, job, &path);
    let mut screen = Screen::default();
    app.viewport = iced::Size::new(1236., 904.);
    app.work.panel = false;
    // The two adjacent 36px buttons in the caption, with an 8px gap.
    let x = app.viewport.width - 26. - 18.;
    let y = 64. + 20. + 42.;
    assert!(app.session.engine.warning.is_none());
    let menu = screen.click(&app, x - 44., y);
    assert!(matches!(menu.as_slice(), [Message::Work(E::Menu)]));
    let messages = screen.click(&app, x, y);
    assert!(matches!(messages.as_slice(), [Message::Work(E::Home)]));
    for message in messages {
        run(&mut app, message);
    }
    assert!(screen.shows(&app, "Вставить ссылку"));
    assert!(app.work.selected.is_none() && !app.work.panel);
    assert!(app.work.url.is_empty() && app.work.added.is_empty());
    act(&mut app, E::Panel);
    screen.act(&mut app, "Утро: часть 1");
    assert_eq!(app.work.selected, Some(id));
    drop(app);
    let app = open(dir.path());
    let result = app.work.get(id).unwrap().made[0].as_ref().unwrap();
    assert_eq!(result.job, job);
    assert_eq!(result.path, path);
    assert_eq!(fs::read(&path).unwrap(), b"result");
}

#[test]
fn returning_home_keeps_the_queue_running_without_reopening_materials() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let first = link(&mut app);
    let path = dir.path().join("first.mp4");
    let job = downloading(&mut app, first, &path);
    let second = link(&mut app);
    act(&mut app, E::Launch);
    act(&mut app, E::Select(first));
    act(&mut app, E::Home);
    assert!(!app.work.running(first).unwrap().token.cancelled());
    assert_eq!(app.work.queue, [second]);
    finished(&mut app, job, &path);
    assert!(app.work.selected.is_none());
    assert!(app.work.running(second).is_some());
}

#[test]
fn home_releases_the_open_text_but_keeps_a_new_link_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = text_file(&mut app, dir.path(), "walk.srt");
    run(&mut app, Message::Work(E::Clip(Stage::Text)));
    let text = app.work.reader.text(false);
    assert!(!text.is_empty());
    let draft = "https://example.org/next";
    act(&mut app, E::Url(draft.into()));
    act(&mut app, E::Home);
    assert!(app.work.reader.all.is_empty());
    assert_eq!(app.work.url, draft);
    run(&mut app, Message::Work(E::Select(id)));
    run(&mut app, Message::Work(E::Clip(Stage::Text)));
    assert_eq!(app.work.reader.text(false), text);
}

#[test]
fn the_link_stays_in_the_field_and_is_not_added_twice() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let url = "https://example.org/clip";
    let paste = || Message::Work(E::Pasted(Some(url.into())));
    let _check = app.update(paste());
    assert_eq!(app.work.url, url);
    let first = app.work.selected;
    let _check = app.update(paste());
    let _check = app.update(Message::Work(E::Submit));
    assert_eq!((app.work.items.len(), app.work.selected), (1, first));
    assert_eq!(app.work.url, url);
    // A second link typed after the first one adds only itself.
    act(&mut app, E::Url(format!("{url}https://example.org/2")));
    let _check = app.update(Message::Work(E::Submit));
    assert_eq!(app.work.items.len(), 2);
    // A cleared field starts from the beginning.
    act(&mut app, E::Url(String::new()));
    let _check = app.update(paste());
    assert_eq!(app.work.items.len(), 3);
    let id = app.work.selected.unwrap();
    act(&mut app, E::Remove(id));
    let serial = app.work.toast.as_ref().unwrap().serial;
    run(&mut app, Message::Work(E::Expire(serial)));
    assert!(app.work.url.is_empty());
}
#[test]
fn the_translation_shows_its_size_like_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = text_file(&mut app, dir.path(), "a.en.srt");
    let path = dir.path().join("b.ru.srt");
    fs::write(&path, SRT).unwrap();
    app.work.get_mut(id).unwrap().made[2] = Some(Made {
        job: 5,
        path,
        note: "Русский, SRT".into(),
    });
    for _ in 0..2 {
        run(&mut app, Message::Work(E::Clip(Stage::Text)));
        run(&mut app, Message::Work(E::Clip(Stage::Translation)));
        let made = app.work.get(id).unwrap().made[2].clone().unwrap();
        assert_eq!(made.note, "Русский, SRT, 21 знак");
    }
    // The copy is offered under the name of the translation.
    act(&mut app, E::SaveAs);
    assert!(matches!(&app.work.dialog, Some(Dialog::Save(s)) if s.name == "b"));
}

#[test]
fn text_is_shown_copied_and_saved_under_a_free_name() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = text_file(&mut app, dir.path(), "Прогулка.ru.srt");
    let mut prefs = app.session.prefs.clone();
    prefs.folders[0] = Some(out.path().to_owned());
    assert!(app.save_prefs(prefs));
    let mut desk = Desk::default();
    desk.run(&mut app, Message::Work(E::Clip(Stage::Text)));
    assert_eq!(app.work.reader.text(false), "Доброе утро\r\nПтицы поют");
    let screen = &mut Screen::default();
    for part in ["01:03", "Птицы поют"] {
        assert!(screen.shows(&app, part), "{:?}", screen.texts(&app));
    }
    let copy = screen.press(&app, "Копировать").pop().unwrap();
    desk.run(&mut app, copy);
    assert_eq!(desk.clipboard.as_deref(), Some("Доброе утро\r\nПтицы поют"));
    assert_eq!(app.work.toast.as_ref().unwrap().text, "Текст скопирован");
    for (format, name) in [
        (Format::Srt, "Прогулка.ru.srt"),
        (Format::Srt, "Прогулка.ru (2).srt"),
        (Format::Text, "Прогулка.ru.txt"),
        (Format::Vtt, "Прогулка.ru.vtt"),
    ] {
        screen.act(&mut app, "Сохранить как");
        act(&mut app, E::SaveFormat(format));
        let save = screen.press(&app, "Сохранить").pop().unwrap();
        desk.run(&mut app, save);
        assert!(app.work.dialog.is_none(), "{name}");
        let saved = fs::read_to_string(out.path().join(name)).unwrap();
        assert!(saved.contains("Птицы поют"));
        assert_eq!(saved.contains("-->"), format != Format::Text);
    }
    // An empty name and a missing folder stay in the dialog.
    act(&mut app, E::SaveAs);
    act(&mut app, E::SaveName("  ".into()));
    desk.run(&mut app, Message::Work(E::SaveNow));
    assert!(screen.shows(&app, "Введите имя файла."));
    act(&mut app, E::SaveName("Копия".into()));
    drop(out);
    desk.run(&mut app, Message::Work(E::SaveNow));
    let Some(Dialog::Save(s)) = &app.work.dialog else {
        panic!("the dialog has to stay open")
    };
    assert!(s.error.as_ref().unwrap().contains("Папка"));
    desk.run(&mut app, Message::Escape);
    assert!(app.work.dialog.is_none() && app.work.selected == Some(id));
}
#[test]
fn pasting_takes_links_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let mut desk = Desk {
        clipboard: Some("просто текст".into()),
        ..Desk::default()
    };
    desk.run(&mut app, Message::Work(E::Paste));
    assert!(app.work.items.is_empty());
    let said = |app: &App| app.work.toast.as_ref().unwrap().text.clone();
    assert_eq!(said(&app), "В буфере нет ссылки на видео");
    let two = "https://example.org/1\nслово https://example.org/2";
    let _checks = app.update(Message::Work(E::Pasted(Some(two.into()))));
    assert_eq!(app.work.items.len(), 2);
    assert!(app.work.items.iter().all(|m| m.checking.is_some()));
    // A wrong address in the field is explained and adds nothing.
    act(&mut app, E::Url("file:///C:/secret".into()));
    act(&mut app, E::Submit);
    assert_eq!(app.work.items.len(), 2);
    assert!(!said(&app).is_empty());
    assert_eq!(app.work.url, "file:///C:/secret");
    act(&mut app, E::Dropped("C:/program.exe".into()));
    assert!(said(&app).contains("Формат не поддерживается"));
}

#[test]
fn a_moved_file_is_found_by_its_content() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = text_file(&mut app, dir.path(), "a.ru.srt");
    let moved = dir.path().join("other.srt");
    fs::rename(dir.path().join("a.ru.srt"), &moved).unwrap();
    let wrong = dir.path().join("wrong.srt");
    fs::write(&wrong, SRT.replace("Птицы", "Кошки")).unwrap();
    run(&mut app, Message::Work(E::SourcePicked(id, Some(wrong))));
    assert!(app.work.toast.as_ref().unwrap().text.contains("другое"));
    assert!(
        app.work
            .get(id)
            .unwrap()
            .source
            .as_ref()
            .unwrap()
            .ends_with("a.ru.srt")
    );
    let plain = dir.path().join("a.txt");
    fs::write(&plain, "x").unwrap();
    run(&mut app, Message::Work(E::SourcePicked(id, Some(plain))));
    assert!(
        app.work
            .toast
            .as_ref()
            .unwrap()
            .text
            .contains("том же формате")
    );
    act(&mut app, E::FindSource);
    assert_eq!(Screen::default().press(&app, "Указать файл").len(), 1);
    run(
        &mut app,
        Message::Work(E::SourcePicked(id, Some(moved.clone()))),
    );
    assert_eq!(app.work.get(id).unwrap().source.as_ref(), Some(&moved));
    assert!(app.work.dialog.is_none());
}

#[test]
fn a_new_translator_drops_blocks_of_the_previous_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = text_file(&mut app, dir.path(), "a.ru.srt");
    app.work.get_mut(id).unwrap().saved = Some((3, 9));
    let m = |app: &App| {
        let m = app.work.get(id).unwrap();
        (m.saved, m.state(Stage::Translation, None))
    };
    assert_eq!(m(&app).1, State::Pause);
    assert_eq!(
        app.work.status(app.work.get(id).unwrap()).0,
        "Перевод остановлен, 33%"
    );
    let choice = Choice::Local(crate::Local::Argos);
    run(&mut app, Message::Session(Action::Translator(choice)));
    assert_eq!(m(&app), (None, State::Set));
    // So does another language of the same translator.
    app.work.get_mut(id).unwrap().saved = Some((3, 9));
    act(&mut app, E::Select(id));
    act(&mut app, E::To("Немецкий"));
    assert_eq!(m(&app), (None, State::Set));
    // Argos knows two languages, the refusal comes before the start.
    act(&mut app, E::Launch);
    let m = app.work.get(id).unwrap();
    assert!(m.faults[2].is_some() && app.work.active.is_none());
    // Choosing the source language swaps the pair instead of breaking it.
    act(&mut app, E::To("Русский"));
    let m = app.work.get(id).unwrap();
    assert_eq!((m.from, m.to), ("Немецкий", "Русский"));
}

#[test]
fn the_list_filters_searches_and_shows_more() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    for i in 0..PAGE + 5 {
        let mut m = Material::new(Kind::Doc, &app.session.prefs);
        m.title = format!("Запись {i}");
        m.source = Some(dir.path().join(format!("{i}.txt")));
        let db = app.session.engine.profile.clone().unwrap();
        db.add_material(&m.encode(), None, None).unwrap();
    }
    app.load_materials();
    app.viewport.height = 4000.;
    let screen = &mut Screen::default();
    assert!(!screen.shows(&app, "Запись 0"));
    screen.act(&mut app, "Показать ещё 25");
    assert!(screen.shows(&app, "Запись 0"));
    act(&mut app, E::Search("запись 12".into()));
    assert_eq!(app.work.filtered().len(), 1);
    assert_eq!(app.work.visible, PAGE);
    act(&mut app, E::Search(String::new()));
    act(&mut app, E::Filter(Filter::Bad));
    assert!(app.work.filtered().is_empty());
    act(&mut app, E::Filter(Filter::Done));
    assert_eq!(app.work.filtered().len(), PAGE + 5);
    // The dates are written like in the design.
    app.work.days = ("2026-12-31".into(), "2026-12-30".into());
    let day = |created: &str| {
        let mut m = Material::new(Kind::Doc, &app.session.prefs);
        m.created = created.into();
        app.work.day(&m)
    };
    assert_eq!(day("2026-12-31 10:00:00"), "Сегодня");
    assert_eq!(day("2026-12-30 23:59:00"), "Вчера");
    assert_eq!(day("2026-03-08 10:00:00"), "8 марта");
    assert_eq!(day("2025-03-08 10:00:00"), "8 марта 2025");
    assert_eq!(day("плохая запись"), "Раньше");
}

#[test]
fn quick_cover_never_falls_back_to_video_when_refreshing_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let original = link(&mut app);
    app.work.current_mut().unwrap().picks.stale = true;
    act(&mut app, E::Quick(4));
    let id = app.work.items[0].id;
    let token = app.work.items[0].checking.clone().unwrap();
    assert_eq!(app.work.queue, [id]);
    act(&mut app, E::Quick(4));
    assert_eq!(app.work.items.len(), 2);
    act(&mut app, E::Checked(id, token, Ok(catalog())));
    assert_eq!(app.work.selected, Some(original));
    assert!(app.work.active.is_none() && app.work.queue.is_empty());
    assert_eq!(app.work.get(id).unwrap().output(), 4);
    assert_eq!(
        app.work.get(id).unwrap().faults[0].as_deref(),
        Some("У этого видео нет обложки")
    );
}

#[test]
fn the_same_link_gives_a_cover_or_subtitles_as_a_new_material() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = link(&mut app);
    act(&mut app, E::Quick(3));
    let new = app.work.current().unwrap();
    assert_ne!(new.id, id);
    assert_eq!((new.output(), new.title.as_str()), (3, "Утро: часть 1"));
    assert_eq!(new.extension(), "srt");
    assert_eq!(new.state(Stage::Text, None), State::Na);
    // This catalog has no cover: nothing is added.
    act(&mut app, E::Select(id));
    let had = catalog().outputs().contains(&OUTPUTS[4]);
    act(&mut app, E::Quick(4));
    assert_eq!(app.work.items.len(), 2 + usize::from(had));
    // The speech of the audio is recognized in the language of the track.
    act(&mut app, E::Select(id));
    act(&mut app, E::What(2));
    assert_eq!(
        app.work.get(id).unwrap().state(Stage::Text, None),
        State::Off
    );
    assert_eq!(app.work.get(id).unwrap().clip_name(), "Аудио");
}

#[test]
fn a_video_after_translated_subtitles_needs_no_second_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = link(&mut app);
    act(&mut app, E::What(3));
    act(&mut app, E::Want(Stage::Translation, true));
    let m = app.work.get_mut(id).unwrap();
    m.made[2] = Some(Made {
        job: 1,
        path: dir.path().join("a.ru.srt"),
        note: "Русский, SRT".into(),
    });
    act(&mut app, E::What(0));
    let m = app.work.get(id).unwrap();
    assert_eq!(m.extension(), "mp4");
    assert!(m.want[2] && !m.want[1]);
}

#[test]
fn the_keyboard_follows_the_main_button_of_a_finished_material() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = link(&mut app);
    let m = app.work.get_mut(id).unwrap();
    m.want = [true, false, false];
    m.made[0] = Some(Made {
        job: 1,
        path: dir.path().join("a.mp4"),
        note: "240p, MP4".into(),
    });
    assert!(m.next_stage().is_none());
    act(&mut app, E::Main);
    assert_eq!(app.work.clip, Stage::Text);
    assert!(app.work.get(id).unwrap().want[1]);
    let m = app.work.get_mut(id).unwrap();
    m.made[1] = Some(Made {
        job: 2,
        path: dir.path().join("a.srt"),
        note: "SRT".into(),
    });
    act(&mut app, E::Main);
    assert_eq!(app.work.clip, Stage::Translation);
    assert!(app.work.get(id).unwrap().want[2]);
}

#[test]
fn video_site_names_respect_domain_boundaries() {
    let site = |s: &str| event::site(&Link::parse(s).unwrap());
    for (host, expected) in [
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
        ("tmz.com", "TMZ"),
    ] {
        assert_eq!(site(&format!("https://{host}/video")), expected);
        assert_eq!(site(&format!("https://m.{host}/video")), expected);
        assert_eq!(site(&format!("https://not{host}/video")), "Сайт");
        assert_eq!(site(&format!("https://{host}.example/video")), "Сайт");
        assert_eq!(site(&format!("https://example.org/{host}/video")), "Сайт");
    }
    assert_eq!(site("https://VKVIDEO.RU./video-1_2"), "VK Видео");
}

#[test]
fn landing_sites_fit_in_one_or_two_rows_in_both_languages() {
    use crate::i18n::Language;
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let mut screen = Screen::default();
    for (language, label) in [
        (Language::Russian, "VK Видео"),
        (Language::English, "VK Video"),
    ] {
        language.activate();
        for (width, rows) in [(460., 2), (1520., 1)] {
            app.viewport = iced::Size::new(width, 820.);
            let labels = screen.texts(&app);
            let mut levels = Vec::new();
            for name in ["YouTube", label, "Rutube", "Instagram", "TikTok", "X"] {
                let (_, bounds) = labels.iter().find(|(text, _)| text == name).expect(name);
                assert!(bounds.x >= 0. && bounds.x + bounds.width <= width);
                levels.push(bounds.y.round() as i32);
            }
            levels.sort_unstable();
            levels.dedup();
            assert_eq!(levels.len(), rows);
            assert!(!screen.shows(&app, "TMZ"));
        }
    }
    Language::Russian.activate();
}

#[test]
fn addresses_and_names_are_cleaned() {
    let site = |s: &str| event::site(&Link::parse(s).unwrap());
    assert_eq!(site("https://vm.tiktok.com/abc"), "TikTok");
    assert_eq!(site("https://x.com/a/status/1"), "X");
    assert_eq!(site("https://notx.com/a"), "Сайт");
    assert_eq!(safe_name("Как: снять/видео? "), "Как_ снять_видео_");
    assert_eq!(grouped(1234567).replace('\u{a0}', " "), "1 234 567");
    assert_eq!((clock(84), clock(3723)), ("01:24".into(), "1:02:03".into()));
    assert_eq!(percent(Some((1, 3))).round(), 33.);
}

#[test]
fn closing_a_dialog_a_menu_and_a_page_goes_one_step_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    link(&mut app);
    act(&mut app, E::Url("https://unfinished".into()));
    act(&mut app, E::Menu);
    assert!(app.work.menu);
    act(&mut app, E::Info);
    assert!(!app.work.menu && app.work.dialog.is_some());
    act(&mut app, E::Help);
    for open in [true, false] {
        run(&mut app, Message::Escape);
        assert!(!app.work.help);
        assert_eq!(app.work.dialog.is_some(), open);
    }
    run(&mut app, Message::Session(Action::Page(Page::Folders)));
    run(&mut app, Message::Escape);
    assert_eq!(app.session.page, Page::Task);
    assert_eq!(app.work.url, "https://unfinished");
    run(&mut app, Message::Escape);
    assert!(app.work.url.is_empty());
}
#[test]
fn download_labels_read_like_the_rest_of_the_window() {
    use crate::download::{caption_name, note};
    for (label, short) in [
        ("Обложка  ·  JPG", "JPG"),
        ("Только аудио  ·  MP3  ·  #140", "MP3"),
        (
            "Видео со звуком  ·  MP4  ·  1080p  ·  #137 + #140",
            "MP4, 1080p",
        ),
        (
            "Субтитры  ·  SRT  ·  ru  ·  Авторские",
            "SRT, ru, Авторские",
        ),
        ("", ""),
    ] {
        assert_eq!(note(label), short);
    }
    assert_eq!(caption_name("ru", false), "Русский, авторские");
    assert_eq!(
        caption_name("en-US", true),
        "Английский (США), автоматические"
    );
    assert_eq!(caption_name("sw", true), "sw, автоматические");
}
#[test]
fn history_of_an_earlier_build_becomes_a_list_without_dead_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let paths = ["done.mp4", "stopped.mp4", "failed.mp4"].map(|n| dir.path().join(n));
    let id = link(&mut app);
    let job = downloading(&mut app, id, &paths[0]);
    finished(&mut app, job, &paths[0]);
    for (path, status) in [(&paths[1], Status::Cancelled), (&paths[2], Status::Failed)] {
        let id = link(&mut app);
        let job = downloading(&mut app, id, path);
        let db = app.session.engine.profile.clone().unwrap();
        db.mark(job, status, None).unwrap();
        let _ = app.update(Message::Saved(job, Err("Остановлено".into())));
    }
    crate::profile::materials::forget_materials(app.session.engine.profile.as_ref().unwrap());
    drop(app);
    for _ in 0..2 {
        let app = open(dir.path());
        let mut list: Vec<_> = app.work.items.iter().map(|m| m.title.as_str()).collect();
        list.sort();
        assert_eq!(list, ["done", "failed"]);
        let of = |name| app.work.items.iter().find(|m| m.title == name).unwrap();
        assert_eq!(of("done").made[0].as_ref().unwrap().path, paths[0]);
        let fault = of("failed").faults[0].as_deref().unwrap();
        assert!(fault.contains("Вставьте ссылку"), "{fault}");
    }
}
#[test]
fn a_new_material_never_shows_the_result_of_a_removed_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    folders(&mut app, dir.path());
    let path = dir.path().join("first.mp4");
    let first = link(&mut app);
    let job = downloading(&mut app, first, &path);
    finished(&mut app, job, &path);
    let db = app.session.engine.profile.clone().unwrap();
    db.remove_material(first).unwrap();
    app.work.items.retain(|m| m.id != first);
    let second = link(&mut app);
    assert!(second > first);
    drop((app, db));
    let app = open(dir.path());
    assert_eq!(app.work.items.len(), 1);
    assert!(app.work.items[0].made[0].is_none());
}
