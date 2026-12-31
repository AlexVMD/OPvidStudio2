//! Synthetic translation tests plus explicit offline model checks.
use super::*;
mod packets;
use opvid2::document::Format;
use std::cell::RefCell;
use tempfile::tempdir;

fn request() -> Request {
    Request {
        resume: true,
        config: Config {
            provider: Default::default(),
            effort: Default::default(),
            shared: false,
            model: "fixture-model".into(),
            style: STYLES[0],
        },
        from: "Английский",
        to: "Русский",
        custom: String::new(),
    }
}

fn data(prompt: &str) -> Value {
    serde_json::from_str(prompt.rsplit_once('\n').unwrap().1).unwrap()
}

#[test]
fn instruction_only_reaches_the_selected_style_across_supported_providers() {
    let instruction = format!("{}\n{}", "я".repeat(1499), "ю".repeat(1500));
    let text = instruction.as_str();
    assert_eq!(text.chars().count(), 3000);
    let mut configs = vec![request().config];
    configs.extend(crate::provider::Service::ALL.map(Config::for_service));
    for kind in [crate::Local::GemmaE4b, crate::Local::Gemma26b] {
        configs.push(kind.config().clone());
    }
    for mut config in configs {
        for style in STYLES {
            config.style = style;
            let snapshot = Snapshot {
                translation: Some(config.clone()),
                speech: None,
                language: "Английский",
                target: "Русский",
                source: "in.txt".into(),
                destination: "out.txt".into(),
                fingerprint: [0; 32],
                format: Format::Text,
                charset: "UTF-8",
            };
            let request = Request::new(&snapshot, text).unwrap();
            assert_eq!(request.custom.is_empty(), style != STYLES[3]);
            for fragment in ["One", "Two"] {
                let prompt = request.prompt(&[fragment.to_owned()], &Context::default());
                assert_eq!(prompt.contains(text), style == STYLES[3]);
            }
        }
    }
}

fn reply(input: &Value, prefix: &str) -> String {
    let items: Vec<_> = input["items"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, item)| {
            assert_eq!(item["id"], json!(i + 1));
            let text = item["text"].as_str().unwrap();
            json!({"id": i + 1, "text": format!("{prefix} {text}")})
        })
        .collect();
    json!({"items":items}).to_string()
}

fn content(doc: &Document) -> String {
    let mut bytes = Vec::new();
    doc.write(doc.format(), &mut bytes).unwrap();
    String::from_utf8(bytes).unwrap()
}

fn lines(n: usize) -> Document {
    Document::parse(
        (1..=n)
            .map(|i| format!("Line {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
        Format::Text,
    )
    .unwrap()
}

#[test]
fn reconnect_resumes_at_missing_block_with_cached_context_and_original_vtt_layout() {
    let root = tempdir().unwrap();
    let req = request();
    let mut source =
        "WEBVTT private-title\r\n\r\nNOTE private-note\r\n\r\nSTYLE\r\n::cue { color: red }\r\n"
            .to_owned();
    for i in 0..81 {
        let start = opvid2::document::time(i * 1000);
        let end = opvid2::document::time(i * 1000 + 950);
        source.push_str(&format!("\r\nprivate-id-{i}\r\n{start} --> {end} align:start\r\n <v private-name><i>Line {}</i></v>\r\n", i+1));
    }
    let doc = Document::parse(source.clone(), Format::Vtt).unwrap();
    let mut attempts = Vec::new();
    let check = |prompt: &str| {
        for secret in [
            "WEBVTT",
            "private-",
            "NOTE",
            "STYLE",
            "::cue",
            "align:start",
            "-->",
            "00:",
            "<v",
            "<i>",
            "</v>",
        ] {
            assert!(!prompt.contains(secret), "prompt contains {secret}");
        }
        data(prompt)
    };
    let first = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |model, prompt| {
            assert_eq!(model, req.config.model);
            let input = check(prompt);
            attempts.push(input["items"][0]["text"].clone());
            if attempts.len() == 2 {
                return Err("Сессия прервана");
            }
            assert_eq!(input["previous_translation_for_context_only"], json!([]));
            Ok(reply(&input, "А"))
        },
    );
    assert!(first.is_err());
    assert_eq!(attempts, [json!("Line 1"), json!("Line 41")]);

    let progress = RefCell::new(Vec::new());
    let resumed = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |i, n| progress.borrow_mut().push((i, n)),
        |_, prompt| {
            let input = check(prompt);
            let first = &input["items"][0]["text"];
            let context = &input["previous_translation_for_context_only"];
            match first.as_str().unwrap() {
                "Line 41" => {
                    assert_eq!(context.as_array().unwrap().len(), 40);
                    assert_eq!(context[0], "А Line 1");
                    assert_eq!(context[39], "А Line 40");
                    assert_eq!(input["next_source_for_context_only"], json!(["Line 81"]));
                }
                "Line 81" => {
                    let tail = context.as_array().unwrap();
                    assert_eq!(
                        &tail[tail.len() - 2..],
                        &[json!("Б Line 79"), json!("Б Line 80")]
                    );
                    assert_eq!(input["next_source_for_context_only"], json!([]));
                }
                _ => panic!("repeated or out of order block: {first}"),
            }
            attempts.push(first.clone());
            Ok(reply(&input, "Б"))
        },
    )
    .unwrap();
    assert_eq!(attempts[2..], [json!("Line 41"), json!("Line 81")]);
    assert_eq!(progress.into_inner(), [(1, 3), (2, 3), (3, 3)]);
    let expected = source
        .replacen("<i>Line ", "<i>А Line ", 40)
        .replace("<i>Line ", "<i>Б Line ");
    assert_eq!(content(&resumed.document), expected);
    assert_eq!(resumed.document.duration_ms(), doc.duration_ms());

    // A save failure must allow retrying the same complete translation offline.
    drop(resumed);
    let recovered = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, _| panic!("already translated"),
    )
    .unwrap();
    assert_eq!(content(&recovered.document), expected);
    let folder = recovered.folder.clone();
    recovered.published();
    assert!(!folder.exists());
}

