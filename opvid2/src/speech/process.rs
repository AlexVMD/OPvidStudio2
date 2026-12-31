use super::{CANCEL, Result};
use opvid2::export::Control;
use std::{
    io::{self, BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub(super) fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

// Drain both pipes while polling cancellation. Never store external logs or
// pass untrusted filenames through a command interpreter.
pub(super) fn run(
    mut cmd: Command,
    token: &Control,
    seconds: u64,
    error: &'static str,
    mut line: impl FnMut(&str),
) -> Result<Vec<u8>> {
    if token.cancelled() {
        return Err(CANCEL);
    }
    let mut child = cmd.spawn().map_err(|_| error)?;
    let mut output = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let stdout = thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        (&mut output).take(4 * 1024 * 1024).read_to_end(&mut data)?;
        io::copy(&mut output, &mut io::sink())?;
        Ok(data)
    });
    let diag = thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut v = Vec::new();
        while let Ok(n) = reader.read_until(b'\n', &mut v) {
            if n == 0 {
                break;
            }
            if v.starts_with(b"[silencedetect") || v.starts_with(b"whisper_") {
                let _ = tx.send(String::from_utf8_lossy(&v).into_owned());
            }
            v.clear();
        }
    });
    let start = Instant::now();
    let status = loop {
        for s in rx.try_iter() {
            line(&s)
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if !token.cancelled() && start.elapsed() < Duration::from_secs(seconds) => {
                thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if token.cancelled() {
                    CANCEL
                } else {
                    "Превышено время обработки медиа."
                });
            }
        }
    };
    diag.join().map_err(|_| error)?;
    for s in rx {
        line(&s)
    }
    let data = stdout.join().map_err(|_| error)?.map_err(|_| error)?;
    if token.cancelled() {
        return Err(CANCEL);
    }
    if !status.success() {
        return Err(error);
    }
    Ok(data)
}
