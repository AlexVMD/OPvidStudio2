use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread::{self, JoinHandle},
};

const KEY: &str = "unit-test-only-1234567890";

fn mock(
    reply: impl FnOnce(&mut TcpStream) + Send + 'static,
) -> (Client, JoinHandle<(String, Value)>) {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = server.local_addr().unwrap().port();
    let client = Client::local(Service::OpenAi, Secret::new(KEY.into()), port).unwrap();
    let worker = thread::spawn(move || serve(server, reply));
    (client, worker)
}
fn serve(server: TcpListener, reply: impl FnOnce(&mut TcpStream)) -> (String, Value) {
    let (mut socket, _) = server.accept().unwrap();
    drop(server);
    {
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut path = String::new();
        reader.read_line(&mut path).unwrap();
        let mut authorized = false;
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            if name.eq_ignore_ascii_case("authorization") {
                assert!(!authorized);
                assert_eq!(value.trim(), format!("Bearer {KEY}"));
                authorized = true;
            }
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
        }
        assert_eq!(authorized, !path.starts_with("GET /api/v1/models"));
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes).unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        reply(&mut socket);
        (path.trim().to_owned(), body)
    }
}

fn response(status: u16, body: Value) -> (Client, JoinHandle<(String, Value)>) {
    mock(json_reply(status, body))
}
fn json_reply(status: u16, body: Value) -> impl FnOnce(&mut TcpStream) + Send + 'static {
    move |socket| {
        let body = body.to_string();
        let redirect = if status == 307 {
            format!(
                "Location: http://{}/other\r\n",
                socket.local_addr().unwrap()
            )
        } else {
            String::new()
        };
        write!(socket, "HTTP/1.1 {status} Test\r\n{redirect}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    }
}

#[test]
fn catalog_only_returns_distinct_text_models() {
    let ids = [
        "gpt-5.4-mini",
        "gpt-4o",
        "gpt-4.1-mini-2025-04-14",
        "gpt-5.4-mini",
        "gpt-4o-audio-preview",
        "gpt-4o-realtime-preview",
        "gpt-4o-mini-tts",
        "gpt-5-search-api",
        "gpt-5.3-codex",
        "gpt-5//other",
        "gpt-image-1",
        "text-embedding-3-small",
        "gpt-4",
    ];
    let data = ids.map(|id| json!({"id":id}));
    let (client, worker) = response(200, json!({"data":data}));
    assert_eq!(
        client.models(&Control::default()).unwrap(),
        ["gpt-4.1-mini-2025-04-14", "gpt-4o", "gpt-5.4-mini"]
    );
    let (path, body) = worker.join().unwrap();
    assert_eq!(path, "GET /v1/models HTTP/1.1");
    assert!(body.is_null());
}

#[test]
fn named_text_models_also_accept_date_snapshots() {
    for model in [
        "gpt-6.2-sol",
        "gpt-6.1-terra",
        "gpt-6-luna",
        "gpt-6.3-astra",
        "gpt-5.6-sol",
    ] {
        assert!(supported(Service::OpenAi, model));
        assert!(supported(Service::OpenAi, &format!("{model}-2026-12-01")));
        assert!(!supported(Service::OpenAi, &format!("{model}-audio")));
        assert!(supported(
            Service::OpenAi,
            &format!("{model}-2026-12-01-extra")
        ));
    }
}

#[test]
fn new_ids_are_candidates_for_manual_verification_without_family_prefixes() {
    for service in [Service::OpenAi, Service::DeepSeek] {
        let data = json!({"data":[
            {"id":"neworg/next-gen:v3"},
            {"id":"o4-mini"},
            {"id":"future-72b","type":"language_model"},
            {"id":"media-only","output_modalities":["video"]},
            {"id":"bad-id?"},
        ]});
        let (client, worker) = candidate(service, data);
        assert_eq!(
            client.models(&Control::default()).unwrap(),
            ["future-72b", "neworg/next-gen:v3", "o4-mini"]
        );
        assert!(worker.join().unwrap().0.starts_with("GET "));
    }
    assert!(supported(Service::OpenAi, "ft:gpt-4o:company::abc123"));
    assert!(supported(
        Service::OpenRouter,
        "~deepseek/deepseek-flash-latest:tee"
    ));
    assert!(supported(Service::OpenRouter, "vendor/chat:free"));
    for service in Service::ALL {
        for model in [
            "openrouter/auto",
            "openrouter/free",
            "openrouter/auto-code",
            "openrouter/fusion",
            "typesafe/jev-router",
            "perplexity/sonar-pro",
            "vendor/model:online",
            "vendor/model:batch",
            "gpt-5-search-api",
            "auto",
            "dall-e-3",
            "whisper-1",
            "omni-moderation-latest",
            "vendor/embed-v2",
        ] {
            assert!(!supported(service, model), "{service:?} {model}");
        }
    }
}

#[test]
fn older_chat_models_with_json_mode_can_be_probed_without_strict_schema() {
    let (client, worker) = response(
        200,
        json!({"choices":[{"finish_reason":"stop","message":{"content":"{}"}}]}),
    );
    client
        .translate("gpt-4o-2024-05-13", "Hello", &Control::default())
        .unwrap();
    assert_eq!(
        worker.join().unwrap().1["response_format"],
        json!({"type":"json_object"})
    );
}

#[test]
fn translation_uses_strict_schema_and_model_specific_temperature() {
    for model in ["gpt-4.1-mini", "gpt-4o", "gpt-5.4"] {
        let content = json!({"items":[{"id":1,"text":"Доброе утро"}]}).to_string();
        let (client, worker) = response(
            200,
            json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}]}),
        );
        let prompt = "Translate 'Good morning' into Russian";
        assert_eq!(
            client
                .translate(model, prompt, &Control::default())
                .unwrap(),
            content
        );
        let (path, body) = worker.join().unwrap();
        assert_eq!(path, "POST /v1/chat/completions HTTP/1.1");
        assert_eq!(body["model"], model);
        assert_eq!(body["store"], false);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1], json!({"role":"user","content":prompt}));
        assert_eq!(body["response_format"]["type"], "json_schema");
        let schema = &body["response_format"]["json_schema"];
        assert_eq!(schema["strict"], true);
        assert_eq!(schema["schema"], crate::translate::schema());
        if model == "gpt-5.4" {
            assert!(body.get("temperature").is_none());
        } else {
            assert_eq!(body["temperature"], 0.2);
        }
    }
}

