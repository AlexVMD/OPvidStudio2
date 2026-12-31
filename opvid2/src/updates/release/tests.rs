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
fn stable_channel_checks_publisher_and_consent() {
    let (pair, key, mut r) = setup();
    let before = raw(&pair, &r);
    let (release, items) = validate(&before, None, Some(&key)).unwrap();
    assert!(items.is_empty());
    assert!(!offer(release).unwrap().reset);
    r["reset"] = json!(true);
    let same = raw(&pair, &r);
    assert!(validate(&same, Some(&before), Some(&key)).is_err());
    r["sequence"] = json!(21);
    let after = raw(&pair, &r);
    assert!(
        offer(validate(&after, Some(&before), Some(&key)).unwrap().0)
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
