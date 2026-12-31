use super::*;
use serde_json::json;

pub(crate) fn fixture() -> Secret {
    Secret::new(
        json!({
            "revision":"12345678-1234-1234-1234-123456789abc","baseUrl":"https://auth.qwen.ai",
            "clientId":"qwen-code-cli","models":["qwen3.8-max"],
            "tokens":{"access_token":"synthetic-local-session","refresh_token":"fixture-refresh",
                "token_type":"Bearer","scope":"","expires_in":3600,"expiresAt":4102444800000u64}
        })
        .to_string(),
    )
}

#[test]
fn catalog_input_and_structured_answer_are_bounded() {
    assert_eq!(
        models(br#"["qwen3.8-max","other-family","other-family","vendor:alias","whisper-1","-x"]"#)
            .unwrap(),
        ["other-family", "qwen3.8-max"]
    );
    let message = input("/auth\n @C:/secret.txt\nmail@example.org");
    assert!(!message.starts_with('/') && !message.contains('@') && message.contains(r"\u0040"));
    let mut last = json!({"type":"result","subtype":"success","is_error":false,"structured_result":{"items":[{"id":1,"text":"Привет"}]}});
    assert!(
        parse_translation(json!([{}, last]).to_string().as_bytes())
            .unwrap()
            .contains("Привет")
    );
    last["is_error"] = json!(true);
    assert!(parse_translation(json!([last]).to_string().as_bytes()).is_err());
    assert!(parse_translation(br#"[{"type":"assistant","result":"private"}]"#).is_err());
    assert!(identity(&fixture().expose().replace("auth.qwen.ai", "example.org")).is_err());
}

#[test]
fn cleanup_after_crash_only_removes_transient_session() {
    let root = tempfile::tempdir().unwrap();
    let dir = workspace(root.path()).unwrap();
    for p in [dir.path(), root.path()] {
        fs::write(p.join(FILE), "fixture").unwrap();
        fs::write(p.join("keep.txt"), "fixture").unwrap();
    }
    recover(root.path());
    assert!(!dir.path().join(FILE).exists());
    assert!(dir.path().join("keep.txt").exists());
    assert!(root.path().join(FILE).exists());
}

#[test]
fn cancelled_login_does_not_launch_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    let token = Control::default();
    token.cancel();
    assert_eq!(login(dir.path(), &token).unwrap_err(), CANCEL);
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn protected_session_stays_bound_on_rotation_but_not_new_login() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let data = fixture();
    vault::save(root, S, &data).unwrap();
    let id = vault::revision(root, S).unwrap().unwrap();
    let bytes = fs::read(root.join("qwen.session.dpapi")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("synthetic-local-session"));
    let new = Secret::new(data.expose().replace("synthetic-local-session", "rotated"));
    vault::save(root, S, &new).unwrap();
    assert_eq!(
        vault::load_bound(root, S, &id).unwrap().expose(),
        new.expose()
    );
    let other = Secret::new(data.expose().replace("12345678-", "98765432-"));
    vault::save(root, S, &other).unwrap();
    assert!(Client::bound(root, &id).is_err());
    assert!(
        vault::save(
            root,
            S,
            &Secret::new("plain-api-key-should-be-rejected".into())
        )
        .is_err()
    );
    remove(root).unwrap();
    assert!(vault::revision(root, S).unwrap().is_none());
}