#[test]
fn redirects_and_api_errors_are_reported_without_server_data() {
    for (code, hint) in [
        (307, "перенаправление"),
        (401, "API-ключ"),
        (402, "баланс"),
        (403, "запретил"),
        (404, "не нашёл"),
        (429, "квота"),
        (500, "недоступен"),
        (504, TIMEOUT),
        (400, "отклонил"),
    ] {
        let (client, worker) = response(code, json!({"error":{"message":KEY}}));
        let error = client
            .translate("gpt-4o", "hello", &Control::default())
            .unwrap_err();
        assert!(error.contains(hint));
        assert!(!error.contains(KEY));
        worker.join().unwrap();
    }
}

#[test]
fn refusals_and_incomplete_results_never_return_partial_text() {
    for (choice, error) in [
        (
            json!({"message":{"refusal":KEY},"finish_reason":"stop"}),
            REFUSED,
        ),
        (
            json!({"message":{"content":KEY},"finish_reason":"content_filter"}),
            REFUSED,
        ),
        (
            json!({"message":{"content":KEY},"finish_reason":"length"}),
            INVALID,
        ),
        (json!({"message":{},"finish_reason":"stop"}), INVALID),
    ] {
        let (client, worker) = response(200, json!({"choices":[choice]}));
        assert_eq!(
            client.translate("gpt-5", "hello", &Control::default()),
            Err(error)
        );
        worker.join().unwrap();
    }
}

