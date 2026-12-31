//! Synchronous entry point for the model worker. Only the caller publishes and
//! verifies the final SHA-256. An interrupted file remains available for resume.
use opvid2::export::Control;
use reqwest::{Client, Response, StatusCode, Url, header, redirect, retry};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    pin::pin,
    time::{Duration, Instant},
};
use tokio::{runtime::Builder, time::timeout};

type Result<T> = std::result::Result<T, &'static str>;
const CANCEL: &str = "Загрузка модели отменена.";
const NETWORK: &str =
    "Не удалось получить файл модели. Проверьте подключение и повторите загрузку.";
const TIMEOUT: &str = "Сервер модели не отвечает. Повторите загрузку.";
const ADDRESS: &str = "Недопустимый адрес загрузки модели или перенаправление.";
const RANGE: &str = "Сервер вернул неверный диапазон байтов файла модели.";
const SIZE: &str = "Полученный размер файла модели не совпадает с ожидаемым.";
const DISK: &str = "Не удалось обновить файл модели. Проверьте доступ и свободное место.";
#[cfg(not(test))]
const IDLE: Duration = Duration::from_secs(60);
#[cfg(test)]
const IDLE: Duration = Duration::from_secs(2);

pub(crate) fn download(
    url: &str,
    file: &mut File,
    total: u64,
    token: &Control,
    progress: &mut dyn FnMut(u64),
) -> Result<()> {
    if token.cancelled() {
        return Err(CANCEL);
    }
    let have = file.metadata().map_err(|_| DISK)?.len();
    if total == 0 || have > total {
        return Err(SIZE);
    }
    progress(have);
    if token.cancelled() {
        return Err(CANCEL);
    }
    if have == total {
        return Ok(());
    }
    let url = Url::parse(url).map_err(|_| ADDRESS)?;
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|_| NETWORK)?;
    let result = runtime.block_on(async {
        let mut transfer = pin!(async {
            let mut response = fetch(url, have).await?;
            let start = check_headers(&response, have, total)?;
            receive(&mut response, file, start, have, total, token, progress).await
        });
        // Poll cancellation even while resolving DNS or waiting for a body frame.
        // Pin once: polling must neither restart the request nor reset its timeout.
        loop {
            if token.cancelled() {
                return Err(CANCEL);
            }
            if let Ok(result) = timeout(Duration::from_millis(50), transfer.as_mut()).await {
                return result;
            }
        }
    });
    // A cancelled system resolver can still be blocked on its own thread.
    runtime.shutdown_background();
    result
}

fn network(error: reqwest::Error) -> &'static str {
    if error.is_timeout() { TIMEOUT } else { NETWORK }
}

fn allowed(url: &Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    (url.scheme() == "https" && url.has_host())
        || (cfg!(test) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
}

async fn fetch(mut url: Url, have: u64) -> Result<Response> {
    let github = url.host_str() == Some("github.com");
    let client = Client::builder()
        .https_only(url.scheme() == "https")
        .no_proxy()
        .redirect(redirect::Policy::none())
        .referer(false)
        .retry(retry::never())
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(if url.scheme() == "https" {
            Duration::from_secs(60)
        } else {
            IDLE
        })
        .build()
        .map_err(network)?;
    for _ in 0..=8 {
        if !allowed(&url) || (github && !crate::updates::package::github_host(&url)) {
            return Err(ADDRESS);
        }
        let mut request = client
            .get(url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        if have != 0 {
            request = request.header(header::RANGE, format!("bytes={have}-"));
        }
        let response = request.send().await.map_err(network)?;
        match response.status().as_u16() {
            200 | 206 => return Ok(response),
            301 | 302 | 303 | 307 | 308 => {
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(ADDRESS)?;
                url = url.join(location).map_err(|_| ADDRESS)?;
            }
            416 => return Err(RANGE),
            401 | 403 => return Err("Сервер отказал в доступе к файлу модели."),
            404 => return Err("Файл модели не найден на сервере."),
            429 => return Err("Сервер ограничил частоту запросов. Повторите загрузку позже."),
            _ => return Err(NETWORK),
        }
    }
    Err(ADDRESS)
}

fn check_headers(response: &Response, have: u64, total: u64) -> Result<u64> {
    let headers = response.headers();
    if headers
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
    {
        return Err(SIZE);
    }
    let mut ranges = headers.get_all(header::CONTENT_RANGE).iter();
    let start = match response.status() {
        StatusCode::OK if ranges.next().is_none() => 0,
        StatusCode::PARTIAL_CONTENT if have != 0 => {
            let expected = format!("bytes {have}-{}/{total}", total - 1);
            let value = ranges.next().ok_or(RANGE)?;
            if !value.as_bytes().eq_ignore_ascii_case(expected.as_bytes())
                || ranges.next().is_some()
            {
                return Err(RANGE);
            }
            have
        }
        _ => return Err(RANGE),
    };
    for value in headers.get_all(header::CONTENT_LENGTH) {
        if value.to_str().ok().and_then(|n| n.parse::<u64>().ok()) != Some(total - start) {
            return Err(SIZE);
        }
    }
    Ok(start)
}

async fn receive(
    response: &mut Response,
    file: &mut File,
    mut pos: u64,
    mut prefix: u64,
    total: u64,
    token: &Control,
    progress: &mut dyn FnMut(u64),
) -> Result<()> {
    file.seek(SeekFrom::Start(pos)).map_err(|_| DISK)?;
    let mut scratch = vec![0u8; 64 * 1024];
    let mut last = None::<Instant>;
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if chunk.len() as u64 > total - pos {
            return Err(SIZE);
        }
        for bytes in chunk.chunks(scratch.len()) {
            if token.cancelled() {
                return Err(CANCEL);
            }
            // A 200 in reply to Range starts at byte zero. Compare the old prefix
            // as we go, retaining it if the connection drops before we catch up.
            let mut skip = prefix.saturating_sub(pos).min(bytes.len() as u64) as usize;
            if skip != 0 {
                file.read_exact(&mut scratch[..skip]).map_err(|_| DISK)?;
                if scratch[..skip] != bytes[..skip] {
                    file.seek(SeekFrom::Start(pos)).map_err(|_| DISK)?;
                    file.set_len(pos).map_err(|_| DISK)?;
                    prefix = pos;
                    skip = 0;
                }
            }
            file.write_all(&bytes[skip..]).map_err(|_| DISK)?;
            pos += bytes.len() as u64;
            if pos > prefix
                && pos < total
                && last.is_none_or(|t| t.elapsed() >= Duration::from_millis(80))
            {
                progress(pos);
                last = Some(Instant::now());
            }
        }
    }
    if token.cancelled() {
        return Err(CANCEL);
    }
    if pos != total || file.metadata().map_err(|_| DISK)?.len() != total {
        return Err(SIZE);
    }
    progress(total);
    if token.cancelled() {
        return Err(CANCEL);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
