//! Child process launched by an MCP client. No desktop startup or profile lock.
#[path = "mcp/protocol.rs"]
mod protocol;
#[path = "mcp/resources.rs"]
mod resources;
#[path = "mcp/tools.rs"]
mod tools;

use std::io::{self, BufRead, Read, Write};
use std::process::ExitCode;

const MAX_LINE: usize = 1024 * 1024;

fn write_frame(output: &mut impl Write, frame: &serde_json::Value) -> io::Result<()> {
    serde_json::to_writer(&mut *output, frame)?;
    output.write_all(b"\n")?;
    output.flush()
}

fn read_frame(input: &mut impl BufRead) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    let len = input
        .by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', &mut line)?;
    if len > MAX_LINE && !line.ends_with(b"\n") {
        input.skip_until(b'\n')?;
    }
    Ok(line)
}

fn serve(mut output: impl Write) -> io::Result<()> {
    // Bounded lookahead lets a second request interrupt a long poll on this
    // same pipe. Keep all dispatch, rate limiting and writes on one thread.
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("mcp-stdin".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            loop {
                let frame = read_frame(&mut input);
                if frame.as_ref().is_ok_and(Vec::is_empty) {
                    break;
                }
                let failed = frame.is_err();
                if tx.send(frame).is_err() || failed {
                    break;
                }
            }
        })?;
    let mut session = protocol::Session::default();
    let mut pending = None;
    let mut first = true;
    while let Some(frame) = pending.take().or_else(|| rx.recv().ok()) {
        let line = frame?;
        // Some .NET Framework clients write the UTF-8 preamble when opening
        // stdin. Accept it only at byte zero, after enforcing the wire limit.
        let at_start = std::mem::take(&mut first);
        let response = if line.len() > MAX_LINE {
            protocol::too_large()
        } else {
            let line = if at_start {
                line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&line)
            } else {
                &line
            };
            let mut progress = Ok(());
            let response = session.receive(
                line,
                |notification| {
                    if progress.is_ok() {
                        progress = write_frame(&mut output, &notification);
                    }
                },
                || {
                    pending = rx.try_recv().ok();
                    pending.is_some()
                },
            );
            progress?;
            let Some(response) = response else { continue };
            if let Some(Ok(next)) = &pending
                && next.len() <= MAX_LINE
                && protocol::cancels(next, &response["id"])
            {
                pending = None;
                continue;
            }
            response
        };
        write_frame(&mut output, &response)?;
    }
    Ok(())
}

// A worker can outlive the stdio server. Redirecting its standard streams to
// NUL still lets CreateProcess inherit other inheritable handles to our pipes.
#[cfg(windows)]
fn detach_client_pipes() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{
        HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };

    for handle in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            // SAFETY: The process owns these standard handles. Only change
            // their inheritance bit, before any other threads are started.
            unsafe {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    detach_client_pipes();
    // Even an unexpected panic must not print a request or file contents.
    std::panic::set_hook(Box::new(|_| eprintln!("OPvid MCP: internal error")));
    let mut args = std::env::args_os().skip(1);
    let result = match (args.next(), args.next()) {
        (Some(arg), Some(version))
            if arg == "--opvid-update-probe"
                && version == env!("CARGO_PKG_VERSION")
                && args.next().is_none() =>
        {
            Ok(())
        }
        (None, None) => serve(io::stdout().lock()),
        (Some(arg), None) if arg == "--worker" => opvid2::mcp::jobs::worker(),
        _ => return ExitCode::FAILURE,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => {
            eprintln!("OPvid MCP: operation failed");
            ExitCode::FAILURE
        }
    }
}
