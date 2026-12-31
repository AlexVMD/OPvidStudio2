use crate::{resources, tools};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 2] = ["2025-11-25", "2025-06-18"];
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT: &str = "io.modelcontextprotocol/clientInfo";

#[derive(Default, PartialEq)]
enum Legacy {
    #[default]
    New,
    Initializing,
    Ready,
}

#[derive(Default)]
pub(crate) struct Session {
    legacy: Legacy,
    window: Option<Instant>,
    calls: u32,
}

fn server() -> Value {
    json!({"name":"opvid2-mcp","version":env!("CARGO_PKG_VERSION")})
}

fn error(code: i32, message: &str) -> Value {
    json!({"code":code, "message":message, "data":{"retryable":false}})
}

fn invalid() -> Value {
    error(-32602, "Некорректные параметры MCP.")
}

fn failed(id: &Value, error: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":error})
}

pub(crate) fn too_large() -> Value {
    failed(&Value::Null, error(-32600, "Сообщение больше 1 МиБ."))
}

fn fields(params: &Value, names: &[&str]) -> bool {
    params.as_object().is_some_and(|map| {
        map.keys()
            .all(|k| k == "_meta" || names.contains(&k.as_str()))
            && map.get("_meta").is_none_or(Value::is_object)
    })
}

fn client(value: &Value) -> bool {
    value["name"].is_string() && value["version"].is_string()
}

// A callback lives for exactly one synchronous tools/call. A job submitted
// earlier has no right to emit updates under the submission's token.
fn progress<'a>(
    name: &str,
    params: &'a Value,
    mut notify: impl FnMut(Value) + 'a,
) -> Result<impl FnMut(u64) + 'a, Value> {
    let token = params["_meta"].get("progressToken");
    if token.is_some_and(|v| !v.is_string() && !v.is_i64() && !v.is_u64()) {
        return Err(invalid());
    }
    // Progress is optional. Avoid amplifying a frame-sized token up to 101 times.
    let token = token.filter(|v| name == "wait_job" && v.as_str().is_none_or(|s| s.len() <= 4096));
    let mut previous = None;
    Ok(move |percent| {
        if let Some(token) = token
            && percent <= 100
            && previous.is_none_or(|last| percent > last)
        {
            previous = Some(percent);
            notify(json!({
                "jsonrpc":"2.0","method":"notifications/progress",
                "params":{"progressToken":token,"progress":percent,"total":100}
            }));
        }
    })
}