#[test]
fn response_limit_applies_with_or_without_content_length() {
    for chunked in [false, true] {
        let (client, worker) = mock(move |socket| {
            let size = LIMIT + 1;
            if chunked {
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{size:x}\r\n"
                )
                .unwrap();
                socket.write_all(&vec![b'x'; size]).unwrap();
                let _ = socket.write_all(b"\r\n0\r\n\r\n");
            } else {
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").unwrap();
            }
        });
        assert_eq!(
            client.translate("gpt-4o", "Hello", &Control::default()),
            Err(LARGE)
        );
        worker.join().unwrap();
    }
    let (client, worker) = response(
        200,
        json!({"data":[{"id":"o3","description":"x".repeat(LIMIT)}]}),
    );
    assert_eq!(client.models(&Control::default()).unwrap(), ["o3"]);
    worker.join().unwrap();
    let (client, worker) = mock(|socket| {
        let size = CATALOG_LIMIT + 1;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").unwrap();
    });
    assert_eq!(client.models(&Control::default()), Err(LARGE));
    worker.join().unwrap();
}

#[test]
fn cancellation_interrupts_a_stalled_request_and_deadline_is_enforced() {
    let token = Arc::new(Control::default());
    let signal = token.clone();
    let (release, hold) = std::sync::mpsc::channel();
    let (client, worker) = mock(move |_| {
        assert!(signal.cancel());
        // No server response until the client returns from cancellation.
        hold.recv_timeout(Duration::from_secs(3)).unwrap();
    });
    assert_eq!(client.models(&token), Err(CANCELLED));
    release.send(()).unwrap();
    worker.join().unwrap();
    assert_eq!(
        client.wait::<()>(
            &Control::default(),
            Duration::from_millis(5),
            std::future::pending()
        ),
        Err(TIMEOUT)
    );
}

