//! Exercise the same native pipeline with no App, Iced, network service or account.
use super::{Link, OUTPUTS, Selection, server::Server};
use crate::{
    convert,
    document::Format,
    engine::Queue,
    export::Control,
    flow::Recipe,
    local::Local,
    profile::{Choice, Status},
};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

#[test]
#[ignore = "Локальный сервер, тестовый ролик, yt-dlp, FFmpeg, CUDA, Whisper small и Argos."]
fn native_headless_pipeline() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (mut q, mut prefs) = Queue::open(root).unwrap();
    prefs.selected = Choice::Local(Local::Argos);
    prefs.speech.engine = "CUDA";
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa07/media/compatible.mp4");
    let server = Server::compatible(fs::read(fixture).unwrap());
    let catalog = Link::parse(&server.url("compatible.mp4"))
        .unwrap()
        .inspect(Default::default(), &Control::default())
        .unwrap();
    let mut selection = Selection::new(catalog);
    selection.choose(OUTPUTS[0]).unwrap();
    let request = selection.request().unwrap();
    let recipe = Recipe {
        conversion: Some(convert::Settings {
            container: "MKV",
            mode: "Всегда",
            ..Default::default()
        }),
        speech: Some(prefs.speech),
        track: Some(0),
        translation: Some(prefs.translator().clone()),
        instruction_revision: None,
        language: "Английский",
        target: "Русский",
        format: Format::Srt,
        transcript: None,
        translated: None,
    }
    .remaining();
    let ticket = q
        .enqueue_download(request, root.join("clip.mp4"), recipe)
        .unwrap();
    let events = AtomicUsize::new(0);
    let progress = |_: i64, _: usize, _: usize| {
        events.fetch_add(1, Ordering::Relaxed);
    };
    let mut result = q.run_next(progress).unwrap();
    assert_eq!(ticket.id, result.id);
    drop(server);
    for ext in ["mp4", "mkv", "srt"] {
        assert_eq!(result.status, Status::Done, "{:?}", result.result);
        assert_eq!(result.result.as_ref().unwrap().extension().unwrap(), ext);
        assert!(result.has_next);
        if ext == "srt" {
            break;
        }
        let child = q
            .resume(result.id, |_| panic!("premature translation"))
            .unwrap()
            .unwrap();
        assert_eq!(q.job(child.id).unwrap().parent, Some(result.id));
        result = q.run_next(progress).unwrap();
    }
    let transcript = fs::read_to_string(result.result.unwrap()).unwrap();
    assert!(transcript.contains("opened the window"));
    assert!(events.load(Ordering::Relaxed) > 0);
    drop(q);
    let (mut q, _) = Queue::open(root).unwrap();
    assert!(q.resume(result.id, |_| false).is_err());
    assert_eq!(q.history().len(), 3);
    let translation = q
        .resume(result.id, |config| config.engine() == Some(Local::Argos))
        .unwrap()
        .unwrap();
    assert!(q.resume(result.id, |_| true).is_err());
    let done = q.run_next(progress).unwrap();
    assert_eq!(done.id, translation.id);
    assert_eq!(done.status, Status::Done, "{:?}", done.result);
    assert!(!done.has_next && q.result_hash(done.id).is_some());
    assert!(q.resume(result.id, |_| true).is_err());
    let text = fs::read_to_string(done.result.unwrap()).unwrap();
    assert!(text.to_lowercase().contains("окн") && text.to_lowercase().contains("парк"));
    let timestamps = |s: &str| {
        s.lines()
            .filter(|l| l.contains("-->"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(timestamps(&transcript), timestamps(&text));
    assert_eq!(q.history().len(), 4);
}

#[test]
#[ignore = "Тестовые видео и WAV, FFmpeg, Whisper CUDA, small и Silero."]
fn native_headless_inputs() {
    use crate::engine::FileJob;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (mut queue, mut prefs) = Queue::open(root).unwrap();
    prefs.speech.engine = "CUDA";
    prefs.audio = "Русский";
    prefs.format = Format::Srt;
    let token = Control::default();
    let invalid = FileJob::transcription(
        "target/qa05/tracks.mkv".into(),
        root.join("none.srt"),
        &prefs,
        Some(999),
        &token,
    );
    assert!(invalid.is_err());
    for (name, out) in [("tracks.mkv", "video.srt"), ("ru.wav", "audio.srt")] {
        let file = FileJob::transcription(
            Path::new("target/qa05").join(name),
            root.join(out),
            &prefs,
            None,
            &token,
        )
        .unwrap();
        let ticket = queue.enqueue_file(file, None, "", false).unwrap();
        let done = queue
            .run_next(|id, _, _| assert_eq!(id, ticket.id))
            .unwrap();
        assert_eq!(done.status, Status::Done, "{:?}", done.result);
        let text = fs::read_to_string(done.result.unwrap()).unwrap();
        assert!(text.contains("пение птиц") && text.contains("-->"));
    }
    let source = Path::new("target/qa07/media/compatible.mp4");
    let settings = convert::Settings {
        container: "MKV",
        mode: "Всегда",
        ..Default::default()
    };
    let ticket = queue
        .enqueue_conversion(source.into(), root.join("result.mkv"), settings, &token)
        .unwrap()
        .unwrap();
    let done = queue.run_next(|_, _, _| {}).unwrap();
    assert_eq!(done.id, ticket.id);
    assert_eq!(done.status, Status::Done, "{:?}", done.result);
    let cancelled = root.join("cancel.srt");
    let file = FileJob::transcription(
        "target/qa05/ru.wav".into(),
        cancelled.clone(),
        &prefs,
        None,
        &token,
    )
    .unwrap();
    let ticket = queue.enqueue_file(file, None, "", false).unwrap();
    let done = queue.run_next(|_, _, _| ticket.cancel()).unwrap();
    assert_eq!(done.status, Status::Cancelled);
    assert!(!cancelled.exists());
}
