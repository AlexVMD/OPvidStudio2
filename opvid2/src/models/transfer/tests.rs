use super::*;
use std::{
    io::{BufRead, BufReader, ErrorKind},
    net::{TcpListener, TcpStream},
    thread,
};

struct Attempt {
    result: Result<()>,
    bytes: Vec<u8>,
    progress: Vec<u64>,
}

fn attempt(url: &str, initial: &[u8], total: u64, token: &Control) -> Attempt {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(initial).unwrap();
    file.rewind().unwrap(); // Deliberately not positioned at the append offset.
    let mut progress = Vec::new();
    let result = download(url, &mut file, total, token, &mut |n| progress.push(n));
    file.rewind().unwrap();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    Attempt {
        result,
        bytes,
        progress,
    }
}

fn serve<T>(handle: impl FnOnce(&str, &mut TcpStream) + Send, run: impl FnOnce(&str) -> T) -> T {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/model?private-marker",
        listener.local_addr().unwrap()
    );
    listener.set_nonblocking(true).unwrap();
    thread::scope(|scope| {
        scope.spawn(move || {
            let start = Instant::now();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e)
                        if e.kind() == ErrorKind::WouldBlock
                            && start.elapsed() < Duration::from_secs(6) =>
                    {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("No local test connection: {e}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(6)))
                .unwrap();
            let mut headers = String::new();
            let mut reader = BufReader::new(&socket);
            while !headers.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut headers).unwrap() > 0 && headers.len() < 8192);
            }
            let request = headers.to_ascii_lowercase();
            assert!(request.starts_with("get /model?private-marker "));
            assert!(request.contains("\r\naccept-encoding: identity\r\n"));
            for private in ["authorization:", "cookie:", "referer:"] {
                assert!(!request.contains(private));
            }
            handle(&request, &mut socket);
        });
        run(&url)
    })
}

fn reply(initial: &[u8], total: u64, raw: &str) -> Attempt {
    serve(
        |request, socket| {
            if initial.is_empty() {
                assert!(!request.contains("\r\nrange:"));
            } else {
                assert!(request.contains(&format!("\r\nrange: bytes={}-\r\n", initial.len())));
            }
            socket.write_all(raw.as_bytes()).unwrap();
        },
        |url| attempt(url, initial, total, &Control::default()),
    )
}

