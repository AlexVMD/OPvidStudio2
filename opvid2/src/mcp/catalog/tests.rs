use super::*;

#[test]
fn every_multilingual_whisper_has_the_same_identifier_for_install_and_recognition() {
    for (name, id) in crate::speech::WHISPER {
        assert_eq!(selected(&json!({"id":name}), false), Ok((name, id)));
    }
    assert_eq!(selected(&json!({"id":"distil-large-v3"}), false), Err(BAD));
}

#[test]
fn discovery_and_dispatch_enforce_independent_grants() {
    let mut g = Grants {
        install: true,
        remove: true,
        modify: true,
        ..Default::default()
    };
    assert!(specs(&g).is_empty());
    let mut q = Queue::default();
    let mut p = Preferences::default();
    for name in [
        "list_models",
        "get_settings",
        "update_settings",
        "install_model",
        "remove_model",
    ] {
        assert_eq!(call(name, &json!({}), &g, &mut q, &mut p), Err(DENIED));
    }
    g.models = true;
    g.settings = true;
    assert_eq!(specs(&g).len(), 4);
    assert_eq!(
        call("install_model", &json!({}), &g, &mut q, &mut p),
        Err(DENIED)
    );
    g.network = true;
    assert_eq!(specs(&g).len(), 5);
    g.modify = false;
    g.remove = false;
    for name in ["update_settings", "remove_model"] {
        assert_eq!(call(name, &json!({}), &g, &mut q, &mut p), Err(DENIED));
    }
}

#[test]
fn identifier_and_confirmation_are_checked_before_any_file_operation() {
    for (key, id) in IDS {
        if matches!(id, Id::Argos | Id::E4b | Id::MoE) {
            assert!(selected(&json!({"id":key}), false).is_err());
            assert!(selected(&json!({"id":key,"agree":false}), false).is_err());
            assert!(selected(&json!({"id":key,"confirm":true}), false).is_err());
            assert_eq!(
                selected(&json!({"id":key,"agree":true}), false),
                Ok((key, id))
            );
        } else {
            assert_eq!(selected(&json!({"id":key}), false), Ok((key, id)));
        }
        assert_eq!(
            selected(&json!({"id":key,"confirm":true}), true),
            Ok((key, id))
        );
    }
    for bad in [
        json!({"id":"../small"}),
        json!({"id":"https://example.invalid"}),
        json!({"id":"small","url":"https://example.invalid"}),
        json!({"id":"small","confirm":false}),
        json!({"id":"small","confirm":true,"path":"elsewhere"}),
    ] {
        assert_eq!(selected(&bad, true), Err(BAD));
        assert_eq!(selected(&bad, false), Err(BAD));
    }
    assert_eq!(selected(&json!({"id":"small"}), true), Err(BAD));
}

#[test]
fn tinyasr_settings_use_one_install_and_reject_explicit_cuda() {
    let mut p = Preferences::default();
    p.speech.engine = "CUDA";
    assert_eq!(
        selected(&json!({"id":"tinyasr"}), false),
        Ok(("tinyasr", Id::TinyAsr))
    );
    for model in ["tinyasr", "tinyasr-fast"] {
        let updated = settings::patch(&p, &json!({"model":model})).unwrap();
        assert_eq!(updated.speech.engine, "CPU");
        assert_eq!(settings::read(&updated).unwrap()["model"], model);
        assert!(settings::patch(&p, &json!({"model":model,"engine":"cuda"})).is_err());
    }
}

#[test]
fn safe_settings_round_trip_preserves_private_fields() {
    let mut p = Preferences::default();
    p.codex.model = "private-model".into();
    p.folders[0] = Some("private-folder".into());
    p.access.file = Some("private-file".into());
    let before = settings::read(&p).unwrap();
    assert_eq!(
        before,
        json!({
            "video_language":"ru","audio_language":"auto","target":"ru","format":"srt",
            "engine":"cpu","model":"small","unit":"phrases","threads":8
        })
    );
    let patch = json!({
        "video_language":"auto","audio_language":"de","target":"en","format":"vtt",
        "engine":"cuda","model":"small-q5_1","unit":"words","threads":16
    });
    let changed = settings::patch(&p, &patch).unwrap();
    assert_eq!(settings::read(&changed).unwrap(), patch);
    assert_eq!(settings::patch(&changed, &before).unwrap(), p);
}

#[test]
fn only_a_valid_persisted_patch_changes_the_active_preferences() {
    let g = Grants {
        settings: true,
        modify: true,
        ..Default::default()
    };
    let mut q = Queue::default();
    let mut p = Preferences::default();
    let patch = json!({"threads":4,"format":"srt"});
    assert!(call("update_settings", &patch, &g, &mut q, &mut p).is_err());
    assert_eq!(p, Preferences::default());
    let temp = tempfile::tempdir().unwrap();
    let (mut q, mut p) = Queue::open(temp.path()).unwrap();
    let before = p.clone();
    for invalid in [
        json!({}),
        json!({"threads":3}),
        json!({"target":"auto"}),
        json!({"format":"txt","folders":[]}),
        json!({"model":"../small"}),
        json!({"access":true}),
        json!({"engine":"unknown"}),
    ] {
        assert_eq!(
            call("update_settings", &invalid, &g, &mut q, &mut p),
            Err(BAD)
        );
        assert_eq!(p, before);
    }
    assert_eq!(
        call("update_settings", &patch, &g, &mut q, &mut p),
        Ok(json!({"updated":true}))
    );
    assert_eq!(p.speech.threads, 4);
    assert_eq!(p.format, crate::document::Format::Srt);
    drop(q);
    assert_eq!(Queue::open(temp.path()).unwrap().1, p);
}

#[test]
fn online_catalog_needs_its_own_consent_and_network() {
    let mut g = Grants {
        models: true,
        network: true,
        ..Default::default()
    };
    let exposes =
        |g: &Grants| specs(g)[0].definition()["inputSchema"]["properties"]["provider"].is_object();
    assert!(!exposes(&g));
    g.catalogs = true;
    assert!(exposes(&g));
    g.network = false;
    assert!(!exposes(&g));
    assert_eq!(
        call(
            "list_models",
            &json!({"provider":"codex"}),
            &g,
            &mut Queue::default(),
            &mut Preferences::default()
        ),
        Err(DENIED)
    );
}
