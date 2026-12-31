//! Private, short-lived llama.cpp worker. One model per active translation,
//! no reusable credentials and no network provider fallback.
use crate::local::{self, Local};
use opvid2::export::Control;
use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde_json::{Value, json};
use std::{
    future::Future,
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tokio::{runtime::Runtime, time::timeout};

type Result<T> = std::result::Result<T, &'static str>;
const START: &str = "Не удалось запустить Gemma. Проверьте модель, CUDA и доступную память.";
const STOP: &str = "Локальный перевод отменён.";
const BUSY: &str = "Gemma не успела ответить. Проверьте доступную память или выберите E4B.";
const BAD: &str = "Gemma не вернула полный перевод. Разделите длинный фрагмент и повторите задачу.";
const LIMIT: usize = 512 * 1024;

fn paths(kind: Local) -> Result<(PathBuf, PathBuf)> {
    if !kind.gemma() {
        return Err(START);
    }
    let id = crate::models::Id::for_local(kind);
    let base = local::bin_dir()?.join("tools/gemma");
    let model = base.join("models").join(id.assets()[0].file.path);
    let dir = crate::updates::folder("llama").unwrap_or_else(|| base.join("b13810"));
    if !id.usable()
        || ![
            "llama-server.exe",
            "llama-server-impl.dll",
            "llama-common.dll",
            "ggml.dll",
            "ggml-base.dll",
            "ggml-cuda.dll",
            "cublasLt64_12.dll",
            "mtmd.dll",
            "llama.dll",
            "cublas64_12.dll",
            "cudart64_12.dll",
        ]
        .iter()
        .all(|name| dir.join(name).is_file())
    {
        return Err(kind.missing());
    }
    Ok((dir, model))
}
pub fn installed(kind: Local) -> bool {
    paths(kind).is_ok()
}

struct Worker(Child);
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// A filename preview may overlap a queued translation. Only one CUDA
// worker from this process may reserve GPU memory at a time.
static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn acquire(token: &Control) -> Result<std::sync::MutexGuard<'static, ()>> {
    loop {
        if token.cancelled() {
            return Err(STOP);
        }
        match SLOT.try_lock() {
            Ok(g) => return Ok(g),
            Err(std::sync::TryLockError::Poisoned(e)) => return Ok(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

// WDDM may report a larger CUDA budget than the physical memory currently
// free. Reserve memory already in use, plus headroom for the desktop.
fn reserve_mib(csv: &str) -> Option<u32> {
    let mut rows = csv.lines();
    let (total, free) = rows.next()?.split_once(',')?;
    if rows.next().is_some() {
        return None;
    }
    let total = total.trim().parse::<u32>().ok()?;
    let free = free.trim().parse::<u32>().ok()?;
    (free <= total && total > 0).then(|| (total - free).saturating_add(1536).min(total))
}
#[cfg(windows)]
fn gpu_reserve(token: &Control) -> Option<u32> {
    use std::{io::Read, os::windows::process::CommandExt};
    let exe = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/nvidia-smi.exe");
    let mut query = Worker(
        Command::new(exe)
            .args([
                "--query-gpu=memory.total,memory.free",
                "--format=csv,noheader,nounits",
            ])
            .creation_flags(0x08000000)
            .stdout(Stdio::piped())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?,
    );
    let start = Instant::now();
    loop {
        if token.cancelled() || start.elapsed() > Duration::from_secs(3) {
            return None;
        }
        if let Some(status) = query.0.try_wait().ok()? {
            if !status.success() {
                return None;
            }
            let mut csv = String::new();
            query
                .0
                .stdout
                .take()?
                .take(4096)
                .read_to_string(&mut csv)
                .ok()?;
            return reserve_mib(csv.trim());
        }
        thread::sleep(Duration::from_millis(25));
    }
}
#[cfg(not(windows))]
fn gpu_reserve(_: &Control) -> Option<u32> {
    None
}

pub struct Server {
    worker: Worker,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    client: Client,
    runtime: Runtime,
    base: String,
    key: String,
    alias: String,
    _slot: std::sync::MutexGuard<'static, ()>,
}

fn random_id() -> Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|_| START)?;
    Ok(bytes.into_iter().map(|b| format!("{b:02x}")).collect())
}

fn block_on<T>(
    rt: &Runtime,
    token: &Control,
    operation: impl Future<Output = Result<T>>,
) -> Result<T> {
    rt.block_on(async {
        let mut future = std::pin::pin!(operation);
        loop {
            if token.cancelled() {
                return Err(STOP);
            }
            if let Ok(result) = timeout(Duration::from_millis(50), future.as_mut()).await {
                return result;
            }
        }
    })
}

async fn json_response(request: RequestBuilder) -> Result<Value> {
    let mut res = request
        .send()
        .await
        .map_err(|e| if e.is_timeout() { BUSY } else { START })?;
    if !res.status().is_success() {
        return Err(BAD);
    }
    let mut buf = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| BAD)? {
        if chunk.len() > LIMIT - buf.len() {
            return Err(BAD);
        }
        buf.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&buf).map_err(|_| BAD)
}
fn content(response: &Value) -> Result<String> {
    let first = &response["choices"][0];
    if !response["error"].is_null() || first["finish_reason"] != "stop" {
        return Err(BAD);
    }
    first["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or(BAD)
}

impl Server {
    pub fn start(kind: Local, token: &Control) -> Result<Self> {
        if token.cancelled() {
            return Err(STOP);
        }
        let (dir, model) = paths(kind)?;
        let slot = acquire(token)?;
        let reserve = gpu_reserve(token).unwrap_or(1536).to_string();
        if token.cancelled() {
            return Err(STOP);
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| START)?;
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(if kind == Local::GemmaE4b {
                360
            } else {
                900
            }))
            .build()
            .map_err(|_| START)?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| START)?;
        let port = listener.local_addr().map_err(|_| START)?.port().to_string();
        let base = format!("http://127.0.0.1:{port}/v1");
        let key = random_id()?;
        let alias = random_id()?;
        let mut cmd = Command::new(dir.join("llama-server.exe"));
        // Don't inherit user overrides for proxy, tools, API keys, models or listening addresses.
        cmd.env_clear();
        for name in [
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "LOCALAPPDATA",
            "CUDA_VISIBLE_DEVICES",
        ] {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd.current_dir(&dir)
            .env("LLAMA_API_KEY", &key)
            .arg("-m")
            .arg(model)
            .args([
                "--alias",
                &alias,
                "--host",
                "127.0.0.1",
                "--port",
                &port,
                "--offline",
                "--no-ui",
                "--no-slots",
                "--log-disable",
                "--no-warmup",
                "--no-context-shift",
                "--fit",
                "on",
                "--fit-target",
                &reserve,
                "-np",
                "1",
                "-c",
                "12288",
                "-b",
                "512",
                "-ub",
                "128",
                "--jinja",
                "--reasoning",
                "off",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        drop(listener);
        let worker = Worker(cmd.spawn().map_err(|_| START)?);
        #[cfg(windows)]
        let job = crate::download::runner::contain(&worker.0).map_err(|_| START)?;
        let mut server = Self {
            worker,
            #[cfg(windows)]
            _job: job,
            client,
            runtime,
            base,
            key,
            alias,
            _slot: slot,
        };
        server.ready(token)?;
        Ok(server)
    }

    fn ready(&mut self, token: &Control) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(180) {
            if token.cancelled() {
                return Err(STOP);
            }
            if self.worker.0.try_wait().map_err(|_| START)?.is_some() {
                return Err(START);
            }
            let url = format!("{}/models", self.base);
            let req = self
                .client
                .get(&url)
                .timeout(Duration::from_secs(2))
                .bearer_auth(&self.key);
            if let Ok(list) = block_on(&self.runtime, token, json_response(req)) {
                // Never submit a document until the process identifies itself with the per-launch alias.
                if list["data"][0]["id"] != self.alias {
                    return Err(START);
                }
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err(BUSY)
    }

    pub fn translate(&mut self, prompt: &str, token: &Control) -> Result<String> {
        if token.cancelled() {
            return Err(STOP);
        }
        if self.worker.0.try_wait().map_err(|_| START)?.is_some() {
            return Err(START);
        }
        let body = json!({
            "model": self.alias, "temperature":0, "max_tokens":4096,
            "messages":[{"role":"user","content":prompt}],
            "response_format":{"type":"json_schema","json_schema":{"name":"translation","strict":true,"schema":crate::translate::schema_for(prompt)}}
        });
        let req = self
            .client
            .post(format!("{}/chat/completions", self.base))
            .bearer_auth(&self.key)
            .header("Content-Type", "application/json")
            .body(body.to_string());
        content(&block_on(&self.runtime, token, json_response(req))?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserve_accounts_for_other_windows_applications() {
        assert_eq!(reserve_mib("16376, 4000"), Some(13912));
        assert_eq!(reserve_mib("16376, 512"), Some(16376));
        assert_eq!(reserve_mib("16376, 17100"), None);
        assert_eq!(reserve_mib("16376, 10000\n16376, 10000"), None);
        assert_eq!(reserve_mib("N/A, N/A"), None);
    }
    #[test]
    fn waiting_for_a_busy_worker_can_be_cancelled() {
        let token = Control::default();
        let _guard = acquire(&token).unwrap();
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| matches!(acquire(&token), Err(STOP)));
            token.cancel();
            assert!(waiter.join().unwrap());
        });
    }
    #[test]
    fn reject_partial_and_error_responses() {
        let mut response = json!({"choices":[{"message":{"content":"{}"},"finish_reason":"stop"}]});
        assert_eq!(content(&response).unwrap(), "{}");
        response["choices"][0]["finish_reason"] = json!("length");
        assert_eq!(content(&response), Err(BAD));
        response["choices"][0]["finish_reason"] = json!("stop");
        response["error"] = json!({"message":"not for display"});
        assert_eq!(content(&response), Err(BAD));
    }
    #[test]
    fn cancelled_before_loading_or_while_waiting() {
        let token = Control::default();
        token.cancel();
        assert!(matches!(Server::start(Local::Gemma26b, &token), Err(STOP)));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let token = Control::default();
        let result = block_on::<()>(&rt, &token, async {
            token.cancel();
            std::future::pending().await
        });
        assert_eq!(result, Err(STOP));
    }
}
