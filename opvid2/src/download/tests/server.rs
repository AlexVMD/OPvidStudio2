//! Test-only loopback server for scripts/download-fixtures.ps1.
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

type Files = HashMap<String, (&'static str, Vec<u8>)>;

pub(super) struct Server {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    #[cfg(feature = "desktop")]
    pub(super) fn start() -> Self {
        Self::start_with(fixtures())
    }

    // Serve the exact bytes checked by the caller. No second read or other endpoints.
    pub(super) fn compatible(bytes: Vec<u8>) -> Self {
        Self::start_with(Files::from([(
            "/compatible.mp4".to_owned(),
            ("video/mp4", bytes),
        )]))
    }

    pub(super) fn paced(bytes: Vec<u8>) -> Self {
        Self::start_with(Files::from([(
            "/paced.mp4".to_owned(),
            ("video/mp4", bytes),
        )]))
    }

    fn start_with(files: Files) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let worker = thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // A probe may close after reading only the response headers.
                        let _ = serve(stream, &files);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::park_timeout(Duration::from_millis(5));
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => panic!("Fixture server: {e}"),
                }
            }
        });
        Self {
            address,
            stopping,
            worker: Some(worker),
        }
    }

    pub(super) fn url(&self, name: &str) -> String {
        format!("http://{}/{}", self.address, name.trim_start_matches('/'))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

// Request paths are lookup keys only. No client-supplied value reaches the filesystem.
#[cfg(feature = "desktop")]
fn fixtures() -> Files {
    use std::{fs, path::Path};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/qa06/media");
    let mut files = Files::new();
    let mut add = |name: &str, mime: &'static str| {
        let path = dir.join(name);
        assert!(
            path.symlink_metadata().is_ok_and(|meta| meta.is_file()),
            "Missing {name}. Run scripts/download-fixtures.ps1 first."
        );
        files.insert(format!("/{name}"), (mime, fs::read(path).unwrap()));
    };
    add("manifest.mpd", "application/dash+xml");
    add("clip.part.01.mp4", "video/mp4");
    add("page.html", "text/html; charset=utf-8");
    add("cover.jpg", "image/jpeg");
    add("captions.ru.vtt", "text/vtt; charset=utf-8");
    for stream in 0..4 {
        add(&format!("init-stream{stream}.m4s"), "video/iso.segment");
        // AAC encoder padding can generate an extra segment on some FFmpeg builds.
        for n in 1..=8 {
            let name = format!("chunk-stream{stream}-{n:05}.m4s");
            if !dir.join(&name).is_file() {
                break;
            }
            add(&name, "video/iso.segment");
        }
    }
    files
}

fn serve(mut stream: TcpStream, files: &Files) -> io::Result<()> {
    // On Windows an accepted socket inherits the listener's nonblocking mode.
    stream.set_nonblocking(false)?;
    let timeout = Some(Duration::from_secs(1));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut input = BufReader::new((&stream).take(16 * 1024));
    let mut line = String::new();
    input.read_line(&mut line)?;
    let mut parts = line.split_ascii_whitespace();
    let method = parts.next().unwrap_or_default();
    let key = parts.next().unwrap_or_default().split('?').next().unwrap();
    let mut header = String::new();
    loop {
        header.clear();
        if input.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
    }
    if !matches!(method, "GET" | "HEAD") {
        return stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nAllow: GET, HEAD\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let Some((mime, bytes)) = files.get(key) else {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    )?;
    if method == "GET" {
        if key == "/paced.mp4" {
            // Make yt-dlp issue intermediate samples even on a fast loopback connection.
            for chunk in bytes.chunks(4096) {
                stream.write_all(chunk)?;
                thread::sleep(Duration::from_millis(65));
            }
        } else {
            stream.write_all(bytes)?;
        }
    }
    Ok(())
}
