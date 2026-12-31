use opvid2::{
    document::{Document, Format},
    source,
};
use std::fs;

fn rendered(doc: &Document, format: Format) -> String {
    let mut data = Vec::new();
    doc.write(format, &mut data).unwrap();
    String::from_utf8(data).unwrap()
}

#[test]
fn srt_arrow_remains_readable_in_webvtt() {
    let doc = Document::parse(
        "001\n00:00:01,000 --> 00:00:02,000\nНастройки --> Язык".into(),
        Format::Srt,
    )
    .unwrap();
    let converted = Document::parse(rendered(&doc, Format::Vtt), Format::Vtt).unwrap();
    assert_eq!(rendered(&converted, Format::Text), "Настройки --> Язык\n");
}

#[test]
fn lines_only_containing_styling_never_split_a_cue() {
    let doc = Document::parse(
        "WEBVTT\n\n00:01.000 --> 00:02.000\n<c.red>\nПривет\n</c>\nМир".into(),
        Format::Vtt,
    )
    .unwrap();
    let converted = Document::parse(rendered(&doc, Format::Srt), Format::Srt).unwrap();
    assert_eq!(rendered(&converted, Format::Text), "Привет\nМир\n");
}

#[test]
fn vtt_mixed_ids_are_renumbered_together() {
    let doc = Document::parse(
        "WEBVTT\n\n2\n00:01.000 --> 00:02.000\nОдин\n\n00:02.000 --> 00:03.000\nДва".into(),
        Format::Vtt,
    )
    .unwrap();
    let result = rendered(&doc, Format::Srt);
    assert!(result.starts_with("1\n"));
    assert!(result.contains("\n\n2\n"));
}

#[test]
fn thousand_cues_beyond_preview_keep_exact_ids_intervals_and_breaks() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Мой фильм.01.RU.SRT");
    let mut original = String::new();
    for i in 0..1000 {
        if i > 0 {
            original.push_str("\r\n\r\n");
        }
        let minute = i / 60;
        let sec = i % 60;
        original.push_str(&format!("{:04}\r\n00:{minute:02}:{sec:02},009 --> 00:{minute:02}:{sec:02},987\r\n<i>Реплика {i}</i>\r\nТекст второй строки.",i+1));
    }
    fs::write(&path, format!("\u{feff}{original}")).unwrap();
    let input = source::open(path).unwrap();
    assert!(input.preview.as_ref().unwrap().clipped);
    let doc = Document::read(&input, "Авто").unwrap();
    assert_eq!(doc.count(), 1000);
    assert_eq!(rendered(&doc, Format::Srt), original);
    let vtt = rendered(&doc, Format::Vtt);
    assert!(vtt.starts_with("WEBVTT\r\n\r\n0001\r\n"));
    let vtt_path = root.path().join("Мой фильм.01.RU.vtt");
    opvid2::export::save(&doc, Format::Vtt, &vtt_path, &Default::default()).unwrap();
    assert_eq!(fs::read_to_string(&vtt_path).unwrap(), vtt);
    let converted = Document::read(&source::open(vtt_path).unwrap(), "Авто").unwrap();
    assert_eq!(converted.count(), 1000);
    let srt_path = root.path().join("Итог.01.RU.srt");
    opvid2::export::save(&converted, Format::Srt, &srt_path, &Default::default()).unwrap();
    let back = fs::read_to_string(srt_path).unwrap();
    assert_eq!(back, original);
    let (snippet, clipped) = doc.preview(Format::TimedText).unwrap();
    let full = rendered(&doc, Format::TimedText);
    assert!(clipped && snippet.len() <= source::LIMIT && full.starts_with(&snippet));
    assert!(full.contains("Реплика 999"));
    assert_eq!(
        doc.preview(Format::Text).unwrap(),
        (rendered(&doc, Format::Text), false)
    );
    assert!(rendered(&doc, Format::Text).ends_with("Реплика 999\r\nТекст второй строки.\r\n"));
}

