use super::*;
use crate::{
    App, Message,
    desktop::tests::{Desk, open, run, send},
    session::{Action as Set, Page},
    work::{Event as Work, Stage},
};
use std::fs;
mod pipeline;

#[test]
fn only_intended_youtube_hosts_can_use_a_session() {
    let expected = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
    for s in [
        "https://youtu.be/jNQXAC9IVRw?t=9",
        "https://www.youtube.com/watch?list=xyz&v=jNQXAC9IVRw#x",
    ] {
        assert_eq!(Link::parse(s).unwrap().url.as_str(), expected)
    }
    for s in [
        "javascript:alert(1)",
        "file:///x",
        "--config",
        "https://a:password@youtube.com/",
        "https://youtube.com/playlist?list=1",
    ] {
        assert!(Link::parse(s).is_err())
    }
    let link = Link::parse("https://youtube.com.example.org/clip").unwrap();
    assert!(!link.youtube);
    let access = Access {
        mode: MODES[2],
        ..Default::default()
    };
    if crate::speech::app_dir()
        .join("download/yt-dlp.exe")
        .exists()
    {
        let cmd = runner::command(&link, &access, Path::new(".")).unwrap();
        assert!(!cmd.get_args().any(|s| s == "--cookies-from-browser"));
    }
}
#[test]
fn cookies_expired_missing_invalid_or_filtered() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("test.txt");
    assert!(runner::validate_file(&p).is_err());
    fs::write(&p, ".youtube.com\tTRUE\t/\tTRUE\t1\tTEST\tfake\n").unwrap();
    assert!(runner::validate_file(&p).unwrap_err().contains("истёк"));
    let data = ".other.com\tTRUE\t/\tTRUE\t0\tNEVER\tother\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tTEST\tfake\n";
    fs::write(&p, data).unwrap();
    let filtered = String::from_utf8(runner::validate_file(&p).unwrap()).unwrap();
    assert!(filtered.contains("TEST") && !filtered.contains("NEVER"));
    assert_eq!(fs::read_to_string(p).unwrap(), data);
}
fn catalog() -> Arc<Catalog> {
    Arc::new(Catalog::parse(Link::parse("https://example.org/test").unwrap(),Access::default(),br#"{"title":"clip.part.01","id":"x","formats":[{"format_id":"a","language":"ru","format_note":"dub","vcodec":"none","ext":"m4a"},{"format_id":"b","language":"ru","format_note":"original","vcodec":"none","ext":"m4a"},{"format_id":"v","height":720,"acodec":"none","ext":"mp4"},{"format_id":"i/best","height":900}],"subtitles":{"live_chat":[{"ext":"vtt"}],"ru":[{"ext":"vtt"}]}}"#).unwrap())
}
/// A link whose formats have been read, without any network.
fn added(app: &mut App, url: &str, info: Arc<Catalog>) -> i64 {
    let _ = app.update(Message::Work(Work::Url(url.into())));
    let _checking = app.update(Message::Work(Work::Submit));
    let id = app.work.selected.unwrap();
    let token = app.work.get(id).unwrap().checking.clone().unwrap();
    let _ = app.update(Message::Work(Work::Checked(id, token, Ok(info))));
    id
}
#[test]
fn streams_are_exact_and_untrusted_ids_never_become_selectors() {
    let card = Selection::recommended(catalog());
    assert_eq!(card.choices().len(), 2);
    let req = card.request().unwrap();
    assert_eq!(req.name(), "clip.part.01.mp4");
    assert_eq!(req.catalog.subs.len(), 1);
    assert_eq!(req.catalog.video.len(), 1);
    let raw = "OPVID_ID {\"id\":\"x\",\"format_id\":\"v\",\"height\":720}\nOPVID_ID {\"id\":\"x\",\"format_id\":\"b\",\"language\":\"ru\",\"format_note\":\"original\"}\n";
    req.verify_ids(raw.as_bytes()).unwrap();
    for changed in [
        raw.replace("720", "480"),
        raw.replace("original", "dub"),
        raw.replace("\"b\"", "\"a\""),
        raw.replace("ru", "en"),
    ] {
        assert_eq!(req.verify_ids(changed.as_bytes()), Err(STALE));
    }
}
#[test]
fn access_choice_is_saved_at_once_and_can_be_undone() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    run(&mut app, Message::Session(Set::Page(Page::Youtube)));
    let _ = app.download_event(Event::Browser("Brave"));
    assert_eq!(app.session.prefs.access.mode, MODES[2]);
    let _ = app.download_event(Event::Mode(MODES[1]));
    let _ = app.download_event(Event::Browser("Edge"));
    drop(app);
    let mut app = open(dir.path());
    assert_eq!(app.session.prefs.access.browser, "Edge");
    assert_eq!(app.session.prefs.access.mode, MODES[1]);
    run(&mut app, Message::Session(Set::Page(Page::Youtube)));
    let _ = app.download_event(Event::Browser("Firefox"));
    let _ = app.download_event(Event::Mode(MODES[2]));
    let _ = send(&mut app, Message::Session(Set::Undo));
    assert_eq!(app.session.prefs.access.browser, "Edge");
    assert_eq!(app.session.prefs.access.mode, MODES[1]);
    assert!(app.session.before.is_none());
}
#[test]
#[ignore = "Локальный HTTP, тестовые медиа, FFmpeg и yt-dlp."]
fn one_click_thumbnail() {
    let server = server::Server::start();
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("Клипы");
    fs::create_dir(&folder).unwrap();
    let mut app = open(temp.path());
    app.session.prefs.folders[1] = Some(temp.path().to_owned());
    run(&mut app, Message::Work(Work::Url(server.url("page.html"))));
    run(&mut app, Message::Work(Work::Submit));
    let id = app.work.selected.unwrap();
    run(
        &mut app,
        Message::Work(Work::FolderPicked(id, Some(folder.clone()))),
    );
    run(&mut app, Message::Work(Work::Launch));
    let video = app.work.current().unwrap();
    let file = video.made[0]
        .as_ref()
        .unwrap_or_else(|| panic!("{:?}", video.faults))
        .path
        .clone();
    let original = fs::read(&file).unwrap();
    assert_eq!(file.parent(), Some(folder.as_path()));
    let mut screen = crate::desktop::tests::Screen::default();
    for stale in [false, true] {
        app.work.current_mut().unwrap().picks.stale = stale;
        let message = screen.press(&app, "Скачать обложку").pop().unwrap();
        run(&mut app, message);
        assert_eq!(app.work.selected, Some(id));
        let cover = &app.work.items[0];
        assert_ne!(cover.id, id);
        let result = cover.made[0]
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", cover.faults));
        assert_eq!(result.path.parent(), Some(folder.as_path()));
        assert_eq!(result.path.extension().unwrap(), "jpg");
        assert_eq!(image::image_dimensions(&result.path).unwrap(), (640, 360));
        assert_eq!(fs::read(&file).unwrap(), original);
    }
    assert_eq!(app.work.items.len(), 3);
}

#[test]
#[ignore = "Локальный HTTP, тестовые медиа, FFmpeg и автономный yt-dlp."]
fn local_download() {
    use crate::profile::Status;
    let server = server::Server::start();
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut app = open(dir);
    app.session.prefs.folders[1] = Some(dir.into());
    let special = dir.join("Отдельная папка");
    fs::create_dir(&special).unwrap();
    for (input, kind, name) in [
        ("manifest.mpd", 0, "Две.дорожки.01.mp4"),
        ("clip.part.01.mp4", 1, "clip.part.01.mp4"),
        ("clip.part.01.mp4", 2, "clip.part.01.mp3"),
        ("page.html", 3, "clip.srt"),
        ("page.html", 4, "clip.jpg"),
    ] {
        run(&mut app, Message::Work(Work::Url(server.url(input))));
        run(&mut app, Message::Work(Work::Submit));
        let m = app.work.current().unwrap();
        let info = m
            .picks
            .info
            .clone()
            .unwrap_or_else(|| panic!("{:?}", m.faults));
        assert!(info.outputs().contains(&OUTPUTS[kind]));
        let _ = send(&mut app, Message::Work(Work::What(kind)));
        if kind == 0 {
            assert_eq!(app.work.current().unwrap().picks.audio[0].id, "2");
            let english = info.audio.iter().find(|a| a.id == "3").unwrap().clone();
            let _ = send(&mut app, Message::Work(Work::Multi(true)));
            let _ = send(&mut app, Message::Work(Work::Track(english)));
        }
        let mut folder = dir.to_owned();
        if kind == 2 {
            let id = app.work.selected.unwrap();
            folder = special.clone();
            let picked = Work::FolderPicked(id, Some(special.clone()));
            let _ = send(&mut app, Message::Work(picked));
        }
        run(&mut app, Message::Work(Work::Launch));
        let m = app.work.current().unwrap();
        let made = m.made[0]
            .as_ref()
            .unwrap_or_else(|| panic!("{input}: {:?}", m.faults));
        assert_eq!(made.path.parent(), Some(folder.as_path()));
        let ext = Path::new(name).extension();
        assert_eq!(made.path.extension(), ext, "{name}");
        assert!(made.path.metadata().unwrap().len() > 0);
        assert_eq!(app.session.engine.jobs[0].status, Status::Done);
        if kind == 0 {
            let file = crate::source::open(made.path.clone()).unwrap();
            let media = crate::speech::inspect(&file, &Control::default()).unwrap();
            let languages: Vec<_> = media.tracks.iter().map(|a| a.language.as_str()).collect();
            assert_eq!(languages, ["rus", "eng"]);
            for (index, hz) in [(0, 440), (1, 880)] {
                let out = std::process::Command::new(crate::speech::utility("ffmpeg.exe").unwrap())
                    .args(["-v", "error", "-i"])
                    .arg(&made.path)
                    .args(["-map", &format!("0:a:{index}"), "-t", "4", "-ac", "1"])
                    .args(["-ar", "16000", "-f", "s16le", "-"])
                    .output()
                    .unwrap();
                let samples: Vec<_> = out
                    .stdout
                    .chunks_exact(2)
                    .map(|v| i16::from_le_bytes([v[0], v[1]]))
                    .collect();
                let measured =
                    (samples.windows(2).filter(|x| x[0] < 0 && x[1] >= 0).count() / 4) as i32;
                assert!((measured - hz).abs() <= 2);
            }
        }
        if kind == 3 {
            assert!(fs::read_to_string(&made.path).unwrap().contains("-->"));
        }
    }
    drop(app);
    let app = open(dir);
    assert_eq!(app.work.items.len(), 5);
    assert!(app.work.items.iter().all(|m| m.made[0].is_some()));
    let database = fs::read(dir.join("profile.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&database).contains("127.0.0.1"));
}

#[test]
#[ignore = "Публичный тест MDN, без cookies."]
fn public_download() {
    let token = Control::default();
    let folder = tempfile::tempdir().unwrap();
    let link =
        Link::parse("https://developer.mozilla.org/shared-assets/videos/flower.mp4").unwrap();
    let catalog = runner::inspect(link, Access::default(), &token).unwrap();
    let mut card = Selection::recommended(Arc::new(catalog));
    card.choose(OUTPUTS[1]).unwrap();
    let req = card.request().unwrap();
    let path = folder.path().join(req.name());
    req.execute(&path, &token, |n| eprintln!("{n}"), |_| Ok(()))
        .unwrap();
    eprintln!("MDN downloaded {} bytes", path.metadata().unwrap().len());
}

#[test]
#[ignore = "Отмена реального процесса загрузки на локальном сервере."]
fn local_cancel() {
    let server = server::Server::start();
    let dir = tempfile::tempdir().unwrap();
    let catalog = runner::inspect(
        Link::parse(&server.url("manifest.mpd")).unwrap(),
        Access::default(),
        &Control::default(),
    )
    .unwrap();
    let card = Selection::recommended(Arc::new(catalog));
    let req = card.request().unwrap();
    let path = dir.path().join(req.name());
    let token = Control::default();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(600));
            token.cancel();
        });
        assert_eq!(
            req.execute(&path, &token, |_| {}, |_| panic!()),
            Err(CANCEL)
        );
    });
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    fs::write(&path, b"old").unwrap();
    assert!(
        req.execute(&path, &Control::default(), |_| {}, |_| panic!())
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"old");
}
#[test]
#[ignore = "Проверяет список форматов общедоступного тестового ролика без скачивания и cookies"]
fn public_youtube_recommendations() {
    let link = Link::parse("https://www.youtube.com/watch?v=aqz-KE-bpKQ").unwrap();
    let catalog = runner::inspect(link, Access::default(), &Control::default()).unwrap();
    eprintln!(
        "Source: {} video, {} audio",
        catalog.video.len(),
        catalog.audio.len()
    );
    let mut card = Selection::recommended(Arc::new(catalog));
    let mut seen = std::collections::HashSet::new();
    for v in card.videos().to_vec() {
        assert!(seen.insert(v.to_string()));
        card.select_video(v.clone()).unwrap();
        let request = card.request().unwrap();
        assert_eq!(request.video(), Some(&v));
        eprintln!("{} -> {} + {}", v, v.id(), request.audio()[0].id());
    }
    eprintln!(
        "Audio choices: {:?}",
        card.choices()
            .iter()
            .map(Stream::audio_label)
            .collect::<Vec<_>>()
    );
    assert!(seen.contains("1080p · Full HD"));
}

