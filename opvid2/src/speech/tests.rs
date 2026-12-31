use super::*;
use opvid2::source::open;

#[cfg(feature = "desktop")]
#[test]
fn display_language_preserves_track_metadata_and_localizes_model_memory() {
    use crate::{i18n::Language, models::Id};
    let track = Track {
        index: 3,
        language: "rus".into(),
        codec: "aac".into(),
        channels: 2,
        title: "История".into(),
        default: true,
    };
    Language::English.activate();
    assert_eq!(track.to_string(), "Stream 3, Russian, aac, 2 ch., История");
    assert_eq!(track.spoken_language(), Some("Русский"));
    assert!(model_summary(Id::Small).unwrap().contains("1.5 GiB"));
    Language::Russian.activate();
    assert_eq!(track.to_string(), "Поток 3, Русский, aac, 2 кан., История");
    assert!(model_summary(Id::Small).unwrap().contains("1,5 ГиБ"));
}

#[test]
fn first_use_resolves_selected_model_then_only_missing_vad() {
    use crate::models::Id;
    let cfg = Settings {
        engine: "CUDA",
        model: "large-v3-turbo",
        ..Default::default()
    };
    let mut state = Installed {
        engines: vec!["CUDA"],
        models: vec!["small"],
        vad: false,
        ffmpeg: true,
    };
    assert_eq!(state.missing(cfg), Some(Id::LargeV3Turbo));
    assert!(state.problem(cfg).is_some());
    if std::env::var_os("OPVID2_SPEECH_DIR").is_none() {
        assert!(state.blocking_problem(cfg).is_none());
    }
    state.models.push(cfg.model);
    assert_eq!(state.missing(cfg), Some(Id::Silero));
    state.vad = true;
    assert_eq!(state.missing(cfg), None);
    assert_eq!(state.problem(cfg), None);
    assert!(
        state
            .blocking_problem(Settings {
                model: "unknown",
                ..cfg
            })
            .is_some()
    );
    state.engines.clear();
    assert!(state.blocking_problem(cfg).is_some());
}

