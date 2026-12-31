use super::*;
#[test]
fn external_sites_never_prompt_for_youtube_credentials() {
    let yt = Link::parse("https://youtu.be/jNQXAC9IVRw").unwrap();
    let site = Link::parse("https://vimeo.com/1234").unwrap();
    for msg in [
        LOGIN,
        PRIVATE,
        AGE,
        MEMBER,
        CHALLENGE,
        SESSION_EXPIRED,
        PROFILE,
    ] {
        assert_eq!(source_error(&yt, msg), msg);
        assert_eq!(source_error(&site, msg), PUBLIC_ONLY);
        assert!(!needs_account(source_error(&site, msg)));
    }
    assert_eq!(source_error(&site, REGION), REGION);
    assert_eq!(
        diagnostic(b"Unable to download webpage: HTTP Error 404", INVALID),
        UNAVAILABLE
    );
}
fn chrome() -> Access {
    Access {
        mode: MODES[2],
        browser: "Chrome",
        file: None,
    }
}
fn fake(access: &Access) -> Result<Catalog> {
    Catalog::parse(
        Link::parse("https://youtu.be/jNQXAC9IVRw")?,
        access.clone(),
        br#"{"id":"clip","formats":[{"format_id":"v","ext":"mp4"}]}"#,
    )
}
#[test]
fn only_selected_browser_is_requested_and_only_on_youtube() {
    for (youtube, access, expected) in [
        (
            true,
            chrome(),
            vec!["--no-cookies", "--cookies-from-browser", "chrome"],
        ),
        (
            true,
            Access::default(),
            vec!["--no-cookies", "--no-cookies-from-browser"],
        ),
        (
            false,
            chrome(),
            vec!["--no-cookies", "--no-cookies-from-browser"],
        ),
    ] {
        let mut cmd = Command::new("fixture");
        configure_access(&mut cmd, youtube, &access, Path::new(".")).unwrap();
        assert_eq!(
            cmd.get_args()
                .map(|a| a.to_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
}
#[test]
fn studio_public_first_never_touches_a_private_source_for_public_videos() {
    for mode in MODES {
        let mut calls = 0;
        let c = inspect_with(
            true,
            Access {
                mode,
                file: Some("unused".into()),
                ..chrome()
            },
            &Control::default(),
            |a| {
                calls += 1;
                assert_eq!(a, &Access::default());
                fake(a)
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(c.access.mode, MODES[0]);
    }
}

#[test]
fn studio_youtube_only_retries_explicit_permission_failures() {
    for (line, reason) in [
        ("This video is private", PRIVATE),
        ("Join this channel to get access", MEMBER),
        ("This video is available to this channel's members", MEMBER),
        ("Sign in to confirm your age", AGE),
        ("Login required", LOGIN),
        ("Cookies are required", LOGIN),
    ] {
        assert_eq!(diagnostic(line.as_bytes(), INVALID), reason);
        for mode in MODES {
            for youtube in [false, true] {
                let selected = Access {
                    mode,
                    browser: "Edge",
                    file: (mode == MODES[3]).then(|| "fixture".into()),
                };
                let mut calls = vec![];
                let result = inspect_with(youtube, selected.clone(), &Control::default(), |a| {
                    calls.push(a.mode);
                    if a.mode == MODES[0] {
                        return Err(reason);
                    }
                    assert_eq!(a.browser, selected.browser);
                    assert_eq!(a.file, selected.file);
                    fake(a)
                });
                if !youtube || mode == MODES[0] {
                    assert_eq!(result.unwrap_err(), reason);
                    assert_eq!(calls, [MODES[0]]);
                } else {
                    let expected = if mode == MODES[1] { MODES[2] } else { mode };
                    assert_eq!(calls, [MODES[0], expected]);
                    assert_eq!(result.unwrap().access.mode, expected);
                }
            }
        }
    }
}

#[test]
fn protected_source_never_triggers_other_browsers_or_false_success() {
    for (stderr, reason) in [
        (
            "ERROR: could not find chrome cookies database in private",
            MISSING,
        ),
        ("ERROR: Could not copy Chrome cookie database.", LOCKED),
        ("ERROR: Failed to decrypt with DPAPI", PROTECTED),
        ("ERROR: failed to decrypt cookie (AES-GCM)", PROTECTED),
        (
            "WARNING: The provided YouTube account cookies are no longer valid",
            SESSION_EXPIRED,
        ),
    ] {
        assert_eq!(diagnostic(stderr.as_bytes(), INVALID), reason);
        let mut calls = vec![];
        let e = inspect_with(true, chrome(), &Control::default(), |a| {
            calls.push(a.mode);
            assert_eq!(a.browser, "Chrome");
            if a.mode == MODES[0] {
                Err(PRIVATE)
            } else {
                Err(reason)
            }
        })
        .unwrap_err();
        assert_eq!(calls, [MODES[0], MODES[2]]);
        if reason == SESSION_EXPIRED {
            assert_eq!(e, SESSION_EXPIRED);
        } else {
            assert_eq!(e, public_error(reason, LOGIN));
            assert!(e.contains("Без входа"));
        }
    }
}

#[test]
fn other_errors_and_cancellation_do_not_start_extra_attempts() {
    assert_eq!(
        diagnostic(b"Sign in to confirm you're not a bot", LOGIN),
        CHALLENGE
    );
    assert_eq!(diagnostic(b"Not available in your country", LOGIN), REGION);
    for error in [NETWORK, REGION, CHALLENGE, STALE, CANCEL, INVALID] {
        let mut calls = 0;
        let err = inspect_with(true, chrome(), &Control::default(), |_| {
            calls += 1;
            Err(error)
        })
        .unwrap_err();
        assert_eq!(err, error);
        assert_eq!(calls, 1);
    }
    let token = Control::default();
    let err = inspect_with(true, chrome(), &token, |_| {
        assert!(!token.cancelled());
        token.cancel();
        Err(PRIVATE)
    })
    .unwrap_err();
    assert_eq!(err, CANCEL);
}

#[test]
#[ignore = "Публичный ролик YouTube. Тест завершится ошибкой до первого обращения к браузеру."]
fn studio_public_video_with_browser_selected() {
    let token = Control::default();
    let dir = tempfile::tempdir().unwrap();
    let link = Link::parse("https://youtu.be/jNQXAC9IVRw?si=example").unwrap();
    let catalog = inspect_with(true, chrome(), &token, |access| {
        assert_eq!(access, &Access::default());
        inspect(link.clone(), Access::default(), &token)
    })
    .unwrap();
    assert_eq!(catalog.access.mode, MODES[0]);
    let selection = crate::download::Selection::new(std::sync::Arc::new(catalog));
    let request = selection.request().unwrap();
    let path = dir.path().join(request.name());
    request.execute(&path, &token, |_| {}, |_| Ok(())).unwrap();
    assert!(path.metadata().unwrap().len() > 10000);
    let file = crate::source::open(path).unwrap();
    let info = crate::speech::inspect(&file, &token).unwrap();
    assert_eq!(info.kind, crate::source::Kind::Video);
    assert!(!info.tracks.is_empty());
}
