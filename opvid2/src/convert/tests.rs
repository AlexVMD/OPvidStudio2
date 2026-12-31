use super::*;
use std::{cell::RefCell, time::UNIX_EPOCH};

fn sample(video: &str, audio: &str) -> Media {
    parse(serde_json::json!({
        "format":{"format_name":"mp4","duration":"12.1"},
        "streams":[
            {"codec_type":"video","codec_name":video,"width":320,"height":180,"pix_fmt":"yuv420p"},
            {"codec_type":"audio","codec_name":"aac","channels":2,"tags":{"language":"eng"}},
            {"codec_type":"audio","codec_name":audio,"channels":1,"tags":{"language":"rus"}}
        ]
    }).to_string().as_bytes()).unwrap()
}

fn choose(media: Media, settings: Settings) -> Result<Option<Plan>> {
    decide(media, settings, Path::new("video.mp4"), (1, UNIX_EPOCH))
}

#[test]
fn reject_conflicting_or_unknown_options() {
    let defaults = Settings::lossless();
    for invalid in [
        Settings {
            container: "MOV",
            ..defaults
        },
        Settings {
            mode: "?",
            ..defaults
        },
        Settings {
            fallback: "?",
            ..defaults
        },
        Settings {
            audio: "?",
            ..defaults
        },
        Settings {
            audio: AUDIO[2],
            ..defaults
        },
        Settings {
            fallback: FALLBACKS[1],
            ..defaults
        },
    ] {
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn same_extension_is_not_enough() {
    let defaults = Settings::lossless();
    assert!(choose(sample("h264", "aac"), defaults).unwrap().is_none());
    let forced = choose(
        sample("h264", "aac"),
        Settings {
            mode: MODES[2],
            ..defaults
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(forced.ext, "mp4");
    assert_eq!(forced.actions, [Action::H264, Action::Aac, Action::Aac]);
    let mkv = choose(sample("mpeg4", "aac"), defaults).unwrap().unwrap();
    assert_eq!(mkv.ext, "mkv");
    assert_eq!(mkv.actions, [Action::Copy; 3]);
    let mut high_depth = sample("h264", "aac");
    let Stream::Video { pixels, .. } = &mut high_depth.tracks[0].stream else {
        unreachable!()
    };
    *pixels = "yuv420p10le".to_owned();
    assert_eq!(choose(high_depth, defaults).unwrap().unwrap().ext, "mkv");
    assert!(
        choose(
            sample("mpeg4", "aac"),
            Settings {
                fallback: FALLBACKS[2],
                ..defaults
            }
        )
        .is_err()
    );
    assert!(
        choose(
            sample("mpeg4", "aac"),
            Settings {
                container: CONTAINERS[0],
                ..defaults
            }
        )
        .unwrap()
        .is_none()
    );
    let mut disguised = sample("h264", "aac");
    disguised.ext = "mkv";
    assert_eq!(choose(disguised, defaults).unwrap().unwrap().ext, "mp4");
}

#[test]
fn conditional_mode_only_changes_incompatible_tracks() {
    let settings = Settings {
        mode: MODES[1],
        fallback: FALLBACKS[1],
        ..Settings::default()
    };
    for codec in ["av1", "hevc", "vp9"] {
        let compatible = choose(sample(codec, "opus"), Settings::default())
            .unwrap()
            .unwrap();
        assert_eq!(
            compatible.actions,
            [Action::Copy, Action::Copy, Action::Aac]
        );
        assert_eq!(compatible.ext, "mp4");
    }
    let video = choose(sample("vp8", "aac"), settings).unwrap().unwrap();
    assert_eq!(video.actions, [Action::H264, Action::Copy, Action::Copy]);
    let audio = choose(sample("h264", "opus"), settings).unwrap().unwrap();
    assert_eq!(audio.actions, [Action::Copy, Action::Copy, Action::Aac]);
    let quality = Settings {
        audio: AUDIO[1],
        ..settings
    };
    assert!(choose(sample("h264", "opus"), quality).unwrap().is_none());
    let pcm = choose(sample("h264", "pcm_s16le"), quality)
        .unwrap()
        .unwrap();
    assert_eq!(pcm.actions, [Action::Copy, Action::Copy, Action::Aac]);
    let mkv = Settings {
        container: CONTAINERS[2],
        audio: AUDIO[2],
        ..settings
    };
    let forced = choose(sample("vp9", "opus"), mkv).unwrap().unwrap();
    assert_eq!(forced.actions, [Action::Copy, Action::Copy, Action::Aac]);
}

#[test]
fn preserve_streams_and_labels_or_fail() {
    let settings = Settings {
        mode: MODES[1],
        fallback: FALLBACKS[1],
        ..Settings::default()
    };
    let mut media = sample("vp9", "opus");
    media.tracks[2].language = "ru".into();
    let converted = choose(media.clone(), settings).unwrap().unwrap();
    assert_eq!(converted.expected.tracks[2].language, "rus");
    media.tracks[2].language = "en-GB".into();
    assert!(choose(media, settings).is_err());
    let expected = converted.expected;
    let mut damaged = expected.clone();
    damaged.tracks.swap(1, 2);
    assert_eq!(verify(&expected, &damaged), Err(VERIFY));
    damaged.tracks.pop();
    assert_eq!(verify(&expected, &damaged), Err(VERIFY));
    let mut shortened = expected.clone();
    shortened.duration_ms -= 2000;
    assert_eq!(verify(&expected, &shortened), Err(VERIFY));
    assert!(parse(br#"{"format":{"format_name":"mp4","duration":"1"},"streams":[{"codec_type":"audio","codec_name":"aac","channels":1}]}"#).is_err());
    assert!(parse(br#"{"format":{"format_name":"mp4","duration":"1"},"streams":[{"codec_type":"video","disposition":{"attached_pic":1}}]}"#).is_err());
}

#[test]
fn progress_ignores_partial_lines_and_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("progress.log");
    fs::write(
        &path,
        "out_time_us=5000000\r\nprogress=continue\r\nout_time_us=1",
    )
    .unwrap();
    assert_eq!(percent(&path, 10000), Some(47));
    fs::write(&path, "out_time_us=11500000\nprogress=end\n").unwrap();
    assert_eq!(percent(&path, 10000), Some(90));
}

#[test]
fn abort_before_running_external_tools() {
    let token = Control::default();
    assert!(token.cancel());
    assert_eq!(
        plan(Path::new("missing"), Settings::default(), &token).unwrap_err(),
        CANCEL
    );
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("video.mp4");
    let dest = dir.path().join("output.mkv");
    fs::write(&input, b"video").unwrap();
    let (_, stamp) = open_input(&input).unwrap();
    let recipe = decide(sample("mpeg4", "aac"), Settings::lossless(), &input, stamp)
        .unwrap()
        .unwrap();
    fs::write(&input, b"changed").unwrap();
    let attempt = || {
        execute(
            &input,
            &recipe,
            &dest,
            &Control::default(),
            |_| panic!(),
            |_| panic!(),
        )
    };
    assert_eq!(attempt(), Err(CHANGED));
    fs::write(&dest, b"other file").unwrap();
    assert_eq!(attempt(), Err(EXISTS));
    assert_eq!(fs::read(&dest).unwrap(), b"other file");
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa07/media")
}

fn check_file(name: &str, settings: Settings, ext: &str, codecs: &[&str], languages: &[&str]) {
    let dir = tempfile::tempdir().unwrap();
    let input = fixtures().join(name);
    let original = fs::read(&input).unwrap();
    let token = Control::default();
    let recipe = plan(&input, settings, &token).unwrap().unwrap();
    assert_eq!(recipe.ext, ext);
    let output = dir.path().join(format!("файл с точками.01.{ext}"));
    let events = RefCell::new(Vec::new());
    let mut hash = None;
    let published = execute(
        &input,
        &recipe,
        &output,
        &token,
        |n| events.borrow_mut().push(n),
        |h| {
            assert!(!output.exists());
            hash = Some(h);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(published, output);
    let events = events.into_inner();
    assert!(events.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(events.last(), Some(&100));
    let actual: [u8; 32] = Sha256::digest(fs::read(&output).unwrap()).into();
    assert_eq!(hash, Some(actual));
    let media = probe(&output, &Control::default()).unwrap();
    assert_eq!(media.ext, ext);
    assert_eq!(
        media
            .tracks
            .iter()
            .map(|t| t.codec.as_str())
            .collect::<Vec<_>>(),
        codecs
    );
    assert_eq!(
        media
            .tracks
            .iter()
            .map(|t| t.language.as_str())
            .collect::<Vec<_>>(),
        languages
    );
    assert_eq!(fs::read(&input).unwrap(), original);
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[test]
#[ignore = "Requires local qa07 fixtures and FFmpeg with libx264"]
fn real_conversion() {
    let defaults = Settings::lossless();
    let forced = Settings {
        mode: MODES[2],
        ..defaults
    };
    let conditional = Settings {
        mode: MODES[1],
        fallback: FALLBACKS[1],
        ..defaults
    };
    let keep = Settings {
        audio: AUDIO[1],
        ..defaults
    };
    for (name, settings) in [
        ("compatible.mp4", defaults),
        ("muted.mp4", defaults),
        ("opus.mkv", defaults),
        ("pcm.mkv", keep),
    ] {
        assert!(
            plan(&fixtures().join(name), settings, &Control::default())
                .unwrap()
                .is_none()
        );
    }
    let tracks = ["und", "eng", "rus"];
    let rus = ["und", "rus"];
    check_file(
        "compatible.mp4",
        forced,
        "mp4",
        &["h264", "aac", "aac"],
        &tracks,
    );
    check_file(
        "compatible.mp4",
        Settings {
            container: CONTAINERS[2],
            ..defaults
        },
        "mkv",
        &["h264", "aac", "aac"],
        &tracks,
    );
    check_file("incompatible.mp4", defaults, "mkv", &["mpeg4", "aac"], &rus);
    check_file(
        "incompatible.mp4",
        conditional,
        "mp4",
        &["h264", "aac"],
        &rus,
    );
    check_file("opus.mkv", keep, "mp4", &["h264", "opus"], &rus);
    check_file("pcm.mkv", conditional, "mp4", &["h264", "aac"], &rus);
    check_file("muted.mp4", forced, "mp4", &["h264"], &["und"]);

    let input = fixtures().join("incompatible.mp4");
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("new.mkv");
    let token = Control::default();
    let recipe = plan(&input, defaults, &token).unwrap().unwrap();
    assert_eq!(
        execute(
            &input,
            &recipe,
            &output,
            &token,
            |n| {
                if n >= 91 {
                    token.cancel();
                }
            },
            |_| panic!()
        ),
        Err(CANCEL)
    );
    assert_eq!(
        execute(
            &input,
            &recipe,
            &output,
            &Control::default(),
            |_| {},
            |_| Err("checkpoint")
        ),
        Err("checkpoint")
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    assert_eq!(
        execute(
            &input,
            &recipe,
            &output,
            &Control::default(),
            |_| {},
            |_| {
                fs::write(&output, b"other").unwrap();
                Ok(())
            }
        ),
        Err(EXISTS)
    );
    assert_eq!(fs::read(&output).unwrap(), b"other");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}
