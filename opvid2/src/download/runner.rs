use super::*;
#[cfg(test)]
mod tests;
use crate::speech::{app_dir, utility};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) const TOOL: &str = "Не найден автономный yt-dlp. Запустите scripts/setup-download.ps1.";
const PROFILE: &str =
    "Браузер не предоставил cookies. Проверьте профиль, закройте браузер или выберите файл.";
const MISSING: &str = "Не найден браузер или профиль с cookies. Проверьте выбор браузера.";
const LOCKED: &str =
    "База cookies заблокирована или недоступна. Закройте браузер и повторите попытку.";
const PROTECTED: &str = "Защита браузера или Windows не позволила прочитать cookies.";
const FILE: &str = "Выберите доступный файл cookies.txt в формате Netscape для YouTube.";
const EXPIRED: &str = "Срок действия cookies YouTube истёк. Выберите свежий файл.";
const NETWORK: &str = "Не удалось подключиться к источнику. Проверьте сеть и повторите попытку.";
const CHILD: &str = "Не удалось запустить или завершить процесс загрузки.";
pub(super) const DISK: &str = "Проверьте доступ к папке и свободное место.";
pub(super) const FFMPEG: &str = "Для загрузки требуются FFmpeg и ffprobe.";

pub fn validate_file(path: &Path) -> Result<Vec<u8>> {
    let file = fs::File::open(path).map_err(|_| FILE)?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024)
    {
        return Err(FILE);
    }
    let mut data = String::new();
    file.take(8 * 1024 * 1024 + 1)
        .read_to_string(&mut data)
        .map_err(|_| FILE)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut filtered = String::from("# Netscape HTTP Cookie File\n");
    let mut expired = false;
    let mut valid = false;
    for line in data.lines() {
        let fields: Vec<_> = line.trim_start_matches("#HttpOnly_").split('\t').collect();
        if fields.len() != 7 {
            continue;
        }
        let host = fields[0].trim_start_matches('.');
        if !(host == "youtube.com" || host.ends_with(".youtube.com")) {
            continue;
        }
        let Ok(exp) = fields[4].parse::<u64>() else {
            continue;
        };
        if exp != 0 && exp <= now {
            expired = true;
            continue;
        }
        if !matches!(fields[1], "TRUE" | "FALSE")
            || !matches!(fields[3], "TRUE" | "FALSE")
            || !fields[2].starts_with('/')
            || fields[5].is_empty()
        {
            continue;
        }
        filtered.push_str(line);
        filtered.push('\n');
        valid = true;
    }
    if valid {
        Ok(filtered.into_bytes())
    } else if expired {
        Err(EXPIRED)
    } else {
        Err(FILE)
    }
}
pub(super) fn command(link: &Link, access: &Access, dir: &Path) -> Result<Command> {
    let root = app_dir().join("download");
    let yt = crate::updates::folder("yt")
        .unwrap_or_else(|| root.clone())
        .join("yt-dlp.exe");
    if !yt.is_file() {
        return Err(TOOL);
    }
    let mut cmd = Command::new(yt);
    cmd.current_dir(dir)
        .env("DENO_DIR", dir.join("deno"))
        .env("DENO_NO_UPDATE_CHECK", "1")
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-cache-dir",
            "--no-playlist",
            "--no-js-runtimes",
            "--no-remote-components",
            "--encoding",
            "utf-8",
            "--socket-timeout",
            "15",
            "--retries",
            "2",
            "--extractor-retries",
            "1",
            "--abort-on-unavailable-fragments",
            "--no-overwrites",
            "--no-mtime",
        ]);
    if let Some(ff) = utility("ffmpeg.exe") {
        cmd.arg("--ffmpeg-location").arg(ff);
    }
    if link.youtube {
        let deno = crate::updates::folder("deno")
            .unwrap_or(root)
            .join("deno.exe");
        if !deno.is_file() {
            return Err("Для YouTube нужен Deno. Запустите scripts/setup-download.ps1.");
        }
        cmd.args(["--js-runtimes", &format!("deno:{}", deno.display())]);
    }
    configure_access(&mut cmd, link.youtube, access, dir)?;
    Ok(cmd)
}
fn configure_access(cmd: &mut Command, youtube: bool, access: &Access, dir: &Path) -> Result<()> {
    match (youtube, access.mode) {
        (true, "Браузер") if BROWSERS.contains(&access.browser) => {
            cmd.args([
                "--no-cookies",
                "--cookies-from-browser",
                &access.browser.to_ascii_lowercase(),
            ]);
        }
        (true, "Файл cookies") => {
            let bytes = validate_file(access.file.as_deref().ok_or(FILE)?)?;
            let copy = dir.join("session.txt");
            fs::write(&copy, bytes).map_err(|_| DISK)?;
            cmd.args(["--no-cookies-from-browser", "--cookies"])
                .arg(copy);
        }
        (false, _) | (true, "Без cookies" | "Автоматически") => {
            cmd.args(["--no-cookies", "--no-cookies-from-browser"]);
        }
        _ => return Err(PROFILE),
    }
    Ok(())
}
fn browser_error(s: &str) -> Option<&'static str> {
    let has = |parts: &[&str]| parts.iter().any(|part| s.contains(part));
    if has(&[
        "failed to decrypt with dpapi",
        "cryptunprotectdata",
        "expected lp_data_blob",
        "no suitable keyring",
    ]) {
        return Some(PROTECTED);
    }
    if !has(&[
        "cookies",
        "cookie database",
        "cookie file",
        "profile",
        "cookie ",
    ]) {
        return None;
    }
    if has(&[
        "failed to decrypt",
        "unable to decrypt",
        "app-bound encryption",
        "app bound encryption",
    ]) {
        Some(PROTECTED)
    } else if has(&[
        "could not copy",
        "permission denied",
        "access is denied",
        "database is locked",
        "being used by another process",
        "could not open",
        "unable to open database",
    ]) {
        Some(LOCKED)
    } else if has(&[
        "could not find",
        "cannot find",
        "not found",
        "no such file",
        "does not exist",
    ]) {
        Some(MISSING)
    } else if has(&[
        "failed to load cookies",
        "extracted 0 cookies",
        "browser is not supported",
        "failed to extract cookies",
    ]) {
        Some(PROFILE)
    } else {
        None
    }
}

