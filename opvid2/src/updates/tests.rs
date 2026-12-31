use super::*;
use package::*;
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
fn hex(raw: &[u8]) -> String {
    use std::fmt::Write;
    raw.iter().fold(String::new(), |mut s, b| {
        write!(&mut s, "{b:02x}").unwrap();
        s
    })
}
fn signing() -> (Ed25519KeyPair, String) {
    let der = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(der.as_ref()).unwrap();
    let key = hex(pair.public_key().as_ref());
    (pair, key)
}
fn sign(pair: &Ed25519KeyPair, desc: &Value) -> Signed {
    let payload = desc.to_string();
    let signature = hex(pair.sign(payload.as_bytes()).as_ref());
    Signed { payload, signature }
}
fn package(id: &str, version: &str, data: &[u8]) -> Value {
    let digest = format!("{:x}", Sha256::digest(data));
    json!({"product":"opvid2-windows-x64","compat":1,"id":id,"version":version,"expires":now()+3600,
        "files":required(id).iter().map(|n|json!({"name":n,"sha256":digest,"size":data.len()})).collect::<Vec<_>>()})
}
#[test]
fn changes_to_metadata_keys_and_paths_fail_closed() {
    let (pair, key) = signing();
    let desc = package("yt", "2027.2.1", b"content");
    let signed = sign(&pair, &desc);
    let key = Some(key.as_str());
    assert!(validate(Proof::Signed(signed.clone()), None, true).is_err());
    let mut changed = signed.clone();
    changed.payload.push(' ');
    assert!(validate(Proof::Signed(changed), key, true).is_err());
    assert!(catalog(&serde_json::to_vec(&[&signed, &signed]).unwrap(), key).is_err());
    assert!(catalog(&serde_json::to_vec(&[signed]).unwrap(), key).is_ok());
    for id in IDS {
        let p = package(id, "9999.0.1", b"payload");
        assert!(
            validate(Proof::Signed(sign(&pair, &p)), key, true).is_ok(),
            "{id}"
        );
    }
    for (field, value) in [
        ("product", json!("opvid1")),
        ("compat", json!(2)),
        ("version", json!("../../evil")),
        ("expires", json!(1)),
    ] {
        let mut d = desc.clone();
        d[field] = value;
        assert!(validate(Proof::Signed(sign(&pair, &d)), key, true).is_err())
    }
    for name in [
        r"..\escape.dll",
        "C:/fake.dll",
        "x.dll:ads",
        "nul.dll",
        "WHISPER.DLL",
        "other.exe",
        "x?.dll",
    ] {
        let mut d = package("cpu", "6200.0.0", b"fixture");
        let mut extra = d["files"][0].clone();
        extra["name"] = json!(name);
        d["files"].as_array_mut().unwrap().push(extra);
        assert!(
            validate(Proof::Signed(sign(&pair, &d)), key, true).is_err(),
            "{name}"
        );
    }
    assert!(runtime::newer("2.0.0-alpha.15", "2.0.0-alpha.9"));
    assert!(!runtime::newer("2.0.0-alpha.15", "2.0.0"));
}
#[test]
fn separate_host_verifies_whole_groups_and_uses_only_tools() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (pair, key) = signing();
    let key = Some(key.as_str());
    let stage = |id, version| {
        let data = b"fixture";
        let proof = Proof::Signed(sign(&pair, &package(id, version, data)));
        let slot = validate(proof.clone(), key, false).unwrap().slot(root);
        fs::create_dir(&slot).unwrap();
        let path = slot.join(required(id)[0]);
        fs::write(&path, data).unwrap();
        (proof, path)
    };
    let (app, app_path) = stage("app", "9999.0.0");
    let (new, _) = stage("yt", "9999.0.1");
    let (old, old_path) = stage("yt", "9999.0.0");
    let state = store::Snapshot {
        current: vec![app, new],
        previous: Some(vec![old]),
    };
    let bytes = serde_json::to_vec(&state).unwrap();
    let path = root.join("state.json");
    fs::write(&path, &bytes).unwrap();
    let inspect = || {
        let (items, issue) = runtime::component_set(root, key);
        let versions = items
            .into_iter()
            .map(|item| (item.package.id, item.package.version))
            .collect::<Vec<_>>();
        (versions, issue)
    };
    assert_eq!(inspect(), (vec![("yt".into(), "9999.0.1".into())], false));
    fs::write(app_path, b"altered").unwrap();
    assert_eq!(inspect(), (vec![("yt".into(), "9999.0.0".into())], true));
    fs::write(old_path, b"altered").unwrap();
    assert_eq!(inspect(), (vec![], true));
    assert_eq!(fs::read(path).unwrap(), bytes);
}
#[cfg(feature = "desktop")]
#[test]
fn damaged_files_cancel_and_stale_snapshot_never_publish() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("feed/blobs")).unwrap();
    let (pair, key) = signing();
    let desc = package("yt", "2027.1.1", b"fixture");
    let key = Some(key.as_str());
    let item = validate(Proof::Signed(sign(&pair, &desc)), key, true).unwrap();
    let file = &item.package.files[0];
    fs::write(root.join("feed/blobs").join(&file.sha256), b"badfile").unwrap();
    let token = Control::default();
    let state = store::load(root).unwrap();
    let items = Some(std::slice::from_ref(&item));
    assert!(store::commit(root, &state, items, key, None, &token, |_, _| {}).is_err());
    assert!(!root.join("state.json").exists());
    let err = store::commit(root, &state, items, key, None, &token, |_, _| {
        token.cancel();
    })
    .unwrap_err();
    assert_eq!(err, STOP);
    assert!(!root.join("state.json").exists());
    let slot = item.slot(root);
    fs::create_dir(&slot).unwrap();
    fs::write(slot.join(&file.name), b"fixture").unwrap();
    let active = store::Snapshot {
        current: vec![item.proof.clone()],
        previous: Some(vec![]),
    };
    store::atomic(root, "state.json", &serde_json::to_vec(&active).unwrap()).unwrap();
    let token = Control::default();
    assert!(store::resolve(root, &active.current, key, &token).is_ok());
    fs::write(slot.join("extra.dll"), b"x").unwrap();
    assert!(store::resolve(root, &active.current, key, &token).is_err());
    assert!(store::commit(root, &state, items, key, None, &token, |_, _| {}).is_err());
    assert_eq!(store::load(root).unwrap(), active);
    let restored = store::commit(root, &active, None, key, None, &token, |_, _| {}).unwrap();
    assert_eq!(restored, state);
    assert_eq!(store::load(root).unwrap(), state);
}
#[cfg(feature = "desktop")]
#[test]
fn unpublished_channel_never_claims_all_versions_are_current() {
    let s = State {
        status: network::NOT_PUBLISHED.into(),
        ..Default::default()
    };
    assert!(s.partial_check());
    assert!(!s.notice());
}
#[cfg(feature = "desktop")]
#[test]
fn periodic_check_respects_preferences_and_never_competes_with_an_install() {
    use iced::futures::{StreamExt, executor::block_on, pin_mut};
    let events = update_ticks(&Duration::from_millis(1));
    pin_mut!(events);
    for _ in 0..2 {
        assert!(matches!(
            block_on(events.next()),
            Some(Message::Updates(Event::Hourly))
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let mut app = crate::desktop::tests::open(dir.path());
    assert!(!app.can_poll_updates());
    let _ = app.update_event(Event::Hourly);
    assert!(!app.updates.busy);
    app.updates.auto = true;
    assert!(app.can_poll_updates());
    for phase in [
        Phase::Review,
        Phase::Confirm,
        Phase::Queued,
        Phase::Preparing,
        Phase::Ready,
    ] {
        app.updates.app.phase = phase;
        let _ = app.update_event(Event::Hourly);
        assert!(!app.updates.busy);
    }
    app.updates.app.phase = Phase::Hidden;
    let _ = app.update_event(Event::Hourly);
    assert!(app.updates.busy && !app.can_poll_updates());
    let token = app.updates.token.clone().unwrap();
    let _ = app.update_event(Event::Hourly);
    assert!(Arc::ptr_eq(&token, app.updates.token.as_ref().unwrap()));
    app.updates.stop();
}
#[cfg(feature = "desktop")]
#[test]
fn updates_wait_for_running_work_and_do_not_start_for_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App {
        session: crate::Session::initialized(crate::Profile::open(dir.path()).unwrap()),
        ..App::default()
    };
    app.session.page = Page::Updates;
    let _ = app.update_event(Event::Auto(false));
    assert_eq!(fs::read(dir.path().join(AUTO)).unwrap(), b"0");
    app.updates.rows.push(Row {
        name: "yt",
        installed: "x".into(),
        available: "y".into(),
        bytes: 12,
        item: Some(builtin("yt").unwrap()),
    });
    app.session.inspections = 1;
    let _ = app.update_event(Event::Install(Some(0)));
    assert!(app.updates.error && !app.updates.busy);
}
#[cfg(feature = "desktop")]
#[test]
#[ignore = "Uses the standalone Windows QA executables, offline."]
fn native_signed_pair_and_atomic_rollback() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("feed/blobs")).unwrap();
    let (pair, key) = signing();
    let token = Control::default();
    let key = Some(key.as_str());
    let mut items = vec![];
    for id in ["yt", "deno"] {
        let path = crate::speech::app_dir()
            .join("download")
            .join(required(id)[0]);
        let data = fs::read(path).unwrap();
        let desc = package(id, "2099.1.1", &data);
        let item = validate(Proof::Signed(sign(&pair, &desc)), key, true).unwrap();
        fs::write(
            root.join("feed/blobs").join(&item.package.files[0].sha256),
            data,
        )
        .unwrap();
        items.push(item);
    }
    let empty = store::load(root).unwrap();
    let bad = validate(
        Proof::Signed(sign(
            &pair,
            &package("deno", "2099.2.1", b"not a windows executable"),
        )),
        key,
        true,
    )
    .unwrap();
    fs::write(
        root.join("feed/blobs").join(&bad.package.files[0].sha256),
        b"not a windows executable",
    )
    .unwrap();
    assert!(
        store::commit(
            root,
            &empty,
            Some(&[items[0].clone(), bad]),
            key,
            None,
            &token,
            |_, _| {}
        )
        .is_err()
    );
    assert_eq!(store::load(root).unwrap(), empty);
    let current = store::commit(root, &empty, Some(&items), key, None, &token, |_, _| {}).unwrap();
    assert_eq!(
        store::resolve(root, &current.current, key, &token)
            .unwrap()
            .len(),
        2
    );
    assert!(store::commit(root, &current, Some(&items), key, None, &token, |_, _| {}).is_err());
    assert_eq!(
        store::commit(root, &current, None, key, None, &token, |_, _| {}).unwrap(),
        empty
    );
}
#[cfg(feature = "desktop")]
#[test]
#[ignore = "Download and probe pinned yt-dlp and Deno in an empty temporary folder."]
fn live_download_pair() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let token = Control::default();
    let empty = store::load(root).unwrap();
    let items = [builtin("yt").unwrap(), builtin("deno").unwrap()];
    let mut last = 0;
    let current = store::commit(
        root,
        &empty,
        Some(&items),
        None,
        None,
        &token,
        |n, total| {
            assert!(n >= last && n <= total);
            last = n;
        },
    )
    .unwrap();
    assert_eq!(last, items.iter().map(Item::bytes).sum::<u64>());
    assert_eq!(
        store::resolve(root, &current.current, None, &token)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        store::commit(root, &current, None, None, None, &token, |_, _| {}).unwrap(),
        empty
    );
}