#[test]
#[ignore = "Открытая короткая речь YouTube. Только без cookies, временная папка."]
fn public_youtube() {
    let token = Control::default();
    let temp = tempfile::tempdir().unwrap();
    let link = Link::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").unwrap();
    let catalog = runner::inspect(link, Access::default(), &token).unwrap();
    assert_eq!(catalog.id, "jNQXAC9IVRw");
    assert!((17..=21).contains(&catalog.duration));
    let card = Selection::recommended(Arc::new(catalog));
    let req = card.request().unwrap();
    eprintln!("{} {}", req.label(), req.name());
    let path = temp.path().join(req.name());
    req.execute(&path, &token, |n| eprintln!("{n}"), |_| Ok(()))
        .unwrap();
    let file = opvid2::source::open(path).unwrap();
    let info = crate::speech::inspect(&file, &token).unwrap();
    assert_eq!(info.tracks.len(), 1);
    assert_eq!(info.kind, opvid2::source::Kind::Video);
    eprintln!("{:?} {} bytes", info.duration, file.bytes);
}

#[test]
#[ignore = "Искусственный пустой профиль и локальная ссылка без обращения к личному браузеру."]
fn local_empty_profile() {
    let server = server::Server::start();
    let temp = tempfile::tempdir().unwrap();
    let link = Link::parse(&server.url("clip.part.01.mp4")).unwrap();
    let mut cmd = runner::command(&link, &Access::default(), temp.path()).unwrap();
    cmd.args([
        "--simulate",
        "--cookies-from-browser",
        &format!("firefox:{}", temp.path().display()),
        "--",
        link.url.as_str(),
    ]);
    let e = runner::run(
        cmd,
        &Control::default(),
        30,
        "Не распознана причина",
        &|_| {},
    )
    .unwrap_err();
    assert!(e.contains("профиль"), "{e}");
}
#[test]
fn access_changes_revoke_previous_catalog_for_subsequent_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let _ = app.download_event(Event::Browser("Brave"));
    let id = added(&mut app, "https://youtu.be/jNQXAC9IVRw", catalog());
    let mut info = catalog();
    let c = Arc::get_mut(&mut info).unwrap();
    c.link = Link::parse("https://youtu.be/jNQXAC9IVRw").unwrap();
    c.access = app.session.prefs.access.clone();
    app.work.get_mut(id).unwrap().picks = Selection::recommended(info);
    let first = crate::work::run::request(app.work.get(id).unwrap()).unwrap();
    let _ = app.download_event(Event::Mode(MODES[0]));
    assert_eq!(first.catalog.access.browser, "Brave");
    // The old list cannot start a download, it is read again first.
    assert!(crate::work::run::request(app.work.get(id).unwrap()).is_none());
    let _checking = app.update(Message::Work(Work::Launch));
    let m = app.work.get(id).unwrap();
    assert!(m.checking.is_some() && app.work.queue.contains(&id));
    assert_eq!(app.session.engine.pending(), 0);
}
#[test]
fn changing_output_retains_tracks_and_audio_format() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = added(&mut app, "https://example.org/test", catalog());
    let track = app.work.get(id).unwrap().picks.choices()[1].clone();
    for event in [
        Work::Multi(true),
        Work::Track(track),
        Work::What(2),
        Work::Ext("wav"),
        Work::What(3),
        Work::What(0),
    ] {
        let _ = send(&mut app, Message::Work(event));
    }
    assert_eq!(app.work.get(id).unwrap().picks.audio.len(), 2);
    let _ = send(&mut app, Message::Work(Work::What(2)));
    assert_eq!(app.work.get(id).unwrap().picks.ext, "wav");
    // The choices come back together with the formats after a restart.
    drop(app);
    let mut app = open(dir.path());
    let _ = app.use_catalog(id, catalog());
    let m = app.work.get(id).unwrap();
    assert_eq!((m.output(), m.picks.ext), (2, "wav"));
}
#[test]
fn late_file_dialog_does_not_change_access_from_another_page() {
    let mut app = App::default();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("demo.txt");
    fs::write(&p, ".youtube.com\tTRUE\t/\tTRUE\t0\tTEST\tfake\n").unwrap();
    app.session.page = Page::Youtube;
    let _ = app.download_event(Event::Browser("Firefox"));
    let _pending = app.download_event(Event::File);
    app.session.page = Page::Task;
    let _ = app.download_event(Event::Chosen(Some(p)));
    assert!(!app.choosing);
    assert_eq!(app.session.prefs.access.mode, MODES[2]);
    assert!(app.session.prefs.access.file.is_none());
}
#[test]
fn access_check_tracks_actual_mode_and_discards_stale_completion() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    app.session.page = Page::Youtube;
    let _ = app.download_event(Event::Browser("Firefox"));
    let old = Arc::new(Control::default());
    app.youtube.checking = Some(old.clone());
    app.session.inspections = 1;
    let _ = app.download_event(Event::Mode(MODES[1]));
    assert!(old.cancelled());
    let current = Arc::new(Control::default());
    app.youtube.checking = Some(current.clone());
    app.session.inspections += 1;
    let _ = app.download_event(Event::Checked(old, Err(LOGIN)));
    assert!(app.youtube.checked.is_none());
    let _ = app.download_event(Event::Checked(current, Ok(catalog())));
    assert!(app.youtube.checked.as_ref().unwrap().is_ok());
    // Without a link of the user only the connection was tested.
    assert!(!app.youtube.verified());
    assert_eq!(app.session.prefs.access.mode, MODES[1]);
    assert_eq!(app.session.inspections, 0);
    assert!(app.youtube.checking.is_none());
}
#[test]
fn file_mode_requires_a_selection_and_reports_modification_time() {
    let mut app = App::default();
    app.session.page = Page::Youtube;
    let _ = app.download_event(Event::Browser("Edge"));
    let _dialog = app.download_event(Event::Mode(MODES[3]));
    assert!(app.choosing);
    let _ = app.download_event(Event::Chosen(None));
    assert_eq!(app.session.prefs.access.mode, MODES[2]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.cookies");
    fs::write(&path, ".youtube.com\tTRUE\t/\tTRUE\t0\tTEST\tfake\n").unwrap();
    let _dialog = app.download_event(Event::Mode(MODES[3]));
    let _ = app.download_event(Event::Chosen(Some(path)));
    assert_eq!(app.session.prefs.access.mode, MODES[3]);
    assert!(app.youtube.file_modified.is_some());
    let _ = app.download_event(Event::Forget);
    assert!(app.session.prefs.access.file.is_none());
    assert!(app.youtube.file_modified.is_none());
    assert_eq!(app.session.prefs.access.mode, MODES[0]);
}
#[test]
fn steps_keep_other_tracks_and_follow_the_kind_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let id = added(&mut app, "https://example.org/test", catalog());
    let choices = app.work.get(id).unwrap().picks.choices();
    let mut act = |event| {
        let _ = send(&mut app, Message::Work(event));
        let m = app.work.get(id).unwrap();
        (m.picks.audio.clone(), m.want, m.next_stage())
    };
    act(Work::Multi(true));
    act(Work::Track(choices[1].clone()));
    let both = act(Work::MainAudio(choices[1].clone())).0;
    assert_eq!(both, [choices[1].clone(), choices[0].clone()]);
    // A translation needs a text, turning the text off turns both off.
    assert_eq!(act(Work::Want(Stage::Translation, true)).1, [true; 3]);
    assert_eq!(act(Work::Want(Stage::Text, false)).1, [true, false, false]);
    // Subtitles are a text already.
    act(Work::What(3));
    assert_eq!(
        act(Work::Want(Stage::Translation, true)).1,
        [true, false, true]
    );
    // Only one track stays when several are switched off.
    act(Work::What(0));
    assert_eq!(act(Work::Multi(false)).0, [choices[1].clone()]);
}
#[test]
fn a_cancelled_check_cannot_bring_the_link_back_and_closing_waits_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let _ = app.update(Message::Work(Work::Url("https://example.org/test".into())));
    let _checking = app.update(Message::Work(Work::Submit));
    let id = app.work.selected.unwrap();
    let token = app.work.get(id).unwrap().checking.clone().unwrap();
    assert_eq!(app.session.inspections, 1);
    let _ = app.update(Message::Work(Work::Forget));
    assert!(token.cancelled() && app.work.items.is_empty());
    let mut desk = Desk::default();
    let _ = app.update(Message::Close(iced::window::Id::unique()));
    assert!(app.close_after_write.is_some());
    desk.run(
        &mut app,
        Message::Work(Work::Checked(id, token, Ok(catalog()))),
    );
    assert_eq!(app.session.inspections, 0);
    assert!(desk.exited && app.work.items.is_empty());
    drop(app);
    assert!(open(dir.path()).work.items.is_empty());
}

