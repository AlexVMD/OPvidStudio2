//! Exercise the actual line-oriented transport, including flushes before EOF.
use opvid2::{
    engine::Queue,
    mcp::{Grants, Permissions},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

const SECRET: &str = "opvid-test-private-483192";
const VERSION: &str = "2025-11-25";
const TIMEOUT: Duration = Duration::from_secs(20);

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Client {
    send: Sender<String>,
    recv: Receiver<String>,
    next: Cell<u32>,
}

impl Client {
    fn exchange(&self, line: String) -> Value {
        self.send.send(line).unwrap();
        let deadline = Instant::now() + TIMEOUT;
        loop {
            assert!(Instant::now() < deadline, "MCP reply timeout");
            let raw = self
                .recv
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            assert!(!raw.contains(SECRET));
            let reply: Value = serde_json::from_str(&raw).unwrap();
            assert!(!reply.to_string().contains(SECRET));
            assert_eq!(reply["jsonrpc"], "2.0");
            if reply.get("id").is_some()
                || !matches!(
                    reply["method"].as_str(),
                    Some(
                        "notifications/tools/list_changed"
                            | "notifications/resources/list_changed"
                            | "notifications/progress"
                    )
                )
            {
                return reply;
            }
        }
    }
    fn request(&self, id: u32, method: &str, params: Value) -> Value {
        let reply = self
            .exchange(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string());
        assert_eq!(reply["id"], id);
        assert_ne!(reply.get("result").is_some(), reply.get("error").is_some());
        reply
    }
    fn call(&self, id: u32, name: &str, arguments: Value) -> Value {
        self.request(id, "tools/call", json!({"name":name,"arguments":arguments}))
    }
    fn next_id(&self) -> u32 {
        self.next.replace(self.next.get() + 1)
    }
    fn invoke(&self, name: &str, args: Value) -> Value {
        let reply = self.call(self.next_id(), name, args);
        let result = &reply["result"];
        assert_eq!(result["isError"], false, "{name}: {reply}");
        let text: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(result["structuredContent"], text);
        text
    }
    fn resource(&self, uri: &str) -> Value {
        self.request(self.next_id(), "resources/read", json!({"uri":uri}))
    }
    fn resources(&self) -> Value {
        let reply = self.request(self.next_id(), "resources/list", json!({}));
        let items = &reply["result"]["resources"];
        assert!(items.is_array());
        items.clone()
    }
    fn wait(&self, job_id: i64, expected: &str) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            assert!(Instant::now() < deadline, "MCP job {job_id} timeout");
            let job = self.invoke("wait_job", json!({"job_id":job_id,"timeout_ms":2000}));
            assert_eq!(export_id(&job), job_id);
            if !matches!(job["status"].as_str(), Some("queued" | "running")) {
                assert_eq!(job["status"], expected, "{job}");
                if expected == "done" {
                    assert_eq!(job["progress"], 100);
                }
                return job;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    fn tools(&self, id: u32, expected: &[&str]) {
        let reply = self.request(id, "tools/list", json!({}));
        let tools = reply["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), expected.len());
        for name in expected {
            let tool = tools.iter().find(|t| t["name"] == *name).unwrap();
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object");
            assert_eq!(schema["additionalProperties"], false);
            assert!(
                schema
                    .get("properties")
                    .is_none_or(|v| v.as_object().is_some_and(|o| o.is_empty()))
            );
            assert!(
                schema
                    .get("required")
                    .is_none_or(|v| v.as_array().is_some_and(|a| a.is_empty()))
            );
            assert_eq!(tool["outputSchema"]["type"], "object");
        }
    }
}

fn export_id(job: &Value) -> i64 {
    let id = job["job_id"].as_i64().unwrap();
    assert!(id > 0);
    assert_eq!(job["operation"], "export");
    assert!(job["progress"].as_u64().is_some_and(|v| v <= 100));
    assert!(job["stage"].is_string());
    assert!(matches!(
        job["status"].as_str(),
        Some("queued" | "running" | "done" | "failed" | "cancelled" | "interrupted")
    ));
    id
}

// The worker reports its terminal state just before releasing profile.lock.
fn released_queue(root: &Path) -> Queue {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match Queue::open(root) {
            Ok((q, _)) => return q,
            Err(e) => assert!(Instant::now() < deadline, "{e}"),
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn session(test: impl FnOnce(&Client, &Path)) {
    active_session(|client, root| {
        test(client, root);
        assert!(!root.join("profile.sqlite3").exists());
    });
}

fn active_session(test: impl FnOnce(&Client, &Path)) {
    let temp = tempfile::tempdir().unwrap();
    connect(temp.path(), |client| test(client, temp.path()));
}

fn connect(root: &Path, test: impl FnOnce(&Client)) {
    process(root, |client| {
        let init = client.request(
            1,
            "initialize",
            json!({
                "protocolVersion":VERSION,"capabilities":{},
                "clientInfo":{"name":"opvid-test","version":"1.0"}
            }),
        );
        assert_eq!(init["result"]["protocolVersion"], VERSION);
        client
            .send
            .send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string())
            .unwrap();
        assert_eq!(client.request(2, "ping", json!({}))["result"], json!({}));
        test(client);
    });
}

fn process(root: &Path, test: impl FnOnce(&Client)) {
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_opvid2-mcp"))
            .env("OPVID2_PROFILE_DIR", root)
            .env("LOCALAPPDATA", root)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut input = server.0.stdin.take().unwrap();
    let output = server.0.stdout.take().unwrap();
    let mut errors = server.0.stderr.take().unwrap();
    let (send, requests) = mpsc::channel::<String>();
    let (responses, recv) = mpsc::channel();
    // A full stdin pipe must not block the timeout on oversized messages.
    let writer = thread::spawn(move || {
        for line in requests {
            writeln!(input, "{line}").unwrap();
            input.flush().unwrap();
        }
    });
    let reader = thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            if responses.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    let stderr = thread::spawn(move || {
        let mut bytes = Vec::new();
        errors.read_to_end(&mut bytes).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains(SECRET));
    });
    let client = Client {
        send,
        recv,
        next: Cell::new(100),
    };
    test(&client);
    drop(client.send);
    let deadline = Instant::now() + TIMEOUT;
    while server.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "MCP did not exit on EOF");
        thread::sleep(Duration::from_millis(10));
    }
    assert!(server.0.wait().unwrap().success());
    for handle in [writer, reader, stderr] {
        while !handle.is_finished() {
            assert!(Instant::now() < deadline, "MCP pipe still open after EOF");
            thread::sleep(Duration::from_millis(10));
        }
        handle.join().unwrap();
    }
    assert!(matches!(
        client.recv.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn permissions_are_checked_on_every_call() {
    session(|client, root| {
        client.tools(3, &[]);
        assert!(client.call(4, "capabilities", json!({}))["error"].is_object());
        let save = |enabled, diagnostics| {
            Permissions {
                enabled,
                diagnostics,
                ..Default::default()
            }
            .save(root)
            .unwrap();
            assert!(root.join("mcp.json").is_file());
        };
        save(true, false);
        client.tools(5, &["capabilities", "check_access"]);
        assert!(client.call(6, "check_components", json!({}))["error"].is_object());
        let bad = client.call(7, "capabilities", json!({"unknown":SECRET}));
        assert!(bad["error"].is_object() || bad["result"]["isError"] == true);
        save(true, true);
        let names = ["capabilities", "check_access", "check_components"];
        client.tools(8, &names);
        for (id, name) in (9..).zip(names) {
            let reply = client.call(id, name, json!({}));
            let result = &reply["result"];
            assert_ne!(result["isError"], true);
            assert!(result["structuredContent"].is_object());
            let content = &result["content"][0];
            assert_eq!(content["type"], "text");
            let value: Value = serde_json::from_str(content["text"].as_str().unwrap()).unwrap();
            assert_eq!(value, result["structuredContent"]);
        }
        save(true, false);
        assert!(client.call(12, "check_components", json!({}))["error"].is_object());
        save(false, false);
        assert!(client.call(13, "check_access", json!({}))["error"].is_object());
        client.tools(14, &[]);
    });
}

#[test]
fn dotnet_utf8_preamble_is_accepted_only_at_the_start_of_stdio() {
    let profile = tempfile::tempdir().unwrap();
    process(profile.path(), |client| {
        let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping","params":{}});
        let frame = format!("\u{feff}{ping}");
        assert_eq!(client.exchange(frame.clone())["result"], json!({}));
        assert_eq!(client.exchange(frame)["error"]["code"], -32700);
        assert_eq!(client.request(2, "ping", json!({}))["result"], json!({}));
    });
}

#[test]
fn bad_frames_produce_one_error_each_and_do_not_desynchronize_stdio() {
    session(|client, _| {
        // The frame is otherwise valid. A server without a size limit would answer ping.
        let ping = json!({"jsonrpc":"2.0","id":99,"method":"ping","params":{}});
        let oversized = format!("{ping}{}", " ".repeat(1024 * 1024));
        for (id, line) in [(3, format!("invalid {SECRET}")), (4, oversized)] {
            assert!(client.exchange(line)["error"].is_object());
            assert_eq!(client.request(id, "ping", json!({}))["result"], json!({}));
        }
    });
}

#[test]
fn stateless_discovery_requires_fresh_metadata_and_private_cache_hints() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    process(root, |client| {
        let params = |version: &str| {
            json!({"_meta":{
                "io.modelcontextprotocol/protocolVersion":version,
                "io.modelcontextprotocol/clientCapabilities":{}
            }})
        };
        let version = "2026-07-28";
        let unknown = client.request(1, "server/discover", params("2099-01-01"));
        assert_eq!(unknown["error"]["code"], -32022);
        assert_eq!(unknown["error"]["data"]["supported"], json!([version]));
        let discover = client.request(2, "server/discover", params(version));
        assert_eq!(discover["result"]["supportedVersions"], json!([version]));
        assert_eq!(
            discover["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
            "opvid2-mcp"
        );
        let list = client.request(3, "tools/list", params(version));
        for response in [&discover, &list] {
            assert_eq!(response["result"]["resultType"], "complete");
            assert_eq!(response["result"]["ttlMs"], 0);
            assert_eq!(response["result"]["cacheScope"], "private");
        }
        assert_eq!(list["result"]["tools"], json!([]));
        assert_eq!(
            client.request(4, "tools/list", json!({}))["error"]["code"],
            -32602
        );
        Permissions {
            enabled: true,
            diagnostics: false,
            ..Default::default()
        }
        .save(root)
        .unwrap();
        let mut call = params(version);
        call["name"] = json!("check_access");
        let answer = client.exchange(
            json!({"jsonrpc":"2.0","id":"доступ","method":"tools/call","params":call}).to_string(),
        );
        assert_eq!(answer["id"], "доступ");
        assert_eq!(
            answer["result"]["structuredContent"],
            json!({
                "tools":["capabilities","check_access"], "files":false,"network":false,
                "paidRequests":false,"modifyProfile":false
            })
        );
        std::fs::write(root.join("mcp.json"), b"{").unwrap();
        assert!(client.request(5, "tools/call", call)["error"].is_object());
    });
}

#[test]
fn discovery_never_grants_profile_or_media_access() {
    session(|client, root| {
        Permissions {
            enabled: true,
            diagnostics: true,
            ..Default::default()
        }
        .save(root)
        .unwrap();
        let policy = root.join("mcp.json");
        let original = std::fs::read(&policy).unwrap();
        for (index, name) in [
            "update_settings",
            "install_model",
            "download",
            "translate",
            "inspect_source",
            "run_pipeline",
            "list_jobs",
            "job_status",
            "wait_job",
            "cancel_job",
            "resume_job",
            "list_artifacts",
        ]
        .iter()
        .enumerate()
        {
            let reply = client.call(
                index as u32 + 3,
                name,
                json!({"text":SECRET,"path":SECRET,"enabled":true}),
            );
            assert_eq!(reply["error"]["code"], -32602);
        }
        assert_eq!(std::fs::read(policy).unwrap(), original);
        assert!(!root.join("profile.lock").exists());
    });
}

#[test]
fn one_policy_drives_discovery_validation_and_saved_settings() {
    active_session(|client, root| {
        let directory = tempfile::tempdir().unwrap();
        let mut p = Permissions {
            enabled: true,
            diagnostics: true,
            grants: Grants {
                folder: Some(directory.path().to_path_buf()),
                inspect: true,
                export: true,
                translate: true,
                convert: true,
                transcribe: true,
                download: true,
                network: true,
                settings: true,
                modify: true,
                models: true,
                install: true,
                remove: true,
                ..Default::default()
            },
        };
        p.save(root).unwrap();
        let reply = client.request(3, "tools/list", json!({}));
        let tools = reply["result"]["tools"].as_array().unwrap();
        let expected = client.call(4, "check_access", json!({}));
        let names = tools.iter().map(|t| &t["name"]).collect::<Vec<_>>();
        assert_eq!(names.len(), 21);
        for name in [
            "list_jobs",
            "job_status",
            "wait_job",
            "cancel_job",
            "resume_job",
            "list_artifacts",
        ] {
            assert!(tools.iter().any(|tool| tool["name"] == name), "{name}");
        }
        for name in [
            "download",
            "convert",
            "transcribe",
            "translate",
            "export",
            "run_pipeline",
            "install_model",
        ] {
            let tool = tools.iter().find(|t| t["name"] == name).unwrap();
            let input = &tool["inputSchema"];
            assert_eq!(
                input["properties"]["idempotency_key"]["type"], "string",
                "{name}"
            );
            assert!(
                input["required"]
                    .as_array()
                    .is_none_or(|fields| fields.iter().all(|key| key != "idempotency_key"))
            );
            let output = &tool["outputSchema"]["properties"];
            for field in ["job_id", "operation", "status", "progress", "stage"] {
                assert!(output[field].is_object(), "{name} omits {field}");
            }
        }
        assert_eq!(
            json!(names),
            expected["result"]["structuredContent"]["tools"]
        );
        for (i,(name,params)) in [
            ("download",json!({"url":"https://localhost/clip","output":"a.mp4","cookies":SECRET})),
            ("translate",json!({"input":"a.txt","output":"b.txt","target":"ru","language":"en","cloud":true})),
            ("remove_model",json!({"id":"silero","confirm":false})),
            ("install_model",json!({"id":SECRET})),
            ("update_settings",json!({"access":SECRET})),
            ("update_settings",json!({"threads":3})),
            ("wait_job",json!({"job_id":1,"timeout_ms":10001})),
            ("export",json!({"input":"a.txt","output":"b.txt","idempotency_key":true})),
            ("job_status",json!({})),
        ].into_iter().enumerate(){
            assert_eq!(client.call(30+i as u32,name,params)["result"]["isError"],true);
        }
        assert!(!root.join("profile.sqlite3").exists());
        let changed = client.call(11, "update_settings", json!({"threads":4,"format":"vtt"}));
        assert_eq!(
            changed["result"]["structuredContent"],
            json!({"updated":true})
        );
        p.grants.modify = false;
        p.grants.network = false;
        p.save(root).unwrap();
        for (i, name) in ["update_settings", "download", "install_model"]
            .iter()
            .enumerate()
        {
            assert!(client.call(12 + i as u32, name, json!({}))["error"].is_object());
        }
        let reply = client.call(15, "get_settings", json!({}));
        let settings = &reply["result"]["structuredContent"];
        assert_eq!(settings["threads"], 4);
        assert_eq!(settings["format"], "vtt");
        assert_eq!(settings.as_object().unwrap().len(), 8);
    });
}

#[test]
fn studio_resolves_approved_inputs_and_publishes_to_the_right_folder() {
    active_session(|client, root| {
        let base = tempfile::tempdir().unwrap();
        let dirs = ["export", "download", "speech", "translation"].map(|name| {
            let dir = base.path().join(name);
            fs::create_dir(&dir).unwrap();
            dir
        });
        let source = "Диалог.fr.vtt";
        fs::copy("fixtures/Диалог.fr.vtt", dirs[2].join(source)).unwrap();
        Permissions {
            enabled: true,
            diagnostics: false,
            grants: Grants {
                studio: Some(dirs.clone()),
                inspect: true,
                export: true,
                read_results: true,
                ..Default::default()
            },
        }
        .save(root)
        .unwrap();
        let id = export_id(&client.invoke("export", json!({"input":source,"output":"studio.srt"})));
        client.wait(id, "done");
        assert!(dirs[0].join("studio.srt").is_file());
        assert!(!dirs[2].join("studio.srt").exists());
        let result = client.resource(&format!("opvid://jobs/{id}/artifacts/0"));
        assert!(result["result"]["contents"][0]["text"].is_string());
        fs::write(dirs[3].join(source), SECRET).unwrap();
        let ambiguous = client.call(client.next_id(), "inspect_source", json!({"input":source}));
        assert_eq!(ambiguous["result"]["isError"], true);
    });
}

#[test]
fn export_matches_the_desktop_core_and_denies_unrelated_files() {
    use opvid2::{document::Format, engine::FileJob};
    active_session(|client, root| {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        let src = dir.join("Диалог.fr.vtt");
        fs::copy("fixtures/Диалог.fr.vtt", &src).unwrap();
        fs::write(dir.join("private.txt"), SECRET).unwrap();
        let mut policy = Permissions {
            enabled: true,
            diagnostics: false,
            grants: Grants {
                folder: Some(dir.to_path_buf()),
                inspect: true,
                export: true,
                ..Default::default()
            },
        };
        policy.save(root).unwrap();
        let metadata = client.call(3, "inspect_source", json!({"input":"private.txt"}));
        assert_eq!(metadata["result"]["structuredContent"]["kind"], "text");
        let export = json!({"input":"Диалог.fr.vtt","output":"out.srt"});
        let id = export_id(&client.invoke("export", export.clone()));
        client.wait(id, "done");
        let artifacts = client.invoke("list_artifacts", json!({"job_id":id}));
        assert_eq!(artifacts["job_id"], id);
        assert_eq!(artifacts["artifacts"].as_array().unwrap().len(), 1);
        assert_eq!(artifacts["artifacts"][0]["name"], "out.srt");
        let out = dir.join("out.srt");
        let actual = fs::read(&out).unwrap();
        for (i, args) in [
            export,
            json!({"input":"../private.txt","output":"b.txt"}),
            json!({"input":"private.txt","output":"../out.txt"}),
            json!({"input":"private.txt","output":"C:out.txt"}),
            json!({"input":"private.txt","output":"out.txt:ads"}),
        ]
        .into_iter()
        .enumerate()
        {
            let reply = client.call(5 + i as u32, "export", args);
            if reply["result"]["isError"] != true {
                let refused = export_id(&reply["result"]["structuredContent"]);
                assert_ne!(refused, id);
                client.wait(refused, "failed");
            }
        }
        assert!(!dir.join("b.txt").exists());
        assert_eq!(fs::read(&out).unwrap(), actual);
        policy.grants.export = false;
        policy.save(root).unwrap();
        assert!(
            client.call(
                10,
                "export",
                json!({"input":"private.txt","output":"new.txt"})
            )["error"]
                .is_object()
        );
        assert!(!dir.join("new.txt").exists());
        let mut q = released_queue(root);
        assert_eq!(q.history().len(), 1);
        let desktop_id = q.history()[0].id;
        let reference = dir.join("reference.srt");
        let job = FileJob::document(src, reference.clone(), Format::Srt, "Авто").unwrap();
        let ticket = q.enqueue_file(job, None, "", false).unwrap();
        assert!(q.run_next(|_, _, _| {}).unwrap().result.is_ok());
        assert_eq!(fs::read(reference).unwrap(), actual);
        assert_eq!(q.result_hash(desktop_id), q.result_hash(ticket.id));
    });
}

const PUBLIC: &str = "OPvid public artifact 08M4";

fn export_workspace(root: &Path, parent: &Path) -> Permissions {
    // Only a basename may appear in an artifact descriptor. A leaked absolute
    // path would trip the SECRET guard on the raw wire and on parsed JSON.
    let dir = parent.join(SECRET);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("input.txt"), PUBLIC).unwrap();
    let policy = Permissions {
        enabled: true,
        grants: Grants {
            export: true,
            read_results: true,
            folder: Some(dir),
            ..Default::default()
        },
        ..Default::default()
    };
    policy.save(root).unwrap();
    policy
}

fn export_args() -> Value {
    json!({"input":"input.txt","output":"result.txt","idempotency_key":"mcp-export-08m4"})
}

#[test]
fn closing_stdin_then_reconnecting_reuses_the_job_and_rejects_a_key_conflict() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = profile.path();
    let policy = export_workspace(root, workspace.path());
    let mut id = 0;
    connect(root, |client| {
        id = export_id(&client.invoke("export", export_args()));
        // Drop stdin without waiting for the worker, then start another server.
    });
    connect(root, |client| {
        let retry = client.invoke("export", export_args());
        assert_eq!(export_id(&retry), id);
        let mut conflict = export_args();
        conflict["output"] = json!("other.txt");
        let rejected = client.call(client.next_id(), "export", conflict);
        assert_eq!(rejected["result"]["isError"], true);
        client.wait(id, "done");
        let again = client.invoke("export", export_args());
        assert_eq!(export_id(&again), id);
        assert_eq!(again["status"], "done");
        let list = client.invoke("list_jobs", json!({}));
        assert_eq!(list["jobs"].as_array().unwrap().len(), 1);
        assert_eq!(export_id(&list["jobs"][0]), id);
        assert_eq!(list["jobs"][0]["status"], "done");
        assert!(!list.to_string().contains(PUBLIC));
    });
    let dir = policy.grants.folder.unwrap();
    assert!(!dir.join("other.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.join("result.txt")).unwrap().trim(),
        PUBLIC
    );
    assert_eq!(released_queue(root).history().len(), 1);
}

// Hold the profile without an IPC listener to keep the dispatcher alive
// while the client disconnects. No network, model or timing-heavy file needed.
fn wait_for_running(client: &Client, id: i64) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let job = client.invoke("wait_job", json!({"job_id":id,"timeout_ms":100}));
        if job["status"] == "running" {
            return;
        }
        assert_eq!(job["status"], "queued", "{job}");
        assert!(Instant::now() < deadline);
    }
}

#[test]
fn a_live_worker_releases_stdio_and_accepts_cancellation_from_a_new_client() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = profile.path();
    export_workspace(root, workspace.path());
    let owner = Queue::open(root).unwrap();
    let mut id = 0;
    connect(root, |client| {
        id = export_id(&client.invoke("export", export_args()));
        wait_for_running(client, id);
        // process() checks EOF on both pipes before the next client starts.
    });
    connect(root, |client| {
        let job = client.invoke("export", export_args());
        assert_eq!(export_id(&job), id);
        assert_eq!(job["status"], "running");
        let queued = client.invoke("export", json!({"input":"input.txt","output":"second.txt"}));
        assert_eq!(queued["status"], "queued");
        let other = export_id(&queued);
        assert_eq!(
            client.invoke("cancel_job", json!({"job_id":other}))["status"],
            "cancelled"
        );
        client.invoke("cancel_job", json!({"job_id":id}));
        let stopped = client.wait(id, "cancelled");
        assert!(stopped.get("error").is_none(), "{stopped}");
        assert_eq!(stopped["resumable"], true);
        assert!(!workspace.path().join(SECRET).join("result.txt").exists());
        drop(owner);
        let resumed = client.invoke("resume_job", json!({"job_id":id}));
        assert_eq!(export_id(&resumed), id);
        client.wait(id, "done");
        assert!(!workspace.path().join(SECRET).join("second.txt").exists());
    });
}