pub(super) fn unavailable(message: &str) -> bool {
    matches!(message, MISSING | LOCKED | PROTECTED | PROFILE)
}
pub(super) fn public_error(reason: &'static str, error: &'static str) -> &'static str {
    if error != LOGIN {
        return error;
    }
    match reason {
        MISSING => "Не найден браузер или профиль с cookies. Без входа ролик недоступен.",
        LOCKED => {
            "База cookies недоступна. Без входа ролик недоступен. Закройте браузер и повторите попытку."
        }
        PROTECTED => {
            "Защита браузера или Windows не позволила прочитать cookies. Без входа ролик недоступен."
        }
        _ => "Браузер не предоставил cookies. Без входа ролик недоступен.",
    }
}
const PRIVATE: &str =
    "Видео с ограниченным доступом. Проверьте, что автор открыл его вашему аккаунту.";
const MEMBER: &str = "Для этого видео нужна подходящая подписка на канал или сервис YouTube.";
const AGE: &str = "YouTube требует подтверждения возраста в аккаунте.";
const REGION: &str = "Видео недоступно в вашем регионе.";
const SESSION_EXPIRED: &str =
    "YouTube отклонил сохранённый сеанс. Проверьте вход и источник доступа.";
const CHALLENGE: &str = "YouTube требует дополнительной проверки. Откройте видео в браузере. Доступ загрузчика не подтверждён.";

pub(super) fn needs_account(message: &str) -> bool {
    matches!(message, LOGIN | PRIVATE | MEMBER | AGE)
}

const PUBLIC_ONLY: &str =
    "Площадка ограничила доступ. Для этого сайта нужна ссылка на ролик, доступный без входа.";
const UNAVAILABLE: &str = "Ролик недоступен. Проверьте ссылку или доступ к видео.";

