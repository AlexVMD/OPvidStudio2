use super::*;
use crate::download::{Catalog, Link, Selection, server::Server};
use serde_json::json;
use std::fs;
#[test]
fn stream_language_must_not_be_relabelled_as_a_different_dub() {
    let english = json!({"tags":{"language":"eng"}});
    assert!(lang(&english, "ru").is_err());
    assert_eq!(lang(&english, "en-US"), Ok("eng"));
    assert_eq!(lang(&Value::Null, "ru"), Ok("rus"));
}

#[test]
fn rejects_bad_codec_lost_or_truncated_track_and_late_start() {
    let expected = Expected {
        video: "av1".into(),
        width: 1920,
        height: 1080,
        duration: Some(60.),
        audio: vec![(2, "eng".into())],
    };
    let data = json!({"format":{"format_name":"mov,mp4,m4a"},"streams":[
        {"codec_type":"video","codec_name":"av1","width":1920,"height":1080,"duration":"60"},
        {"codec_type":"audio","codec_name":"aac","duration":"60.01","channels":2,"tags":{"language":"eng"}}
    ]});
    expected.verify(&data).unwrap();
    for (path, bad) in [
        ("/streams/1/codec_name", json!("opus")),
        ("/streams/1/duration", json!("39")),
        ("/streams/1/channels", json!(1)),
        ("/streams/1/tags/language", json!("rus")),
        ("/streams/0/width", json!(1280)),
    ] {
        let mut altered = data.clone();
        *altered.pointer_mut(path).unwrap() = bad;
        assert_eq!(expected.verify(&altered), Err(OUTPUT));
    }
    let mut late = data;
    late["streams"][1]["start_time"] = json!("10");
    assert_eq!(expected.verify(&late), Err(OUTPUT));
    late["streams"].as_array_mut().unwrap().pop();
    assert_eq!(expected.verify(&late), Err(OUTPUT));
}

#[test]
#[ignore = "OPVID_QA_VIDEO points to a local AV1+Opus MKV, requires FFmpeg"]
fn real_av1_opus_to_mp4() {
    let input = PathBuf::from(std::env::var_os("OPVID_QA_VIDEO").unwrap());
    let info=Catalog::fixture(br#"{"id":"case","formats":[{"format_id":"one","language":"en","height":1080,"vcodec":"av01","acodec":"opus","ext":"mkv"}]}"#);
    let req = Selection::recommended(info).request().unwrap();
    assert!(req.editing_mp4);
    let dir = tempfile::Builder::new()
        .prefix("av1-")
        .tempdir_in("target")
        .unwrap();
    let root = dir.path().canonicalize().unwrap();
    let token = Control::default();
    let file = assemble(&req, &[input], &root, &token, &|_| {}).unwrap();
    req.verify(&file, &token).unwrap();
    let media = probe(&file, &token).unwrap();
    assert_eq!(media["streams"][0]["codec_name"], "av1");
    assert_eq!(media["streams"][1]["codec_name"], "aac");
    if std::env::var_os("OPVID_QA_KEEP").is_some() {
        println!("QA output {}", dir.keep().display());
    }
}

#[test]
#[ignore = "yt-dlp, FFmpeg, qa07 fixtures and a local HTTP server"]
fn multiple_tracks_keep_aac_and_convert_only_opus() {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa07/media");
    let info = Catalog::fixture(
        br#"{"id":"case","formats":[
    {"format_id":"v","vcodec":"avc1","acodec":"none"},
    {"format_id":"a","vcodec":"none","acodec":"opus","language":"ru"},
    {"format_id":"b","vcodec":"none","acodec":"mp4a.40.2","language":"en"}]}"#,
    );
    let mut sel = Selection::recommended(info);
    let en = sel
        .choices()
        .into_iter()
        .find(|a| a.language_code() == "en")
        .unwrap();
    sel.toggle_track(en).unwrap();
    let req = sel.request().unwrap();
    assert_eq!(req.audio.len(), 2);
    let token = Control::default();
    let aac = root.join("compatible.mp4");
    let files = [aac.clone(), root.join("opus.mkv"), aac.clone()];
    let file = assemble(&req, &files, dir.path(), &token, &|_| {}).unwrap();
    req.verify(&file, &token).unwrap();
    let digest = |path: &Path, mapping: &str| {
        let mut cmd = Command::new(utility("ffmpeg.exe").unwrap());
        cmd.args(["-v", "error", "-i"])
            .arg(path)
            .args(["-map", mapping, "-c", "copy", "-f", "hash", "-"]);
        run(cmd, &token, 60, OUTPUT, &|_| {}).unwrap()
    };
    assert_eq!(digest(&aac, "0:a:0"), digest(&file, "0:a:1"));
    assert_eq!(digest(&aac, "0:v:0"), digest(&file, "0:v:0"));
}

#[test]
#[ignore = "yt-dlp, FFmpeg, qa07 fixtures and a local HTTP server"]
fn editing_download_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa07/media");
    let token = Control::default();
    let server = Server::paced(fs::read(source.join("compatible.mp4")).unwrap());
    let info = Link::parse(&server.url("paced.mp4"))
        .unwrap()
        .inspect(Default::default(), &token)
        .unwrap();
    let req = Selection::recommended(info).request().unwrap();
    assert!(req.editing_mp4);
    let output = dir.path().join("монтаж.mp4");
    let events = std::cell::RefCell::new(Vec::new());
    req.execute(
        &output,
        &token,
        |n| {
            if n == 100 {
                assert!(output.is_file());
            }
            events.borrow_mut().push(n);
        },
        |_| Ok(()),
    )
    .unwrap();
    let events = events.into_inner();
    eprintln!("Measured download: {events:?}");
    assert_eq!(events.first(), Some(&0));
    assert!(events.iter().any(|n| (1..85).contains(n)), "{events:?}");
    assert!(events.contains(&94));
    assert!(events.contains(&95));
    assert!(events.windows(2).all(|v| v[0] < v[1]));
    assert_eq!(events.last(), Some(&100));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let info = probe(&output, &Control::default()).unwrap();
    assert_eq!(info["streams"][0]["codec_name"], "h264");
    assert_eq!(info["streams"][1]["codec_name"], "aac");
}
