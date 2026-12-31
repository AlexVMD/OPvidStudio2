//! Local IPC on Windows. One request per connection, no socket and no retry
//! after sending: losing a reply must not run a translation twice.
use super::operations::{BUSY, Request};
use serde_json::Value;
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::*;

const MARKER: &str = "mcp.host";
const MAX: usize = 1024 * 1024;
pub(super) type Reply = Result<Value, String>;

fn name(id: u128) -> String {
    format!(r"\\.\pipe\opvid2-{id:032x}")
}

fn send(file: &mut File, value: &impl serde::Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    file.write_all(&(bytes.len() as u32).to_le_bytes())?;
    file.write_all(&bytes)
}
fn read<T: serde::de::DeserializeOwned>(file: &mut File) -> io::Result<T> {
    let mut size = [0; 4];
    file.read_exact(&mut size)?;
    let len = u32::from_le_bytes(size) as usize;
    if len > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub(super) fn forward(root: &Path, request: &Request) -> Reply {
    let mut key = [0; 16];
    let marker = root.join(MARKER);
    let accessible = std::fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file() && m.len() == 16);
    if !accessible {
        return Err(BUSY.into());
    }
    File::open(marker)
        .and_then(|mut f| f.read_exact(&mut key))
        .map_err(|_| BUSY)?;
    let mut file = File::options()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_ANONYMOUS | SECURITY_SQOS_PRESENT)
        .open(name(u128::from_le_bytes(key)))
        .map_err(|_| BUSY)?;
    send(&mut file, request)
        .and_then(|_| read(&mut file))
        .map_err(|_| "Связь с OPvid прервана. Проверьте историю перед повтором.")?
}

#[cfg(feature = "desktop")]
pub(super) fn serve(
    root: &Path,
    mut dispatch: impl FnMut(Request) -> Option<Reply>,
) -> io::Result<()> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE},
        System::Pipes::*,
    };
    let mut key = [0; 16];
    getrandom::fill(&mut key).map_err(|_| io::ErrorKind::Other)?;
    let path: Vec<_> = name(u128::from_le_bytes(key))
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: path is terminated, default security descriptor, synchronous pipe.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            1000,
            std::ptr::null(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the private server handle is owned once, until the worker exits.
    let mut file = unsafe { File::from_raw_handle(handle) };
    let mut marker = tempfile::NamedTempFile::new_in(root)?;
    marker.write_all(&key)?;
    marker.persist(root.join(MARKER)).map_err(|e| e.error)?;
    loop {
        // SAFETY: file keeps handle live across connect, flush and disconnect.
        if unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) } == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) {
                return Err(e);
            }
        }
        if let Ok(req) = read(&mut file) {
            let Some(reply) = dispatch(req) else {
                return Ok(());
            };
            if send(&mut file, &reply).is_ok() {
                // SAFETY: wait until the peer can read the response before disconnect.
                unsafe { FlushFileBuffers(handle) };
            }
        }
        // SAFETY: the connection is no longer used after this point.
        unsafe { DisconnectNamedPipe(handle) };
    }
}