pub(super) fn source_error(link: &Link, message: &'static str) -> &'static str {
    if !link.youtube
        && (needs_account(message)
            || unavailable(message)
            || matches!(message, SESSION_EXPIRED | CHALLENGE))
    {
        PUBLIC_ONLY
    } else {
        message
    }
}

pub(super) fn diagnostic(raw: &[u8], default: &'static str) -> &'static str {
    let s = String::from_utf8_lossy(raw).to_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|t| s.contains(t));
    if has(&[
        "not available in your country",
        "not available in your region",
        "blocked in your country",
    ]) {
        REGION
    } else if has(&["cookies are no longer valid", "rotated in the browser"]) {
        SESSION_EXPIRED
    } else if let Some(error) = s.lines().find_map(browser_error) {
        error
    } else if s.contains("requested format") || s.contains("not available for the requested") {
        STALE
    } else if has(&["not a bot", "unusual traffic"]) {
        CHALLENGE
    } else if has(&[
        "private video",
        "video is private",
        "granted access to this video",
    ]) {
        PRIVATE
    } else if has(&[
        "members-only",
        "members only",
        "join this channel",
        "available to this channel's members",
        "premium only",
        "requires youtube premium",
    ]) {
        MEMBER
    } else if has(&["confirm your age", "age-restricted", "age verification"]) {
        AGE
    } else if [
        "sign in",
        "login required",
        "cookies are required",
        "use --cookies",
        "authentication required",
    ]
    .iter()
    .any(|x| s.contains(x))
    {
        LOGIN
    } else if has(&[
        "video is unavailable",
        "video unavailable",
        "http error 404",
        "video has been deleted",
        "broadcast is no longer available",
    ]) {
        UNAVAILABLE
    } else if s.contains("timed out")
        || s.contains("unable to download")
        || s.contains("connection refused")
    {
        NETWORK
    } else if s.contains("no space left") {
        DISK
    } else {
        default
    }
}

// The job belongs to this invocation only. Closing the handle also stops
// the standalone launcher's worker, Deno and FFmpeg when the user cancels.
#[cfg(windows)]
pub(crate) fn contain(child: &Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: job is uniquely owned, the child stays alive and both input
    // buffers are valid for these synchronous Win32 calls.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return Err(CHILD);
        }
        let owned = OwnedHandle::from_raw_handle(handle);
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(handle, child.as_raw_handle()) == 0
        {
            return Err(CHILD);
        }
        Ok(owned)
    }
}
fn drain(pipe: impl Read, tx: mpsc::Sender<String>, max: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut reader = BufReader::new(pipe);
    let mut line = vec![];
    loop {
        line.clear();
        if reader
            .by_ref()
            .take((max + 1) as u64)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        if let Some(data) = line.strip_prefix(b"OPVID_PROGRESS ").or_else(|| {
            (line.starts_with(b"out_time_us=") || line.starts_with(b"frame="))
                .then_some(line.as_slice())
        }) {
            if data.len() <= 512
                && let Ok(value) = std::str::from_utf8(data)
            {
                let _ = tx.send(value.trim().to_owned());
            }
        } else {
            bytes.extend_from_slice(&line[..line.len().min(max.saturating_sub(bytes.len()))]);
        }
    }
    Ok(bytes)
}
pub(crate) fn run(
    mut cmd: Command,
    token: &Control,
    secs: u64,
    error: &'static str,
    mut progress: impl FnMut(String),
) -> Result<Vec<u8>> {
    if token.cancelled() {
        return Err(CANCEL);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let browser = cmd.get_args().any(|a| a == "--cookies-from-browser");
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| CHILD)?;
    #[cfg(windows)]
    let job = contain(&child).inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    let (tx, rx) = mpsc::channel();
    let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let logger = tx.clone();
    let stdout = thread::spawn(move || drain(out, tx, 32 * 1024 * 1024));
    let stderr = thread::spawn(move || drain(err, logger, 256 * 1024));
    let start = Instant::now();
    let status = loop {
        for v in rx.try_iter() {
            progress(v)
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) if !token.cancelled() && start.elapsed() < Duration::from_secs(secs) => {
                thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break Err("Превышено время ожидания загрузки.");
            }
        }
    };
    #[cfg(windows)]
    drop(job);
    let out = stdout.join().map_err(|_| CHILD)?.map_err(|_| CHILD)?;
    let err = stderr.join().map_err(|_| CHILD)?.map_err(|_| CHILD)?;
    // A short transfer can finish between the last poll and try_wait.
    for value in rx.try_iter() {
        progress(value);
    }
    if token.cancelled() {
        return Err(CANCEL);
    }
    if !status?.success() {
        return Err(diagnostic(&err, error));
    }
    // Some yt-dlp versions only warn when the cookie jar is empty.
    // A warning about one individual cookie does not imply the jar is empty.
    if browser
        && String::from_utf8_lossy(&err)
            .to_lowercase()
            .contains("extracted 0 cookies")
    {
        return Err(PROFILE);
    }
    Ok(out)
}
pub(super) fn inspect(link: Link, access: Access, token: &Control) -> Result<Catalog> {
    let attempt = |a: &Access| {
        let dir = tempfile::tempdir().map_err(|_| DISK)?;
        let mut cmd = command(&link, a, dir.path())?;
        cmd.args([
            "--dump-single-json",
            "--simulate",
            "--skip-download",
            "--",
            link.url.as_str(),
        ]);
        let data = run(cmd, token, 100, INVALID, &|_| {})?;
        Catalog::parse(link.clone(), a.clone(), &data)
    };
    inspect_with(link.youtube, access, token, attempt).map_err(|error| source_error(&link, error))
}

fn inspect_with(
    youtube: bool,
    mut access: Access,
    token: &Control,
    mut attempt: impl FnMut(&Access) -> Result<Catalog>,
) -> Result<Catalog> {
    if token.cancelled() {
        return Err(CANCEL);
    }
    // As in Studio 1.0, a public video must not depend on the state of a browser.
    // The only possible second attempt uses the user's explicitly enabled source.
    let first = attempt(&Access::default());
    if token.cancelled() {
        return Err(CANCEL);
    }
    let reason = match first {
        Err(reason) if youtube && needs_account(reason) && MODES[1..].contains(&access.mode) => {
            reason
        }
        other => return other,
    };
    if access.mode == MODES[1] {
        access.mode = MODES[2];
    }
    if access.mode == MODES[3] && access.file.is_none() {
        return Err(FILE);
    }
    let result = attempt(&access);
    if token.cancelled() {
        return Err(CANCEL);
    }
    result.map_err(|error| {
        if unavailable(error) {
            public_error(error, LOGIN)
        } else if error == LOGIN && reason != LOGIN {
            reason
        } else {
            error
        }
    })
}