#[test]
fn invalid_models_and_precancelled_requests_do_not_connect() {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let client = Client::local(
        Service::OpenAi,
        Secret::new(KEY.into()),
        server.local_addr().unwrap().port(),
    )
    .unwrap();
    let token = Control::default();
    assert_eq!(
        client.translate("gpt-4o-transcribe", "hello", &token),
        Err(MODEL)
    );
    assert!(token.cancel());
    assert_eq!(client.models(&token), Err(CANCELLED));
    assert_eq!(
        server.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[cfg(windows)]
#[cfg(feature = "desktop")]
mod pipeline;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};
// The override exists only in this test executable and only for one temporary profile.
static ENDPOINTS: LazyLock<Mutex<HashMap<PathBuf, u16>>> = LazyLock::new(Default::default);
pub(super) fn endpoint(root: &Path) -> Option<u16> {
    ENDPOINTS.lock().unwrap().remove(root)
}
#[test]
#[ignore = "Проверка HTTPS и отказа API на заведомо вымышленном ключе. Не получает пользовательские данные."]
fn live_openai_rejects_synthetic_key() {
    let client = Client::new(Service::OpenAi, Secret::new(KEY.into())).unwrap();
    let err = client.models(&Control::default()).unwrap_err();
    assert!(err.contains("не принял API-ключ"), "{err}");
    assert!(!err.contains(KEY));
}

fn candidate(service: Service, body: Value) -> (Client, JoinHandle<(String, Value)>) {
    let root = tempfile::tempdir().unwrap();
    let (mock, worker) = response(200, body);
    ENDPOINTS
        .lock()
        .unwrap()
        .insert(root.path().to_owned(), mock.port.unwrap());
    let client = Client::candidate(root.path(), service, Secret::new(KEY.into())).unwrap();
    (client, worker)
}

#[test]
fn fixed_hosts_and_catalog_paths_are_paired_with_the_selected_service() {
    for (service, base, route, id, capability) in [
        (
            Service::OpenRouter,
            "https://openrouter.ai/api/v1",
            "/api/v1/models",
            "openai/gpt-4.1",
            "structured_outputs",
        ),
        (
            Service::Polza,
            "https://polza.ai/api/v1",
            "/api/v1/models/catalog?type=chat&outputModalities=text&page=1&limit=100",
            "openai/gpt-4o",
            "response_format",
        ),
        (
            Service::DeepSeek,
            "https://api.deepseek.com",
            "/models",
            "deepseek-flash",
            "",
        ),
    ] {
        let live = Client::new(service, Secret::new(KEY.into())).unwrap();
        assert_eq!(live.base(), base);
        let data = json!({"data":[
            {"id":id,"architecture":{"input_modalities":["image","text"],"output_modalities":["text"]},"supported_parameters":[capability]},
            {"id":"deepseek-video","type":"chat"},
            {"id":"deepseek-test","architecture":{"output_modalities":["image"]}},
            {"id":"deepseek-test2","input_modalities":["audio"],"output_modalities":["text"]},
            {"id":"deepseek-test3","type":"embedding"},
            {"id":"https://wrong.test/model"},
        ], "meta":{"page":1,"totalPages":1}});
        let (client, worker) = candidate(service, data);
        assert_eq!(client.models(&Control::default()).unwrap(), [id]);
        let (path, body) = worker.join().unwrap();
        assert_eq!(path, format!("GET {route} HTTP/1.1"));
        assert!(body.is_null());
    }
}

#[test]
fn polza_collects_multiple_pages_without_authorization_or_duplicates() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = Client::local(Service::Polza, Secret::new(KEY.into()), port).unwrap();
    let worker = thread::spawn(move || {
        for page in 1..=2 {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut lines = BufReader::new(&mut socket).lines();
            let request = lines.next().unwrap().unwrap();
            assert!(request.contains(&format!("page={page}&limit=100")));
            for line in lines {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                assert!(!line.to_ascii_lowercase().starts_with("authorization:"));
            }
            let body = json!({
                "data":[{"id":"openai/gpt-4o"},{"id":format!("vendor/chat-{page}")}],
                "meta":{"page":page,"totalPages":2}
            })
            .to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    assert_eq!(
        client.models(&Control::default()).unwrap(),
        ["openai/gpt-4o", "vendor/chat-1", "vendor/chat-2"]
    );
    worker.join().unwrap();
}

#[test]
fn gateway_catalogs_skip_incompatible_models_and_reject_unbounded_pagination() {
    for service in [Service::Polza, Service::OpenRouter] {
        let (client, worker) = candidate(
            service,
            json!({"data":[{"id":"openai/gpt-4o","supported_parameters":["tools"]}]}),
        );
        assert!(client.models(&Control::default()).is_err());
        worker.join().unwrap();
    }
    let (client, worker) = candidate(
        Service::Polza,
        json!({"data":[{"id":"openai/gpt-4o"}],"meta":{"totalPages":999}}),
    );
    assert!(
        client
            .models(&Control::default())
            .unwrap_err()
            .contains("нумерацию")
    );
    worker.join().unwrap();
}

#[test]
fn public_catalog_modes_survive_reopening_without_crossing_services_or_probing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "vendor/future:free";
    let register = |data| {
        let (client, worker) = response(200, data);
        ENDPOINTS
            .lock()
            .unwrap()
            .insert(root.to_owned(), client.port.unwrap());
        worker
    };
    for (service, capability) in [
        (Service::OpenRouter, "response_format"),
        (Service::Polza, "structured_outputs"),
    ] {
        let worker = register(json!({"data":[
            {"id":id,"name":"NOT_IN_CACHE","supported_parameters":[capability]},
            {"id":"openrouter/free","supported_parameters":[capability]},
            {"id":"vendor/not-json","supported_parameters":["tools"]},
        ]}));
        assert_eq!(
            Client::public_models(root, service, &Control::default()).unwrap(),
            [id]
        );
        assert!(worker.join().unwrap().0.starts_with("GET "));
        let cached = std::fs::read_to_string(formats_path(root, service)).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&cached).unwrap(),
            json!({(id):service==Service::Polza})
        );
    }
    for (service, format) in [
        (Service::OpenRouter, "json_object"),
        (Service::Polza, "json_schema"),
    ] {
        let worker =
            register(json!({"choices":[{"finish_reason":"stop","message":{"content":"{}"}}]}));
        let client = Client::candidate(root, service, Secret::new(KEY.into())).unwrap();
        client.translate(id, "Hello", &Control::default()).unwrap();
        let (path, body) = worker.join().unwrap();
        assert_eq!(path, "POST /api/v1/chat/completions HTTP/1.1");
        assert_eq!(body["response_format"]["type"], format);
    }
}