#[test]
fn resumes_at_file_size_and_preserves_range_across_redirect() {
    let done = serve(
        |request, socket| {
            assert!(request.contains("\r\nrange: bytes=3-\r\n"));
            socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\n\r\ndef").unwrap();
        },
        |url| {
            reply(
                b"abc",
                6,
                &format!("HTTP/1.1 302 Found\r\nLocation: {url}\r\nContent-Length: 0\r\n\r\n"),
            )
        },
    );
    assert_eq!(done.result, Ok(()));
    assert_eq!(done.bytes, b"abcdef");
    assert_eq!(done.progress.first(), Some(&3));
    assert_eq!(done.progress.last(), Some(&6));
    assert!(done.progress.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn full_response_replaces_stale_prefix_without_duplicating_matching_bytes() {
    for initial in [&b""[..], b"abc", b"axc", b"zzzzz"] {
        let done = reply(
            initial,
            6,
            "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nabcdef",
        );
        assert_eq!(done.result, Ok(()));
        assert_eq!(done.bytes, b"abcdef");
        assert_eq!(done.progress.first(), Some(&(initial.len() as u64)));
        assert_eq!(done.progress.last(), Some(&6));
        assert!(done.progress.iter().all(|p| *p <= 6));
    }
    let interrupted = reply(b"abcd", 6, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nab");
    assert_eq!(interrupted.result, Err(SIZE));
    assert_eq!(interrupted.bytes, b"abcd");
}

#[test]
fn invalid_status_ranges_and_lengths_do_not_touch_the_prefix() {
    for raw in [
        "206 Partial Content\r\nContent-Length: 3",
        "206 Partial Content\r\nContent-Range: bytes 2-5/6",
        "206 Partial Content\r\nContent-Range: bytes 3-4/6",
        "206 Partial Content\r\nContent-Range: bytes 3-5/7",
        "206 Partial Content\r\nContent-Range: bytes 3-5/*",
        "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 2",
        "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Range: bytes 3-5/6",
        "200 OK\r\nContent-Length: 4",
        "200 OK\r\nContent-Range: bytes 3-5/6",
        "200 OK\r\nContent-Encoding: gzip",
        "416 Range Not Satisfiable\r\nContent-Range: bytes */6",
        "403 Forbidden",
        "404 Not Found",
        "500 Internal Server Error",
        "302 Found\r\nLocation: http://user:password@127.0.0.1/filename",
        "302 Found\r\nLocation: file:///C:/model",
    ] {
        let failed = reply(
            b"abc",
            6,
            &format!("HTTP/1.1 {raw}\r\nConnection: close\r\n\r\ndef"),
        );
        let error = failed.result.unwrap_err();
        assert!(
            !error.contains("private-marker")
                && !error.contains("http")
                && !error.contains("password")
        );
        assert_eq!(failed.bytes, b"abc", "{raw}");
    }
    let unexpected = reply(
        b"",
        3,
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/3\r\n\r\nabc",
    );
    assert_eq!(unexpected.result, Err(RANGE));
    assert!(unexpected.bytes.is_empty());
}

#[test]
fn streaming_counts_payload_instead_of_trusting_a_missing_length() {
    let good = reply(
        b"",
        6,
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n",
    );
    assert_eq!(good.result, Ok(()));
    assert_eq!(good.bytes, b"abcdef");
    let too_long = reply(
        b"abc",
        6,
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nTransfer-Encoding: chunked\r\n\r\n4\r\ndefg\r\n0\r\n\r\n",
    );
    assert_eq!(too_long.result, Err(SIZE));
    assert!(too_long.bytes.starts_with(b"abc") && too_long.bytes.len() <= 6);
    let short = reply(
        b"abc",
        6,
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nConnection: close\r\n\r\nde",
    );
    assert_eq!(short.result, Err(SIZE));
    assert_eq!(short.bytes, b"abcde");
}

#[test]
fn complete_oversized_and_cancelled_files_skip_the_request() {
    let control = Control::default();
    let done = attempt("never sent", b"done", 4, &control);
    assert_eq!(done.result, Ok(()));
    assert_eq!(done.progress, [4]);
    let oversized = attempt("never sent", b"extra", 2, &control);
    assert_eq!(oversized.result, Err(SIZE));
    assert_eq!(oversized.bytes, b"extra");
    assert!(control.cancel());
    assert_eq!(attempt("never sent", b"x", 2, &control).result, Err(CANCEL));
}

fn expect_disconnect(socket: &mut TcpStream) {
    match socket.read(&mut [0]) {
        Ok(0) => (),
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        other => panic!("The stalled connection was not closed: {other:?}"),
    }
}

#[test]
fn cancellation_interrupts_stalled_headers_and_body() {
    for send_body in [false, true] {
        let token = &Control::default();
        let (saved, ready) = std::sync::mpsc::channel();
        let mut file = tempfile::tempfile().unwrap();
        let result = serve(
            move |_, socket| {
                if send_body {
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\na")
                        .unwrap();
                    ready.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                token.cancel();
                expect_disconnect(socket);
            },
            |url| {
                download(url, &mut file, 6, token, &mut |n| {
                    if n == 1 {
                        saved.send(()).unwrap();
                    }
                })
            },
        );
        assert_eq!(result, Err(CANCEL));
        assert_eq!(file.metadata().unwrap().len(), u64::from(send_body));
    }
}

#[test]
fn idle_deadline_applies_to_an_unfinished_response() {
    let stalled = serve(
        |_, socket| {
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nabc")
                .unwrap();
            expect_disconnect(socket);
        },
        |url| attempt(url, b"", 6, &Control::default()),
    );
    assert_eq!(stalled.result, Err(TIMEOUT));
    assert_eq!(stalled.bytes, b"abc");
}