fn modern(params: &Value, method: &str) -> Result<bool, Value> {
    let meta = &params["_meta"];
    if method != "server/discover"
        && [VERSION, CAPABILITIES, CLIENT]
            .iter()
            .all(|k| meta.get(k).is_none())
    {
        return Ok(false);
    }
    let requested = meta[VERSION].as_str().ok_or_else(invalid)?;
    if !meta[CAPABILITIES].is_object() || meta.get(CLIENT).is_some_and(|c| !client(c)) {
        return Err(invalid());
    }
    if requested != MODERN {
        // Echo only well-formed version dates, never arbitrary client strings.
        if requested.len() != 10
            || !requested.bytes().enumerate().all(|(i, b)| {
                if i == 4 || i == 7 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
        {
            return Err(invalid());
        }
        return Err(
            json!({"code":-32022,"message":"Unsupported protocol version",
            "data":{"supported":[MODERN],"requested":requested,"retryable":false}}),
        );
    }
    Ok(true)
}

// Only cancel the matching outstanding RPC. Persisted operations have an
// independent job_id and require an explicit, authorized cancel_job call.
pub(crate) fn cancels(line: &[u8], id: &Value) -> bool {
    let Ok(frame) = serde_json::from_slice::<Value>(line) else {
        return false;
    };
    frame["jsonrpc"] == "2.0"
        && frame["method"] == "notifications/cancelled"
        && fields(&frame, &["jsonrpc", "method", "params"])
        && fields(&frame["params"], &["requestId", "reason"])
        && frame["params"]["requestId"] == *id
        && frame["params"].get("reason").is_none_or(Value::is_string)
}

impl Session {
    pub(crate) fn receive(
        &mut self,
        line: &[u8],
        notify: impl FnMut(Value),
        pending: impl FnMut() -> bool,
    ) -> Option<Value> {
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            return Some(failed(&Value::Null, error(-32700, "Ошибка разбора JSON.")));
        };
        let malformed = || {
            Some(failed(
                &Value::Null,
                error(-32600, "Некорректный запрос JSON-RPC."),
            ))
        };
        let Some(method) = message["method"].as_str() else {
            return malformed();
        };
        if message["jsonrpc"] != "2.0"
            || message.get("_meta").is_some()
            || !fields(&message, &["jsonrpc", "id", "method", "params"])
        {
            return malformed();
        }
        let empty = json!({});
        let params = message.get("params").unwrap_or(&empty);
        let Some(id) = message.get("id") else {
            if method == "notifications/initialized"
                && self.legacy == Legacy::Initializing
                && fields(params, &[])
            {
                self.legacy = Legacy::Ready;
            }
            return None;
        };
        if !id.is_string() && !id.is_i64() && !id.is_u64() {
            return malformed();
        }
        Some(match self.dispatch(method, params, notify, pending) {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(e) => failed(id, e),
        })
    }

    fn dispatch(
        &mut self,
        method: &str,
        params: &Value,
        notify: impl FnMut(Value),
        mut pending: impl FnMut() -> bool,
    ) -> Result<Value, Value> {
        let modern = modern(params, method)?;
        let mut result = match method {
            "initialize" if !modern && self.legacy == Legacy::New => {
                if !fields(params, &["protocolVersion", "clientInfo", "capabilities"])
                    || !client(&params["clientInfo"])
                    || !params["capabilities"].is_object()
                {
                    return Err(invalid());
                }
                let version = params["protocolVersion"].as_str().ok_or_else(invalid)?;
                let agreed = if LEGACY.contains(&version) {
                    version
                } else {
                    LEGACY[0]
                };
                self.legacy = Legacy::Initializing;
                json!({"protocolVersion":agreed,"capabilities":resources::capabilities(), "serverInfo":server()})
            }
            "server/discover" if fields(params, &[]) => json!({
                "supportedVersions":[MODERN],
                "capabilities":resources::capabilities(),
                "_meta":{"io.modelcontextprotocol/serverInfo":server()}
            }),
            "ping" if fields(params, &[]) => json!({}),
            "tools/list"
            | "tools/call"
            | "resources/list"
            | "resources/templates/list"
            | "resources/read"
                if !modern && self.legacy != Legacy::Ready =>
            {
                return Err(error(
                    -32602,
                    "Сначала завершите инициализацию MCP или передайте метаданные запроса.",
                ));
            }
            "tools/list" if fields(params, &[]) => tools::list(),
            "tools/call" if fields(params, &["name", "arguments"]) => {
                let name = params["name"].as_str().ok_or_else(invalid)?;
                self.limit()?;
                let mut report = progress(name, params, notify)?;
                tools::call(name, params.get("arguments"), |percent| {
                    if pending() {
                        return false;
                    }
                    report(percent);
                    true
                })?
            }
            "resources/list" if fields(params, &["cursor"]) => {
                self.limit()?;
                resources::list(params.get("cursor")).ok_or_else(invalid)?
            }
            "resources/templates/list" if fields(params, &[]) => resources::templates(),
            "resources/read" if fields(params, &["uri"]) => {
                let uri = params["uri"].as_str().ok_or_else(invalid)?;
                self.limit()?;
                resources::read(uri).ok_or_else(|| {
                    error(
                        if modern { -32602 } else { -32002 },
                        "Ресурс MCP недоступен.",
                    )
                })?
            }
            "initialize"
            | "server/discover"
            | "ping"
            | "tools/list"
            | "tools/call"
            | "resources/list"
            | "resources/templates/list"
            | "resources/read" => {
                return Err(invalid());
            }
            _ => return Err(error(-32601, "Метод MCP не поддерживается.")),
        };
        if modern {
            result["resultType"] = json!("complete");
            if matches!(
                method,
                "tools/list"
                    | "server/discover"
                    | "resources/list"
                    | "resources/templates/list"
                    | "resources/read"
            ) {
                result["cacheScope"] = json!("private");
                result["ttlMs"] = json!(0);
            }
        }
        Ok(result)
    }

    fn limit(&mut self) -> Result<(), Value> {
        let start = self.window.get_or_insert_with(Instant::now);
        if start.elapsed() >= Duration::from_secs(1) {
            *start = Instant::now();
            self.calls = 0;
        }
        if self.calls >= 30 {
            return Err(
                json!({"code":1001, "message":"Повторите запрос через секунду.",
                "data":{"retryable":true,"retryAfterMs":1000}}),
            );
        }
        self.calls += 1;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_progress_is_monotonic_and_scoped_to_one_token() {
        for token in [json!("ожидание"), json!(0), json!(-42)] {
            let params = json!({"_meta":{"progressToken":token}});
            let mut frames = Vec::new();
            {
                let mut report = progress("wait_job", &params, |v| frames.push(v)).unwrap();
                for value in [0, 0, 15, 10, 15, 101, 100, 100] {
                    report(value);
                }
            }
            assert_eq!(frames.len(), 3);
            for (frame, value) in frames.iter().zip([0, 15, 100]) {
                assert_eq!(
                    frame,
                    &json!({"jsonrpc":"2.0","method":"notifications/progress",
                    "params":{"progressToken":token,"progress":value,"total":100}})
                );
            }
            let mut submit = progress("translate", &params, |_| unreachable!()).unwrap();
            submit(30);
        }
        let params = json!({});
        let mut silent = progress("wait_job", &params, |_| unreachable!()).unwrap();
        silent(15);
        for token in [Value::Null, json!(true), json!(0.5), json!([])] {
            let params = json!({"_meta":{"progressToken":token}});
            assert!(progress("wait_job", &params, |_| unreachable!()).is_err());
        }
    }

    #[test]
    fn resource_errors_are_versioned_and_never_echo_paths() {
        let mut session = Session::default();
        for method in [
            "resources/list",
            "resources/templates/list",
            "resources/read",
        ] {
            assert!(
                session
                    .dispatch(method, &json!({}), |_| unreachable!(), || false)
                    .is_err()
            );
        }
        session.legacy = Legacy::Ready;
        let mut params = json!({"uri":"file:///private"});
        for code in [-32002, -32602] {
            let error = session
                .dispatch("resources/read", &params, |_| unreachable!(), || false)
                .unwrap_err();
            assert_eq!(error["code"], code);
            assert!(!error.to_string().contains("private"));
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion":MODERN,
                "io.modelcontextprotocol/clientCapabilities":{}
            });
        }
    }

    #[test]
    fn legacy_negotiation_waits_for_notification_and_does_not_echo_client_data() {
        for (version, expected) in [("2025-06-18", "2025-06-18"), ("unknown", "2025-11-25")] {
            let mut session = Session::default();
            let params = json!({
                "protocolVersion":version,"capabilities":{},
                "clientInfo":{"name":"sensitive","version":"1"}
            });
            let init = session
                .dispatch("initialize", &params, |_| unreachable!(), || false)
                .unwrap();
            assert_eq!(init["protocolVersion"], expected);
            assert!(!init.to_string().contains("sensitive"));
            assert!(
                session
                    .dispatch("tools/list", &json!({}), |_| unreachable!(), || false)
                    .is_err()
            );
            assert!(
                session
                    .dispatch("initialize", &params, |_| unreachable!(), || false)
                    .is_err()
            );
            assert!(
                session
                    .receive(
                        br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                        |_| unreachable!(),
                        || false
                    )
                    .is_none()
            );
            assert!(session.legacy == Legacy::Ready);
        }
    }

    #[test]
    fn invalid_frames_are_rejected_and_rate_limit_recovers() {
        let mut session = Session::default();
        assert_eq!(
            session
                .receive(&[0xff], |_| unreachable!(), || false)
                .unwrap()["error"]["code"],
            -32700
        );
        for id in [Value::Null, json!(1.1), json!(true)] {
            let frame = json!({"jsonrpc":"2.0","id":id,"method":"ping"}).to_string();
            assert_eq!(
                session
                    .receive(frame.as_bytes(), |_| unreachable!(), || false)
                    .unwrap()["error"]["code"],
                -32600
            );
        }
        for _ in 0..30 {
            session.limit().unwrap();
        }
        assert_eq!(session.limit().unwrap_err()["data"]["retryable"], true);
        session.window = Some(Instant::now() - Duration::from_secs(2));
        assert!(session.limit().is_ok());
    }
}