#[test]
fn streams_select_audio_by_index_not_by_video_or_cover() {
    let (kind,tracks,duration)=streams(br#"{"streams":[{"index":0,"codec_type":"video","disposition":{"attached_pic":1}},{"index":1,"codec_type":"audio","tags":{"language":"eng"},"disposition":{"default":1}},{"index":4,"codec_type":"audio","tags":{"language":"rus"}}],"format":{"duration":"2.5"}}"#).unwrap();
    assert_eq!((kind, duration), (Kind::Audio, Some(2500)));
    let media = Media {
        kind,
        duration,
        tracks,
        fingerprint: [0; 32],
        installed: Installed::scan(),
    };
    assert_eq!(media.preferred("Русский").unwrap().index, 4);
    assert_eq!(media.preferred("Авто").unwrap().index, 1);
    assert!(streams(b"{}").is_err());
}
#[test]
fn rejects_invalid_offsets_and_absence_of_speech() {
    assert!(matches!(
        parse_result(br#"{"transcription":[]}"#, &[], 1000),
        Err(NO_SPEECH)
    ));
    assert!(
        parse_result(
            br#"{"transcription":[{"text":"a","offsets":{"from":500,"to":10}}]}"#,
            &[],
            1000
        )
        .is_err()
    );
}
#[test]
fn corrects_phrase_drift_across_a_pause() {
    let (doc,_)=parse_result(br#"{"transcription":[{"text":"one","offsets":{"from":750,"to":4750}},{"text":"two","offsets":{"from":4750,"to":9810}}]}"#,&[(0,850),(4694,5694),(9814,10514)],10514).unwrap();
    let (srt, _) = doc.preview(Format::Srt).unwrap();
    assert!(srt.contains("00:00:00,850 --> 00:00:04,694"));
    assert!(srt.contains("00:00:05,694 --> 00:00:09,810"));
}
#[test]
fn cancelled_before_start_never_spawns_a_child() {
    let t = Control::default();
    t.cancel();
    assert_eq!(
        run(
            command(Path::new("nonexistent.exe")),
            &t,
            1,
            INVALID,
            |_| {}
        )
        .unwrap_err(),
        CANCEL
    );
}

#[test]
fn a_word_mapped_into_a_pause_moves_to_the_next_speech_onset() {
    let (doc,_)=parse_result(br#"{"transcription":[{"text":"After","offsets":{"from":4750,"to":5650}},{"text":"breakfast","offsets":{"from":5650,"to":6340}}]}"#,&[(4694,5694)],10514).unwrap();
    assert!(
        doc.preview(Format::Srt)
            .unwrap()
            .0
            .contains("00:00:05,694 -->")
    );
    assert!(
        !doc.preview(Format::Srt)
            .unwrap()
            .0
            .contains("00:00:04,750 -->")
    );
}

fn fixture(name: &str) -> Source {
    open(std::path::absolute(Path::new("target/qa05").join(name)).unwrap()).unwrap()
}

#[test]
#[ignore = "Локальная Large-v3, FFmpeg, whisper.cpp и синтетические ru.wav, en.wav"]
fn real_large_v3() {
    let token = Control::default();
    let settings = recommended();
    assert!(
        matches!(settings.model, "large-v3" | "large-v3-q5_0"),
        "{settings:?}"
    );
    assert!(Installed::scan().problem(settings).is_none());
    for (file, language, word) in [
        ("ru.wav", "Русский", "птиц"),
        ("en.wav", "Английский", "birds"),
    ] {
        let source = fixture(file);
        let started = std::time::Instant::now();
        let (doc, _) = recognize(
            &source,
            Selection {
                settings,
                stream: 0,
            },
            language,
            &token,
            |_| {},
        )
        .unwrap();
        let (text, _) = doc.preview(Format::TimedText).unwrap();
        eprintln!(
            "{file} {} {} {:?}",
            settings.model,
            settings.engine,
            started.elapsed()
        );
        assert!(text.to_lowercase().contains(word) && text.contains("00:00:"));
    }
}

#[test]
#[ignore = "Локальные FFmpeg и whisper.cpp с моделью small и синтетическими медиа."]
fn real_media() {
    let token = Control::default();
    let info = inspect(&fixture("silent.mp4"), &token).unwrap();
    assert!(info.tracks.is_empty());
    assert_eq!(info.kind, Kind::Video);
    for (name, engine, lang, index, unit, expected) in [
        ("ru.wav", "CPU", "Русский", 0, "Фразы", "птиц"),
        ("en.wav", "CPU", "Английский", 0, "Фразы", "birds"),
        ("tracks.mkv", "CUDA", "Русский", 2, "Фразы", "птиц"),
        ("tracks.mkv", "CUDA", "Английский", 1, "Фразы", "birds"),
        ("audio.webm", "CUDA", "Авто", 0, "Фразы", "птиц"),
        ("ru.wav", "CUDA", "Русский", 0, "Слова", "птиц"),
        ("muted.wav", "CPU", "Авто", 0, "Фразы", ""),
        ("muted.mkv", "CPU", "Русский", 1, "Фразы", ""),
        ("long.wav", "CUDA", "Русский", 0, "Фразы", "птиц"),
        ("noise.wav", "CPU", "Авто", 0, "Фразы", ""),
        ("loud.wav", "CUDA", "Авто", 0, "Фразы", ""),
    ] {
        let file = fixture(name);
        let info = inspect(&file, &token).unwrap();
        if name == "audio.webm" {
            assert_eq!(info.kind, Kind::Audio);
        }
        let choice = Selection {
            stream: index,
            settings: Settings {
                engine,
                unit,
                ..Settings::default()
            },
        };
        let now = std::time::Instant::now();
        let doc = recognize(&file, choice, lang, &token, |_| {});
        eprintln!("{name} {engine} {lang} {unit} {:?}", now.elapsed());
        if expected.is_empty() {
            assert!(matches!(doc, Err(NO_SPEECH)), "{doc:?}");
            continue;
        }
        let (doc, detected) = doc.unwrap();
        if name == "audio.webm" {
            assert_eq!(detected, Some("Русский"));
        }
        let (text, _) = doc.preview(Format::TimedText).unwrap();
        eprintln!("{text}");
        assert!(text.to_lowercase().contains(expected));
        if name == "long.wav" {
            assert_eq!(doc.count(), 12);
            assert_eq!(text.matches("птиц").count(), 6);
            assert!(doc.duration_ms().abs_diff(info.duration.unwrap() - 700) < 250);
        }
        if unit == "Слова" {
            assert_eq!(doc.count(), 19);
            assert!(text.contains("00:00:05.694"));
        }
        for fmt in Format::ALL {
            let mut bytes = Vec::new();
            doc.write(fmt, &mut bytes).unwrap();
            assert!(!bytes.is_empty());
        }
    }
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = &token;
        scope.spawn(move || {
            rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(250));
            cancel.cancel();
        });
        let choice = Selection {
            stream: 0,
            settings: Settings::default(),
        };
        let result = recognize(
            &fixture("long.wav"),
            choice,
            "Русский",
            &token,
            |pct| {
                if pct == 5 {
                    let _ = tx.send(());
                }
            },
        );
        assert!(matches!(result, Err(CANCEL)));
    });
}
