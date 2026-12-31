use super::super::{Catalog, OUTPUTS, Selection, Stream};
use serde_json::{Value, json};

fn choose(formats: Value) -> Selection {
    let data = json!({"id":"clip", "formats":formats}).to_string();
    Selection::recommended(Catalog::fixture(data.as_bytes()))
}

#[test]
fn tiktok_keeps_the_published_mix_and_verifies_the_encoded_dimensions() {
    let mut data = json!({"id":"clip","extractor_key":"TikTok","formats":[
        {"format_id":"audio","vcodec":"none","acodec":"aac","ext":"m4a"},
        {"format_id":"h264_540p_800567-1","width":576,"height":1024,"vcodec":"h264","acodec":"aac","ext":"mp4"}
    ]});
    let catalog = Catalog::fixture(data.to_string().as_bytes());
    let mut selection = Selection::recommended(catalog);
    let request = selection.request().unwrap();
    let stream = request.video().unwrap();
    assert_eq!(request.audio(), std::slice::from_ref(stream));
    assert_eq!(stream.to_string(), "540p");
    assert!(stream.matches(&data["formats"][1]));
    assert!(stream.matches_dimensions(&json!({"width":540,"height":960})));
    assert!(stream.matches_dimensions(&json!({"width":576,"height":1024})));
    assert!(!stream.matches_dimensions(&json!({"width":540,"height":720})));
    assert!(!stream.matches_dimensions(&json!({"width":360,"height":960})));
    selection.choose(OUTPUTS[2]).unwrap();
    assert_eq!(selection.request().unwrap().audio()[0].id(), stream.id());
    data["extractor_key"] = json!("Other");
    let ordinary = Catalog::fixture(data.to_string().as_bytes());
    assert_eq!(ordinary.audio.len(), 1);
    assert!(!ordinary.video[0].matches_dimensions(&json!({"width":540,"height":960})));
    data["extractor_key"] = json!("TikTok");
    data["formats"][1]["acodec"] = json!("none");
    assert_eq!(Catalog::fixture(data.to_string().as_bytes()).audio.len(), 1);
}

#[test]
fn one_recommendation_per_resolution_keeps_real_ids_for_transfer() {
    let mut sel = choose(json!([
        {"format_id":"399","height":1080,"vcodec":"av01.0","acodec":"none","ext":"mp4"},
        {"format_id":"248","height":1080,"vcodec":"vp9","acodec":"none"},
        {"format_id":"614","height":1080,"vcodec":"vp09.00","acodec":"none"},
        {"format_id":"137","height":1080,"vcodec":"avc1","acodec":"none"},
        {"format_id":"270","height":1080,"vcodec":"avc1","acodec":"none"},
        {"format_id":"401","height":2160,"vcodec":"av01","acodec":"none"},
        {"format_id":"hidden","height":2160,"fps":120,"has_drm":true},
        {"format_id":"398","height":720,"vcodec":"av01","acodec":"none"},
        {"format_id":"unknown","acodec":"none"},
        {"format_id":"140","vcodec":"none","ext":"m4a","language":"ru","abr":128}
    ]));
    assert_eq!(
        sel.videos().iter().map(Stream::id).collect::<Vec<_>>(),
        ["401", "399", "398"]
    );
    assert_eq!(sel.video.as_ref().unwrap().id(), "401");
    assert_eq!(sel.videos()[1].to_string(), "1080p · Full HD");
    let raw = sel.info.clone().unwrap();
    let other = raw.video.iter().find(|v| v.id() == "137").unwrap().clone();
    assert!(sel.select_video(other.clone()).is_err());
    sel.select_video(sel.videos()[1].clone()).unwrap();
    let req = sel.request().unwrap();
    assert_eq!(req.video().unwrap().id(), "399");
    assert_eq!(req.audio()[0].id(), "140");
    assert_eq!(req.extension(), "mp4");
    let mut exact = Selection::new(raw);
    exact.select_video(other).unwrap();
    assert_eq!(exact.request().unwrap().video().unwrap().id(), "137");
}