#[test]
fn source_and_each_request_parameter_isolate_saved_work() {
    let root = tempdir().unwrap();
    let doc = lines(41);
    let edited =
        Document::parse(content(&doc).replace("Line 41", "Last edit"), Format::Text).unwrap();
    let base = request();
    let mut custom = base.clone();
    custom.config.style = STYLES[3];
    custom.custom = "Сохрани названия".into();
    for req in [&base, &custom] {
        let failed = execute(
            root.path(),
            &doc,
            req,
            &Control::default(),
            |_, _| {},
            |_, prompt| {
                let input = data(prompt);
                if input["items"][0]["text"] == "Line 41" {
                    return Err("Сбой второго блока");
                }
                Ok(reply(&input, "Старый"))
            },
        );
        assert!(failed.is_err());
    }
    let mut style = base.clone();
    style.config.style = STYLES[1];
    let mut model = base.clone();
    model.config.model = "other-model".into();
    let mut shared = base.clone();
    shared.config.shared = true;
    let mut api = base.clone();
    api.config.provider =
        crate::provider::Provider::Api(crate::provider::Service::OpenAi, "a".repeat(64));
    custom.custom = "Измени названия".into();
    for (doc, req) in [
        (
            &doc,
            Request {
                from: "Немецкий",
                ..base.clone()
            },
        ),
        (
            &doc,
            Request {
                to: "Испанский",
                ..base.clone()
            },
        ),
        (&doc, model),
        (&doc, shared),
        (&doc, api),
        (&doc, style),
        (&doc, custom),
        (&edited, base),
    ] {
        let mut sent = 0;
        let result = execute(
            root.path(),
            doc,
            &req,
            &Control::default(),
            |_, _| {},
            |model, prompt| {
                assert_eq!(model, req.config.model);
                if req.config.style == STYLES[3] {
                    assert!(prompt.contains(&req.custom));
                }
                assert!(!prompt.contains("Старый"));
                sent += 1;
                Ok(reply(&data(prompt), "Новый"))
            },
        )
        .unwrap();
        assert_eq!(sent, 2);
        assert_eq!(
            content(&result.document),
            content(doc)
                .lines()
                .map(|s| format!("Новый {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

#[test]
fn invalid_responses_never_become_checkpoints() {
    let root = tempdir().unwrap();
    let doc = lines(2);
    let req = request();
    let first = json!({"id":1,"text":"Раз"});
    let second = json!({"id":2,"text":"Два"});
    for bad in [
        json!([second, first]),
        json!([first, first]),
        json!([first]),
        json!([first,second,{"id":3,"text":"лишний"}]),
        json!([first,{"id":"2","text":"Два"}]),
        json!([first,{"id":2,"text":"<v чужой>"}]),
        json!([first,{"id":2,"text":"раз\nдва"}]),
        json!([first,{"id":2,"text":null}]),
    ] {
        let result = execute(
            root.path(),
            &doc,
            &req,
            &Control::default(),
            |_, _| {},
            |_, _| Ok(json!({"items":bad}).to_string()),
        );
        assert!(result.is_err(), "accepted {bad}");
    }
    let fixed = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, _| Ok(json!({"items":[first,second]}).to_string()),
    )
    .unwrap();
    assert_eq!(content(&fixed.document), "Раз\nДва");
}

#[test]
fn cancellation_and_invalid_input_do_not_contact_the_adapter() {
    let root = tempdir().unwrap();
    let doc = lines(41);
    let req = request();
    let never = |request: &Request, token: &Control| {
        assert!(
            execute(
                root.path(),
                &doc,
                request,
                token,
                |_, _| {},
                |_, _| panic!("unexpected request")
            )
            .is_err()
        );
    };
    let cancelled = Control::default();
    assert!(cancelled.cancel());
    never(&req, &cancelled);
    let token = Control::default();
    never(
        &Request {
            to: req.from,
            ..req.clone()
        },
        &token,
    );
    let snapshot = Snapshot {
        speech: None,
        source: root.path().join("input.txt"),
        destination: root.path().join("output.txt"),
        fingerprint: doc.fingerprint(),
        format: Format::Text,
        charset: "Авто",
        language: req.from,
        target: req.to,
        translation: Some(Config {
            style: STYLES[3],
            ..req.config.clone()
        }),
    };
    never(&Request::new(&snapshot, " \t\n ").unwrap(), &token);

    let before_send = Control::default();
    let stopped = execute(
        root.path(),
        &doc,
        &req,
        &before_send,
        |_, _| {
            before_send.cancel();
        },
        |_, _| panic!("cancelled by progress callback before dispatch"),
    );
    assert!(stopped.is_err());

    let mut calls = 0;
    let stopped = execute(
        root.path(),
        &doc,
        &req,
        &token,
        |_, _| {},
        |_, prompt| {
            calls += 1;
            assert!(token.cancel());
            Ok(reply(&data(prompt), "Первый"))
        },
    );
    assert!(stopped.is_err());
    assert_eq!(calls, 1);
}

#[test]
fn broken_middle_checkpoint_invalidates_later_context() {
    let root = tempdir().unwrap();
    let doc = lines(81);
    let req = request();
    let done = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, prompt| Ok(reply(&data(prompt), "Старый")),
    )
    .unwrap();
    fs::write(done.folder.join("1.json"), b"[]").unwrap();
    drop(done);
    let mut sent = Vec::new();
    let interrupted = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, prompt| {
            let input = data(prompt);
            sent.push(input["items"][0]["text"].clone());
            if sent.len() == 2 {
                assert_eq!(
                    input["previous_translation_for_context_only"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .rev()
                        .take(2)
                        .collect::<Vec<_>>(),
                    vec![&json!("Новый Line 80"), &json!("Новый Line 79")]
                );
                return Err("Обрыв после повторной записи среднего блока");
            }
            Ok(reply(&input, "Новый"))
        },
    );
    assert!(interrupted.is_err());
    assert_eq!(sent, [json!("Line 41"), json!("Line 81")]);
    // An old 2.json must not become valid just because 1.json exists again.
    sent.clear();
    let result = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, prompt| {
            let input = data(prompt);
            sent.push(input["items"][0]["text"].clone());
            assert_eq!(
                input["previous_translation_for_context_only"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rev()
                    .take(2)
                    .collect::<Vec<_>>(),
                vec![&json!("Новый Line 80"), &json!("Новый Line 79")]
            );
            Ok(reply(&input, "Финал"))
        },
    )
    .unwrap();
    assert_eq!(sent, [json!("Line 81")]);
    let text = content(&result.document);
    assert!(text.starts_with("Старый Line 1\n"));
    assert!(text.ends_with("Новый Line 80\nФинал Line 81"));
}

#[test]
fn srt_uses_local_ids_and_keeps_original_numbers_times_and_line_breaks() {
    let root = tempdir().unwrap();
    let text = "0099\r\n00:00:02,300 --> 00:00:07,020\r\n<i>Hello</i>\r\nWorld";
    let doc = Document::parse(text.into(), Format::Srt).unwrap();
    let result = execute(
        root.path(),
        &doc,
        &request(),
        &Control::default(),
        |_, _| {},
        |_, prompt| {
            for secret in ["0099", "00:00:", "-->", "<i>"] {
                assert!(!prompt.contains(secret));
            }
            assert_eq!(
                data(prompt)["items"],
                json!([{"id":1,"text":"Hello"},{"id":2,"text":"World"}])
            );
            Ok(json!({"items":[{"id":1,"text":"Привет"},{"id":2,"text":"Мир"}]}).to_string())
        },
    )
    .unwrap();
    assert_eq!(
        content(&result.document),
        text.replace("Hello", "Привет").replace("World", "Мир")
    );
}
#[test]
fn start_over_never_sends_context_from_previous_session() {
    let root = tempdir().unwrap();
    let doc = lines(1);
    let mut req = request();
    let _ = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, p| Ok(reply(&data(p), "Ранее")),
    )
    .unwrap();
    req.resume = false;
    let fresh = execute(
        root.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, p| {
            assert!(!p.contains("Ранее"));
            Ok(reply(&data(p), "Заново"))
        },
    )
    .unwrap();
    assert_eq!(content(&fresh.document), "Заново Line 1");
}

#[test]
fn codex_effort_change_isolates_resume_while_auto_keeps_its_cache() {
    use crate::codex::Effort;
    let root = tempdir().unwrap();
    let doc = lines(1);
    let mut req = request();
    for (level, expected) in [
        (Effort::Auto, 1),
        (Effort::High, 1),
        (Effort::Ultra, 1),
        (Effort::Auto, 0),
        (Effort::High, 0),
    ] {
        req.config.effort = level;
        let mut sent = 0;
        let done = execute(
            root.path(),
            &doc,
            &req,
            &Control::default(),
            |_, _| {},
            |_, prompt| {
                sent += 1;
                Ok(reply(&data(prompt), level.key()))
            },
        )
        .unwrap();
        assert_eq!(sent, expected);
        assert_eq!(content(&done.document), format!("{} Line 1", level.key()));
    }
}

#[test]
fn gateway_and_key_revision_isolate_even_identical_models_and_inputs() {
    use crate::provider::{Provider, Service};
    let root = tempdir().unwrap();
    let doc = lines(101);
    let mut req = request();
    req.config.model = "openai/gpt-4.1".into();
    for (service, id) in [
        (Service::OpenRouter, "a"),
        (Service::Polza, "a"),
        (Service::Polza, "b"),
    ] {
        req.config.provider = Provider::Api(service, id.repeat(64));
        let mut sent = 0;
        let result = execute(
            root.path(),
            &doc,
            &req,
            &Control::default(),
            |_, _| {},
            |_, prompt| {
                let input = data(prompt);
                sent += 1;
                if sent == 1 {
                    assert_eq!(input["items"][0]["text"], "Line 1");
                    assert_eq!(input["previous_translation_for_context_only"], json!([]));
                    Ok(reply(&input, service.label()))
                } else {
                    Err("Синтетическое прерывание второго блока")
                }
            },
        );
        assert!(result.is_err());
        assert_eq!(sent, 2);
    }
    assert_eq!(
        fs::read_dir(root.path().join("translations"))
            .unwrap()
            .count(),
        3
    );
}
#[test]
#[ignore = "Gemma 4 E4B, CUDA и llama.cpp"]
fn native_gemma_e4b() {
    measure_gemma(crate::Local::GemmaE4b)
}
#[test]
#[ignore = "Gemma 4 26B A4B, CUDA и llama.cpp"]
fn native_gemma_26b() {
    measure_gemma(crate::Local::Gemma26b)
}
fn measure_gemma(kind: crate::Local) {
    use std::time::Instant;
    for (from, to, source, train) in [
        (
            "Английский",
            "Русский",
            [
                "Good morning!",
                "The first train arrives at noon.",
                "The window is open.",
            ],
            "поезд",
        ),
        (
            "Русский",
            "Английский",
            [
                "Доброе утро!",
                "Первый поезд прибывает в полдень.",
                "Окно открыто.",
            ],
            "train",
        ),
    ] {
        let req = Request {
            config: kind.config().clone(),
            from,
            to,
            ..request()
        };
        let block = source.map(str::to_owned);
        let prompt = req.prompt(&block, &Context::default());
        let token = Control::default();
        let start = Instant::now();
        let mut server = crate::gemma::Server::start(kind, &token).unwrap();
        let raw = server.translate(&prompt, &token).unwrap();
        let result = answer(&block, &raw).unwrap();
        let first = start.elapsed();
        let warm = Instant::now();
        let repeated = answer(&block, &server.translate(&prompt, &token).unwrap()).unwrap();
        eprintln!(
            "{kind:?} · {from} → {to}: {first:?}, повтор {:?}, {result:?}, {repeated:?}",
            warm.elapsed()
        );
        for translated in [result, repeated] {
            assert!(translated[1].to_lowercase().contains(train));
        }
        token.cancel();
        assert!(server.translate(&prompt, &token).is_err());
    }
}