#[test]
fn cancelling_a_wait_releases_the_session_but_keeps_the_job_running() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = profile.path();
    export_workspace(root, workspace.path());
    let _owner = Queue::open(root).unwrap();
    connect(root, |client| {
        let id = export_id(&client.invoke("export", export_args()));
        wait_for_running(client, id);
        let request = client.next_id();
        client
            .send
            .send(
                json!({"jsonrpc":"2.0","id":request,"method":"tools/call",
            "params":{"name":"wait_job","arguments":{"job_id":id,"timeout_ms":10000},
            "_meta":{"progressToken":"wait-test"}}})
                .to_string(),
            )
            .unwrap();
        let frame: Value =
            serde_json::from_str(&client.recv.recv_timeout(TIMEOUT).unwrap()).unwrap();
        assert_eq!(frame["method"], "notifications/progress");
        assert_eq!(frame["params"]["progressToken"], "wait-test");
        let start = Instant::now();
        client.send.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":request}}).to_string()).unwrap();
        let job = client.invoke("job_status", json!({"job_id":id}));
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(job["status"], "running");
        assert_eq!(job["cancel_requested"], false);
        client.invoke("cancel_job", json!({"job_id":id}));
        client.wait(id, "cancelled");
    });
}

#[test]
fn two_simultaneous_clients_share_one_submission() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = profile.path();
    export_workspace(root, workspace.path());
    let sync = std::sync::Barrier::new(2);
    let submit = || {
        let mut id = 0;
        connect(root, |client| {
            sync.wait();
            id = export_id(&client.invoke("export", export_args()));
            client.wait(id, "done");
            let resource = client.resource(&format!("opvid://jobs/{id}/artifacts/0"));
            assert_eq!(resource["result"]["contents"][0]["text"], PUBLIC);
            assert_eq!(
                client.invoke("list_jobs", json!({}))["jobs"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
        });
        id
    };
    thread::scope(|scope| {
        let a = scope.spawn(submit);
        let b = scope.spawn(submit);
        assert_eq!(a.join().unwrap(), b.join().unwrap());
    });
}

#[test]
fn cloud_destination_change_stops_before_opening_the_input() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = profile.path();
    let mut p = export_workspace(root, workspace.path());
    p.grants.translate = true;
    p.grants.network = true;
    p.grants.cloud = true;
    p.grants.max_chars = 100;
    p.save(root).unwrap();
    drop(Queue::open(root).unwrap());
    let lock = fs::File::create(root.join("mcp-worker.lock")).unwrap();
    lock.lock().unwrap();
    // This input does not exist. No data or request can reach a provider.
    let args = json!({"input":"absent.txt","output":"out.txt","language":"en","target":"ru",
        "translator":"profile","cloud":true,"idempotency_key":"pin-destination"});
    connect(root, |client| {
        let job = client.invoke("translate", args.clone());
        let id = job["job_id"].as_i64().unwrap();
        let db = rusqlite::Connection::open(root.join("profile.sqlite3")).unwrap();
        db.execute("UPDATE preferences SET model='demo-other' WHERE id=1", [])
            .unwrap();
        drop(lock);
        assert_eq!(client.invoke("translate", args)["job_id"], id);
        let state = client.invoke("wait_job", json!({"job_id":id,"timeout_ms":5000}));
        assert_eq!(state["status"], "failed", "{state}");
        assert!(
            state["error"]
                .as_str()
                .unwrap()
                .contains("Настройки облачного перевода изменились"),
            "{state}"
        );
        assert!(
            client.invoke("list_artifacts", json!({"job_id":id}))["artifacts"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn an_uncertain_cloud_charge_cannot_be_replayed_by_retry_or_resume() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = profile.path();
    let mut policy = export_workspace(root, workspace.path());
    policy.grants.translate = true;
    policy.grants.network = true;
    policy.grants.cloud = true;
    policy.grants.max_chars = 100;
    policy.save(root).unwrap();
    drop(Queue::open(root).unwrap());
    // Hold the worker lock throughout. No account, token or network is used.
    let lock = fs::File::create(root.join("mcp-worker.lock")).unwrap();
    lock.lock().unwrap();
    let args = json!({"input":"input.txt","output":"translated.txt","language":"en","target":"ru",
        "translator":"profile","cloud":true,"idempotency_key":"no-double-charge"});
    connect(root, |client| {
        let job = client.invoke("translate", args.clone());
        let id = job["job_id"].as_i64().unwrap();
        let db = rusqlite::Connection::open(root.join("mcp-jobs.sqlite3")).unwrap();
        // Simulate the durable state after the provider call lost its reply.
        db.execute(
            "UPDATE tasks SET state='interrupted', checkpoint=42 WHERE id=?",
            [id],
        )
        .unwrap();
        let result = client.invoke("translate", args.clone());
        assert_eq!(result["job_id"], id);
        assert_eq!(result["status"], "interrupted");
        assert_eq!(result["resumable"], false);
        let retry = client.call(client.next_id(), "resume_job", json!({"job_id":id}));
        assert_eq!(retry["result"]["isError"], true);
        assert_eq!(
            client.invoke("list_jobs", json!({}))["jobs"],
            json!([result])
        );
    });
}

#[test]
fn losing_the_worker_needs_explicit_resume_and_never_replays_on_retry() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = profile.path();
    export_workspace(root, workspace.path());
    let owner = Queue::open(root).unwrap();
    // Suppress autostart so the test owns the exact worker it terminates.
    let lock = fs::File::create(root.join("mcp-worker.lock")).unwrap();
    lock.lock().unwrap();
    let mut id = 0;
    connect(root, |client| {
        id = export_id(&client.invoke("export", export_args()));
    });
    drop(lock);
    let mut worker = Server(
        Command::new(env!("CARGO_BIN_EXE_opvid2-mcp"))
            .env("OPVID2_PROFILE_DIR", root)
            .env("LOCALAPPDATA", root)
            .arg("--worker")
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let db = rusqlite::Connection::open(root.join("mcp-jobs.sqlite3")).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    while !db
        .query_row("SELECT state='running' FROM tasks WHERE id=?", [id], |r| {
            r.get::<_, bool>(0)
        })
        .unwrap()
    {
        assert!(Instant::now() < deadline && worker.0.try_wait().unwrap().is_none());
        thread::sleep(Duration::from_millis(25));
    }
    worker.0.kill().unwrap();
    worker.0.wait().unwrap();
    drop(owner);
    connect(root, |client| {
        let same = client.invoke("export", export_args());
        assert_eq!(export_id(&same), id);
        assert_eq!(same["status"], "interrupted");
        assert_eq!(same["resumable"], true);
        assert!(!workspace.path().join(SECRET).join("result.txt").exists());
        client.invoke("resume_job", json!({"job_id":id}));
        client.wait(id, "done");
    });
}

#[test]
fn resources_only_expose_published_results_with_their_original_hash() {
    active_session(|client, root| {
        let workspace = tempfile::tempdir().unwrap();
        let dir = export_workspace(root, workspace.path())
            .grants
            .folder
            .unwrap();
        let id = export_id(&client.invoke("export", export_args()));
        client.wait(id, "done");
        let args = json!({"job_id":id});
        let status = client.invoke("job_status", args.clone());
        assert_eq!(export_id(&status), id);
        assert_eq!(status["status"], "done");
        let job_uri = format!("opvid://jobs/{id}");
        let job = client.resource(&job_uri);
        let record = &job["result"]["contents"][0];
        assert_eq!(record["uri"], job_uri);
        let summary: Value = serde_json::from_str(record["text"].as_str().unwrap()).unwrap();
        assert_eq!(export_id(&summary), id);
        assert_eq!(summary["status"], "done");

        let uri = format!("{job_uri}/artifacts/0");
        let list = client.invoke("list_artifacts", args);
        let index = client.resources();
        for expected in [&job_uri, &uri] {
            assert!(
                index
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| entry["uri"] == expected.as_str())
            );
        }
        for metadata in [&status, &job, &list, &index] {
            assert!(!metadata.to_string().contains(PUBLIC));
        }
        assert_eq!(list["job_id"], id);
        assert_eq!(list["artifacts"].as_array().unwrap().len(), 1);
        let item = &list["artifacts"][0];
        let out = dir.join("result.txt");
        let bytes = fs::read(&out).unwrap();
        assert_eq!(item["name"], "result.txt");
        assert_eq!(item["uri"], uri);
        assert_eq!(item["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        assert_eq!(item["bytes"], bytes.len() as u64);
        assert_eq!(item["kind"], "txt");
        let reply = client.resource(&uri);
        let artifact = &reply["result"]["contents"][0];
        assert_eq!(artifact["uri"], uri);
        assert_eq!(artifact["mimeType"], "text/plain");
        assert_eq!(artifact["text"].as_str().unwrap().trim(), PUBLIC);
        assert!(client.resource(&format!("{job_uri}/artifacts/1"))["error"].is_object());
        assert!(client.resource(&format!("{job_uri}/artifacts/../input.txt"))["error"].is_object());
        drop(released_queue(root));
        let mut policy = Permissions::load(root).unwrap();
        policy.grants.read_results = false;
        policy.save(root).unwrap();
        assert!(client.resource(&uri)["error"].is_object());
        assert_eq!(
            client.invoke("job_status", json!({"job_id":id}))["status"],
            "done"
        );
        policy.grants.read_results = true;
        policy.save(root).unwrap();
        // Same length, different content. A metadata-only check would serve it.
        let mut changed = SECRET.as_bytes().to_vec();
        assert!(changed.len() <= bytes.len());
        changed.resize(bytes.len(), b'!');
        fs::write(&out, changed).unwrap();
        assert!(client.resource(&uri)["error"].is_object());
    });
}

fn inaccessible(client: &Client, id: i64) {
    let list = client.invoke("list_jobs", json!({}));
    assert!(list["jobs"].as_array().unwrap().is_empty());
    assert_eq!(client.resources(), json!([]));
    for name in [
        "job_status",
        "wait_job",
        "cancel_job",
        "resume_job",
        "list_artifacts",
    ] {
        let reply = client.call(client.next_id(), name, json!({"job_id":id}));
        assert_eq!(reply["result"]["isError"], true, "{name}: {reply}");
    }
    let uri = format!("opvid://jobs/{id}");
    for denied in [uri.clone(), format!("{uri}/artifacts/0")] {
        assert!(client.resource(&denied)["error"].is_object());
    }
}

#[test]
fn revocation_and_workspace_change_hide_previous_jobs_on_the_same_connection() {
    active_session(|client, root| {
        let workspace = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut policy = export_workspace(root, workspace.path());
        let id = export_id(&client.invoke("export", export_args()));
        client.wait(id, "done");
        assert_eq!(
            client.invoke("list_jobs", json!({}))["jobs"][0]["job_id"],
            id
        );
        // Another permitted operation keeps the job tools available.
        policy.grants.transcribe = true;
        policy.grants.export = false;
        policy.save(root).unwrap();
        inaccessible(client, id);
        policy.grants.export = true;
        policy.grants.transcribe = false;
        policy.grants.folder = Some(other.path().to_path_buf());
        fs::write(other.path().join("result.txt"), SECRET).unwrap();
        policy.save(root).unwrap();
        inaccessible(client, id);
        drop(released_queue(root));
    });
}

#[test]
fn desktop_history_ids_cannot_address_mcp_jobs_or_resources() {
    active_session(|client, root| {
        let workspace = tempfile::tempdir().unwrap();
        let dir = export_workspace(root, workspace.path())
            .grants
            .folder
            .unwrap();
        fs::write(dir.join("input.txt"), SECRET).unwrap();
        let mut queue = released_queue(root);
        let file = opvid2::engine::FileJob::document(
            dir.join("input.txt"),
            dir.join("desktop.txt"),
            opvid2::document::Format::Text,
            "Авто",
        )
        .unwrap();
        let ticket = queue.enqueue_file(file, None, "", false).unwrap();
        assert!(queue.run_next(|_, _, _| {}).unwrap().result.is_ok());
        drop(queue);
        inaccessible(client, ticket.id);
    });
}