#[test]
fn frame_rate_hdr_and_source_grade_before_codec_then_bitrate() {
    let sel = choose(json!([
        {"format_id":"60fps","height":2160,"fps":59.94,"vcodec":"vp9"},
        {"format_id":"30fps","height":2160,"fps":30,"vcodec":"av01"},
        {"format_id":"hdr","height":1440,"dynamic_range":"HDR10","vcodec":"vp09"},
        {"format_id":"sdr","height":1440,"dynamic_range":"SDR","vcodec":"av01"},
        {"format_id":"premium","height":1080,"quality":10,"vcodec":"vp9"},
        {"format_id":"base","height":1080,"quality":9,"vcodec":"av01"},
        {"format_id":"more","height":720,"vbr":2300,"vcodec":"vp9"},
        {"format_id":"less","height":720,"vbr":1200,"vcodec":"vp09"},
        {"format_id":"portrait","height":854,"width":480}
    ]));
    assert_eq!(
        sel.videos().iter().map(Stream::id).collect::<Vec<_>>(),
        ["60fps", "hdr", "premium", "more", "portrait"]
    );
    assert_eq!(sel.videos().last().unwrap().to_string(), "480p");
}

#[test]
fn deduplicate_encodings_but_keep_languages_original_and_dub() {
    let mut sel = choose(json!([
        {"format_id":"v","height":1080,"acodec":"none"},
        {"format_id":"original","language":"ru","vcodec":"none","format_note":"original, high","abr":192},
        {"format_id":"low","language":"ru","vcodec":"none","format_note":"original, low","abr":64},
        {"format_id":"dub","language":"ru","vcodec":"none","format_note":"dub, medium","abr":128},
        {"format_id":"en","language":"en","vcodec":"none","format_note":"medium","abr":128},
        {"format_id":"drc","language":"en","vcodec":"none","format_note":"medium, DRC","abr":129},
        {"format_id":"default","language":"en","vcodec":"none","format_note":"Default, low"}
    ]));
    for mode in [OUTPUTS[0], OUTPUTS[2]] {
        sel.choose(mode).unwrap();
        let tracks = sel.choices();
        assert_eq!(tracks.len(), 3);
        assert!(
            tracks
                .iter()
                .any(|a| a.id() == "original" && a.audio_label() == "Русский, оригинал")
        );
        assert!(
            tracks
                .iter()
                .any(|a| a.id() == "dub" && a.audio_label() == "Русский, дубляж")
        );
        assert!(
            tracks
                .iter()
                .any(|a| a.id() == "en" && a.audio_label() == "Английский")
        );
    }
}

#[test]
fn mixed_catalog_retains_embedded_language_even_if_its_video_is_hidden() {
    let mut sel = choose(json!([
        {"format_id":"v","height":1080,"vcodec":"av01","acodec":"none"},
        {"format_id":"embedded","height":1080,"vcodec":"avc1","acodec":"aac","language":"ru"},
        {"format_id":"separate","vcodec":"none","language":"en","abr":128}
    ]));
    assert_eq!(sel.videos().len(), 1);
    assert_eq!(sel.choices().len(), 2);
    let request = sel.request().unwrap();
    assert_eq!(request.video().unwrap().id(), "v");
    assert_eq!(request.audio()[0].id(), "embedded");
    sel.choose(OUTPUTS[2]).unwrap();
    assert_eq!(sel.request().unwrap().audio()[0].id(), "embedded");
}

#[test]
fn changing_resolution_keeps_embedded_audio_and_silent_mode_is_independent() {
    let mut sel = choose(json!([
        {"format_id":"full","height":1080,"vcodec":"av01","acodec":"none"},
        {"format_id":"combined","height":1080,"vcodec":"avc1","acodec":"aac","language":"ru"},
        {"format_id":"low","height":720,"vcodec":"avc1","acodec":"aac","language":"ru"}
    ]));
    assert_eq!(sel.video.as_ref().unwrap().id(), "combined");
    assert_eq!(sel.choices().len(), 1);
    sel.choose(OUTPUTS[1]).unwrap();
    assert_eq!(sel.request().unwrap().video().unwrap().id(), "full");
    sel.select_video(sel.videos()[1].clone()).unwrap();
    sel.choose(OUTPUTS[0]).unwrap();
    assert_eq!(sel.request().unwrap().audio()[0].id(), "low");
    assert!(!sel.select_video(sel.videos()[0].clone()).unwrap());
    assert_eq!(sel.request().unwrap().audio()[0].id(), "combined");
    let unknown = choose(json!([{"format_id":"single","ext":"mp4"}]));
    assert_eq!(unknown.videos()[0].to_string(), "Авто");
    assert!(unknown.request().is_some());
}