#[test]
#[ignore = "Локальные конвертации всех вариантов аудио и WebVTT."]
fn local_formats() {
    let server = server::Server::start();
    let token = Control::default();
    let temp = tempfile::tempdir().unwrap();
    let catalog = runner::inspect(
        Link::parse(&server.url("page.html")).unwrap(),
        Access::default(),
        &token,
    )
    .unwrap();
    let mut card = Selection::recommended(Arc::new(catalog));
    for ext in AUDIO.into_iter().chain(["vtt"]) {
        card.choose(OUTPUTS[if ext == "vtt" { 3 } else { 2 }])
            .unwrap();
        card.set_extension(ext).unwrap();
        let request = card.request().unwrap();
        let path = temp.path().join(request.name());
        let result = request.execute(&path, &Control::default(), |_| {}, |_| Ok(()));
        eprintln!("{ext} {:?}", result.as_ref().map(|_| ()));
        assert_eq!(result.unwrap(), path);
        if ext == "vtt" {
            assert!(
                fs::read_to_string(&path)
                    .unwrap()
                    .contains("второй реплики")
            );
        }
    }
}

#[test]
fn access_page_opens_the_checked_link_and_never_the_sample() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let url = "https://youtu.be/jNQXAC9IVRw";
    let id = added(&mut app, url, catalog());
    app.session.page = Page::Youtube;
    let mut info = catalog();
    Arc::get_mut(&mut info).unwrap().link = Link::parse(url).unwrap();
    let _check = app.download_event(Event::Check);
    let token = app.youtube.checking.clone().unwrap();
    let _ = app.download_event(Event::Checked(token, Ok(info.clone())));
    assert!(app.youtube.verified());
    let _ = send(&mut app, Message::Download(Event::Formats));
    assert_eq!(
        (app.session.page, app.work.selected),
        (Page::Task, Some(id))
    );
    let m = app.work.get(id).unwrap();
    assert!(Arc::ptr_eq(m.picks.info.as_ref().unwrap(), &info));
    assert!(crate::work::run::request(m).is_some());
    assert_eq!(app.session.inspections, 0);
    // Without a YouTube material the check never becomes one.
    let mut app = App::default();
    app.session.page = Page::Youtube;
    let _check = app.download_event(Event::Check);
    let token = app.youtube.checking.clone().unwrap();
    let _ = app.download_event(Event::Checked(token, Ok(info)));
    assert!(!app.youtube.verified());
    let _ = app.download_event(Event::Formats);
    assert!(app.work.items.is_empty() && app.session.page == Page::Youtube);
}

#[test]
fn audio_labels_preserve_named_voices_and_remove_redundant_language() {
    let mut a = catalog().audio[0].clone();
    a.lang = "en-US".into();
    a.note = "English (US) original, medium".into();
    assert_eq!(a.audio_label(), "Английский (США), оригинал");
    a.note = "Alex original, medium".into();
    assert_eq!(a.audio_label(), "Английский (США), Alex original");
    // Two spellings of YouTube for the same kind of track.
    for (lang, note, label) in [
        (
            "en-US",
            "American English - original (original), medium",
            "Английский (США), оригинал",
        ),
        ("ru", "Русский - dubbed, medium", "Русский, дубляж"),
        ("ru", "Russian, low", "Русский"),
        (
            "zh-Hans",
            "Chinese (Simplified), low",
            "Китайский (упрощённый)",
        ),
        (
            "id",
            "Indonesia - dubbed-auto",
            "Индонезийский, автоматический дубляж",
        ),
        ("ru", "Descriptive", "Русский, аудиоописание"),
        ("sw", "Swahili", "sw, Swahili"),
    ] {
        a.lang = lang.into();
        a.note = note.into();
        assert_eq!(a.audio_label(), label);
    }
}
