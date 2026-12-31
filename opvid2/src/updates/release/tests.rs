use super::*;
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};
fn setup() -> (Ed25519KeyPair, String, Value) {
    let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap();
    let key = hex(pair.public_key().as_ref());
    (
        pair,
        key,
        json!({"channel":"stable","product":"opvid2-windows-x64","sequence":20,
    "version":"3.0.0","minimum":"2.0.4","expires":package::now()+10000,
    "ru":"Обновление","en":"New version","reset":false,
    "setup":{"name":"OPvid-Studio-3.0.0-Setup.exe","size":50,"sha256":"a".repeat(64)},
    "components":[]}),
    )
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn raw(pair: &Ed25519KeyPair, r: &Value) -> Vec<u8> {
    let payload = r.to_string();
    serde_json::to_vec(&Signed {
        signature: hex(pair.sign(payload.as_bytes()).as_ref()),
        payload,
    })
    .unwrap()
}
#[test]
fn recent_component_scan_never_hides_a_new_app_release() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let token = Control::default();
    let (pair, key, mut r) = setup();
    let key = Some(key.as_str());
    r["version"] = json!(BASE[0]);
    r["setup"]["name"] = json!(format!("OPvid-Studio-{}-Setup.exe", BASE[0]));
    let first = refresh(dir, false, &token, key, || Ok(raw(&pair, &r))).unwrap();
    assert!(first.app.is_none() && first.check_components);
    let now = package::now();
    let stamp = (now - 60).to_string();
    store::atomic(dir, COMPONENT_CHECK, stamp.as_bytes()).unwrap();
    r["version"] = json!("3.0.0");
    r["setup"]["name"] = json!("OPvid-Studio-3.0.0-Setup.exe");
    r["sequence"] = json!(21);
    let next = refresh(dir, false, &token, key, || Ok(raw(&pair, &r))).unwrap();
    assert_eq!(next.app.unwrap().version, "3.0.0");
    assert!(!next.offline && !next.check_components);
    assert_eq!(prior(dir).unwrap().unwrap(), raw(&pair, &r));
    assert_eq!(
        store::read(&dir.join(COMPONENT_CHECK)).unwrap(),
        stamp.as_bytes()
    );
    let forced = refresh(dir, true, &token, key, || Ok(raw(&pair, &r))).unwrap();
    assert!(forced.check_components);
    assert!(recent_components(dir, now - 61 + COMPONENT_INTERVAL));
    assert!(!recent_components(dir, now - 60 + COMPONENT_INTERVAL));
    assert!(!recent_components(dir, now - 61));
    r["sequence"] = json!(22);
    let component = json!({"product":"opvid2-windows-x64","compat":1,"id":"yt",
        "version":"9999.0.0","expires":now+1000,
        "files":[{"name":package::required("yt")[0],"size":123,"sha256":"b".repeat(64)}]});
    r["components"] = json!([serde_json::from_slice::<Signed>(&raw(&pair, &component)).unwrap()]);
    let changed = refresh(dir, false, &token, key, || Ok(raw(&pair, &r))).unwrap();
    assert!(changed.check_components);
    assert_eq!(changed.items.len(), 1);
}

#[test]
fn offline_fallback_requires_valid_unexpired_data_and_never_masks_bad_feeds() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let token = Control::default();
    let (pair, key, mut r) = setup();
    let key = Some(key.as_str());
    let offline = || refresh(dir, false, &token, key, || Err(network::NETWORK));
    assert!(offline().is_err());
    let good = raw(&pair, &r);
    store::atomic(dir, LAST, &good).unwrap();
    let cached = offline().unwrap();
    assert!(cached.offline && cached.check_components);
    assert_eq!(cached.app.unwrap().version, "3.0.0");
    assert!(!dir.join(COMPONENT_CHECK).exists());
    assert!(refresh(dir, false, &token, key, || Ok(vec![1])).is_err());
    assert!(refresh(dir, false, &token, key, || Err(network::NOT_PUBLISHED)).is_err());
    r["sequence"] = json!(19);
    assert!(refresh(dir, false, &token, key, || Ok(raw(&pair, &r))).is_err());
    assert_eq!(prior(dir).unwrap().unwrap(), good);
    r["expires"] = json!(1);
    store::atomic(dir, LAST, &raw(&pair, &r)).unwrap();
    assert!(offline().is_err());
    store::atomic(dir, LAST, b"invalid").unwrap();
    assert!(offline().is_err());
    store::atomic(dir, LAST, &good).unwrap();
    assert!(
        refresh(dir, false, &token, key, || {
            token.cancel();
            Err(network::NETWORK)
        })
        .is_err()
    );
}

#[test]
fn stable_channel_checks_publisher_and_consent() {
    let (pair, key, mut r) = setup();
    let before = raw(&pair, &r);
    let verified = validate(&before, None, Some(&key)).unwrap();
    assert!(verified.items.is_empty());
    assert!(!offer(verified.data, false).unwrap().reset);
    r["reset"] = json!(true);
    let same = raw(&pair, &r);
    assert!(validate(&same, Some(&before), Some(&key)).is_err());
    r["sequence"] = json!(21);
    let after = raw(&pair, &r);
    assert!(
        offer(
            validate(&after, Some(&before), Some(&key)).unwrap().data,
            false
        )
        .unwrap()
        .reset
    );
    assert!(validate(&before, Some(&after), Some(&key)).is_err());
    assert!(validate(&after, None, Some(&setup().1)).is_err());
    let mut edited: Signed = serde_json::from_slice(&after).unwrap();
    edited.payload = edited.payload.replace("true", "false");
    assert!(validate(&serde_json::to_vec(&edited).unwrap(), None, Some(&key)).is_err());
}
#[test]
fn reject_incompatible_expired_and_arbitrary_executables() {
    let (pair, key, r) = setup();
    for (field, value) in [
        ("expires", json!(1)),
        ("minimum", json!("2.9.0")),
        ("version", json!("3.0.0-beta")),
        ("channel", json!("test")),
        ("components", json!([{"payload":"bad","signature":"bad"}])),
    ] {
        let mut bad = r.clone();
        bad[field] = value;
        assert!(validate(&raw(&pair, &bad), None, Some(&key)).is_err());
    }
    let mut bad = r;
    bad["setup"]["name"] = json!("../not-setup.exe");
    assert!(validate(&raw(&pair, &bad), None, Some(&key)).is_err());
}
#[test]
fn github_feed_and_delivery_are_restricted() {
    assert!(github(
        "https://github.com/owner/project/releases/latest/download/opvid-stable.json"
    ));
    for repo in [
        "user:pass@github.com/org/repo",
        "github.com/../repo",
        "github.com.evil/org/repo",
        "github.com/org/repo/extra",
    ] {
        assert!(!github(&format!(
            "https://{repo}/releases/latest/download/opvid-stable.json"
        )));
    }
    for url in [
        "http://github.com/",
        "https://github.com:8000/",
        "https://a@github.com/",
        "https://github.com.evil/",
    ] {
        assert!(!package::github_host(&url.parse().unwrap()));
    }
    assert!(package::github_host(
        &"https://release-assets.githubusercontent.com/a"
            .parse()
            .unwrap()
    ));
}