#[test]
fn prefer_native_aac_only_within_the_selected_voice() {
    let mut s = choose(json!([
        {"format_id":"399","height":1080,"vcodec":"av01","acodec":"none","ext":"mp4"},
        {"format_id":"251-20","language":"ru","format_note":"original, high","vcodec":"none","acodec":"opus","abr":160,"ext":"webm","audio_channels":2},
        {"format_id":"140-20","language":"ru","format_note":"original, medium","vcodec":"none","acodec":"mp4a.40.2","abr":128,"ext":"m4a","audio_channels":2},
        {"format_id":"dub","language":"ru","format_note":"dub, high","vcodec":"none","acodec":"aac","abr":256},
        {"format_id":"en","language":"en","format_note":"original, high","vcodec":"none","acodec":"aac","abr":320}
    ]));
    s.audio = vec![
        s.choices()
            .into_iter()
            .find(|a| a.id() == "251-20")
            .unwrap(),
    ];
    let request = s.request().unwrap();
    assert_eq!(request.video().unwrap().id(), "399");
    assert_eq!(request.audio()[0].id(), "140-20");
    assert_eq!(request.extension(), "mp4");
    assert!(request.editing_mp4());
    assert_eq!(
        s.request_with(false, false).unwrap().audio()[0].id(),
        "251-20"
    );
    s.choose(OUTPUTS[2]).unwrap();
    s.toggle_track(
        s.choices()
            .into_iter()
            .find(|a| a.id() == "251-20")
            .unwrap(),
    )
    .unwrap();
    let audio = s.request().unwrap();
    assert_eq!(audio.audio()[0].id(), "251-20");
    assert!(!audio.editing_mp4());
}

#[test]
fn opus_stays_the_source_when_aac_would_degrade_it() {
    let s = choose(json!([
        {"format_id":"399","height":1080,"vcodec":"av01","acodec":"none","ext":"mp4"},
        {"format_id":"251","language":"ru","vcodec":"none","acodec":"opus","abr":160,"ext":"webm","audio_channels":2},
        {"format_id":"139","language":"ru","vcodec":"none","acodec":"mp4a.40.5","abr":48,"ext":"m4a"},
        {"format_id":"mono","language":"ru","vcodec":"none","acodec":"aac","audio_channels":1,"abr":128},
        {"format_id":"drc","language":"ru","vcodec":"none","acodec":"aac","format_note":"DRC","abr":192}
    ]));
    let r = s.request().unwrap();
    assert_eq!(r.audio()[0].id(), "251");
    assert_eq!(r.extension(), "mp4");
    assert_eq!(s.request_with(false, false).unwrap().extension(), "mkv");
}

#[test]
fn a_track_listed_twice_is_offered_once() {
    let mut sel = choose(json!([
        {"format_id":"v","height":1080,"acodec":"none"},
        {"format_id":"1","language":"en-US","vcodec":"none","format_note":"English (US) original, low","abr":48},
        {"format_id":"2","language":"en-US","vcodec":"none","format_note":"American English - original (original), medium","abr":128},
        {"format_id":"3","language":"ru","vcodec":"none","format_note":"Russian, low","abr":48},
        {"format_id":"4","language":"ru","vcodec":"none","format_note":"Русский - dubbed, medium","abr":128}
    ]));
    sel.choose(OUTPUTS[0]).unwrap();
    let mut labels: Vec<_> = sel.choices().iter().map(|a| a.audio_label()).collect();
    labels.sort();
    assert_eq!(labels, ["Английский (США), оригинал", "Русский, дубляж"]);
}

#[cfg(feature = "desktop")]
#[test]
fn language_switch_preserves_track_keys_and_narrator_names() {
    use crate::{download::caption_name, i18n::Language};
    let mut sel = choose(json!([
        {"format_id":"v","height":1080,"acodec":"none"},
        {"format_id":"1","language":"en-US","vcodec":"none","format_note":"English (US) original"},
        {"format_id":"2","language":"ru","vcodec":"none","format_note":"История"}
    ]));
    sel.choose(OUTPUTS[0]).unwrap();
    let tracks = sel.choices();
    let original = tracks.iter().find(|s| s.id() == "1").unwrap();
    let named = tracks.iter().find(|s| s.id() == "2").unwrap();
    let key = original.audio_label();
    Language::English.activate();
    assert_eq!(original.display_audio_label(), "English (US), original");
    assert_eq!(named.display_audio_label(), "Russian, История");
    assert_eq!(
        caption_name("pt-BR", true),
        "Portuguese (Brazil), auto-generated"
    );
    assert_eq!(original.audio_label(), key);
    Language::Russian.activate();
    assert_eq!(original.display_audio_label(), key);
}