#[test]
fn forged_format_files_cannot_supply_urls_models_or_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let path = formats_path(dir.path(), Service::OpenRouter);
    for forged in [
        json!({"vendor/model":{"endpoint":"https://invalid.test","text":"override"}}),
        json!({"vendor/model":false,"openrouter/auto":true}),
        json!({"vendor/model":false,"https://invalid.test":true}),
    ] {
        std::fs::write(&path, forged.to_string()).unwrap();
        assert!(load_formats(dir.path(), Service::OpenRouter).is_empty());
    }
}

#[test]
fn translations_use_provider_specific_routes_and_json_contracts() {
    for service in [Service::Polza, Service::OpenRouter, Service::DeepSeek] {
        let id = service.defaults()[0];
        let content = json!({"items":[{"id":1,"text":"Привет"}]}).to_string();
        let (client, worker) = candidate(
            service,
            json!({"choices":[{"finish_reason":"stop","message":{"content":content}}]}),
        );
        assert_eq!(
            client.translate(id, "Hello", &Control::default()).unwrap(),
            content
        );
        let (path, body) = worker.join().unwrap();
        assert_eq!(body["model"], id);
        assert!(!body.to_string().contains(KEY));
        let system = body["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("JSON") && system.contains(r#""items""#));
        assert!(body.get("store").is_none());
        if service == Service::DeepSeek {
            assert_eq!(path, "POST /chat/completions HTTP/1.1");
            assert_eq!(body["thinking"]["type"], "disabled");
            assert!(body.get("provider").is_none());
        } else {
            assert_eq!(path, "POST /api/v1/chat/completions HTTP/1.1");
            assert_eq!(body["provider"]["allow_fallbacks"], false);
        }
        if service == Service::OpenRouter {
            assert_eq!(body["provider"]["require_parameters"], true);
            assert_eq!(
                body["response_format"]["json_schema"]["schema"],
                crate::translate::schema()
            );
            assert_eq!(body["response_format"]["json_schema"]["strict"], true);
        } else {
            assert_eq!(body["response_format"], json!({"type":"json_object"}));
        }
    }
}

#[test]
fn embedded_api_errors_take_precedence_over_any_assistant_text() {
    let (client, worker) = candidate(
        Service::OpenRouter,
        json!({
            "error":{"code":402,"message":KEY},
            "choices":[{"finish_reason":"stop","message":{"content":KEY}}]
        }),
    );
    let error = client
        .translate("openai/gpt-4.1", "hello", &Control::default())
        .unwrap_err();
    assert!(error.contains("баланс") && !error.contains(KEY));
    worker.join().unwrap();
}

fn public_catalog(service: Service) {
    let client = Client::build(service, None, reqwest::Client::builder().https_only(true)).unwrap();
    let models = client.models(&Control::default()).unwrap();
    assert!(!models.is_empty());
    assert!(models.iter().all(|id| supported(service, id)));
    eprintln!("{} — {} моделей", service.label(), models.len());
}

#[test]
#[ignore = "Открытый каталог OpenRouter по HTTPS без авторизации"]
fn live_openrouter_public_catalog() {
    public_catalog(Service::OpenRouter);
}

#[test]
#[ignore = "Открытый каталог Polza по HTTPS без авторизации"]
fn live_polza_public_catalog() {
    public_catalog(Service::Polza);
}

#[test]
#[ignore = "Проверка отказа DeepSeek с синтетическим ключом без отправки текста"]
fn live_deepseek_rejects_synthetic_key() {
    let client = Client::new(Service::DeepSeek, Secret::new(KEY.into())).unwrap();
    let error = client.models(&Control::default()).unwrap_err();
    assert!(error.contains("не принял API-ключ"), "{error}");
    assert!(!error.contains(KEY));
}