#[test]
fn vtt_roundtrip_and_lossy_formats_are_explicit() {
    let input = include_str!("../fixtures/Диалог.fr.vtt");
    let vtt = Document::parse(input.to_owned(), Format::Vtt).unwrap();
    assert_eq!(vtt.count(), 2);
    assert_eq!(vtt.duration_ms(), 6750);
    assert_eq!(rendered(&vtt, Format::Vtt), input);
    let srt = rendered(&vtt, Format::Srt);
    assert!(srt.contains("1\n00:00:01,250 --> 00:00:03,600\nLéa: Bonjour & bienvenue !"));
    assert!(srt.contains("<i>Tout le monde est là ?</i>"));
    assert!(!srt.contains("position:") && !srt.contains("NOTE"));
    let txt = rendered(&vtt, Format::Text);
    assert_eq!(
        txt,
        "Léa: Bonjour & bienvenue !\nTout le monde est là ?\nMarc: Oui, on peut commencer.\n"
    );
    assert!(rendered(&vtt, Format::TimedText).contains("[00:00:01.250 – 00:00:03.600] Léa:"));
}

#[test]
fn handles_missing_and_repeated_ids_and_preserves_numbers_and_literal_text() {
    let body = "WEBVTT\n\n00:00.000 --> 00:01.001\n2026\n\nfoo\n00:00.400 --> 00:02.000\n2 < 3 &amp;lt; &gt; <c.red>слово</c>\n\nfoo\n00:04.000 --> 00:05.000\n<00:04.270>Строка";
    let doc = Document::parse(body.into(), Format::Vtt).unwrap();
    assert_eq!(doc.count(), 3);
    assert_eq!(
        rendered(&doc, Format::Text),
        "2026\n2 < 3 &lt; > слово\nСтрока\n"
    );
    assert!(rendered(&doc, Format::Srt).contains("3\n00:00:04,000"));
    assert_eq!(rendered(&doc, Format::Vtt), body);
}

#[test]
fn rejects_bad_timestamps_and_missing_blank_separators() {
    for bad in [
        "00:00:01,0",
        "00:60:00,000",
        "00:00:60,000",
        "00:00:02,000",
        "00:00:04,000",
        "00:00:01,0010",
        "18446744073709551615:00:00,001",
    ] {
        let error =
            Document::parse(format!("1\n{bad} --> 00:00:02,000\nText"), Format::Srt).unwrap_err();
        assert!(error.contains("2"), "{error}");
    }
    for bad in [
        "1\n00:00:00,000 --> 00:00:01,000\nA\n2\n00:00:01,000 --> 00:00:02,000\nB",
        "1\n00:00:00,000 --> 00:00:01,000\n",
        "1\nnot a cue\nX",
    ] {
        assert!(Document::parse(bad.into(), Format::Srt).is_err());
    }
    for bad in [
        "Missing\n\n00:01.000 --> 00:02.000\nX",
        "WEBVTT\n00:01.000 --> 00:02.000\nX",
        "WEBVTT\n\nNOTE only",
    ] {
        assert!(Document::parse(bad.into(), Format::Vtt).is_err());
    }
}

#[test]
fn beyond_preview_invalid_encoding_or_cue_is_not_exported() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ошибка.srt");
    let mut valid = "1\n00:00:01,200 --> 00:00:01,900\n".to_owned();
    valid.push_str(&"x".repeat(source::LIMIT));
    for tail in [b"\xff".as_slice(), b"\n\n2\nnot a time\nline"] {
        fs::write(&path, [valid.as_bytes(), tail].concat()).unwrap();
        let src = source::open(path.clone()).unwrap();
        assert!(src.preview.as_ref().unwrap().decode("Авто").is_ok());
        assert!(Document::read(&src, "Авто").is_err());
    }
}

#[test]
fn structured_sources_remain_literal_plain_text() {
    let input = "{\r\n  \"title\": \"<i>2026</i>\", \"test\": \"-->\"\r\n}";
    let doc = Document::parse(input.to_owned(), Format::Text).unwrap();
    assert_eq!(rendered(&doc, Format::Text), input);
    assert!(doc.write(Format::Srt, Vec::new()).is_err());
}
