//! Worker-only metadata requests. Upstream tags never select an installation URL.
use iced::futures::future::join;
use opvid2::export::Control;
use reqwest::{Client, StatusCode, Url, header, redirect, retry};
use std::{pin::pin, time::Duration};
use tokio::{runtime::Builder, time::timeout};

const MAX: usize = 2 * 1024 * 1024;
const STOP: &str = "Проверка обновлений отменена.";
const ADDRESS: &str = "Недопустимый адрес каталога обновлений.";
pub(super) const NOT_PUBLISHED: &str = "Канал OPvid ещё не опубликован или временно недоступен.";
pub(super) const NETWORK: &str = "Не удалось получить сведения об обновлениях.";
const SIZE: &str = "Размер ответа превышает 2 МиБ.";

fn run<T>(
    token: &Control,
    task: impl Future<Output = Result<T, &'static str>>,
) -> Result<T, &'static str> {
    if token.cancelled() {
        return Err(STOP);
    }
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|_| NETWORK)?;
    let result = runtime.block_on(async {
        let mut task = pin!(task);
        loop {
            if token.cancelled() {
                break Err(STOP);
            }
            if let Ok(result) = timeout(Duration::from_millis(50), task.as_mut()).await {
                break result;
            }
        }
    });
    runtime.shutdown_background();
    if token.cancelled() { Err(STOP) } else { result }
}

async fn fetch(address: &str) -> Result<Vec<u8>, &'static str> {
    let url = Url::parse(address).map_err(|_| ADDRESS)?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err(ADDRESS);
    }
    let github = url.host_str() == Some("github.com");
    let client = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(redirect::Policy::custom(move |attempt| {
            if github && attempt.previous().len() < 5 && super::package::github_host(attempt.url())
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .referer(false)
        .retry(retry::never())
        .user_agent("OPvid2")
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| NETWORK)?;
    let mut response = client
        .get(url)
        .header(header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|_| NETWORK)?;
    if github && response.status() == StatusCode::NOT_FOUND {
        return Err(NOT_PUBLISHED);
    }
    if response.status() != StatusCode::OK || response.headers().contains_key(header::CONTENT_RANGE)
    {
        return Err(NETWORK);
    }
    if response.content_length().is_some_and(|n| n > MAX as u64) {
        return Err(SIZE);
    }
    let mut body = Vec::new();
    while let Some(part) = response.chunk().await.map_err(|_| NETWORK)? {
        if part.len() > MAX - body.len() {
            return Err(SIZE);
        }
        body.extend_from_slice(&part);
    }
    Ok(body)
}

pub(super) fn catalog(url: &str, token: &Control) -> Result<Vec<u8>, &'static str> {
    run(token, fetch(url))
}

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn stable(bytes: &[u8], deno: bool) -> Option<String> {
    let release: Release = serde_json::from_slice(bytes).ok()?;
    if release.draft || release.prerelease || release.tag_name.len() > 33 {
        return None;
    }
    let raw = release.tag_name.as_str();
    let tag = if deno { raw.strip_prefix('v')? } else { raw };
    let mut parts = tag.split('.');
    let (a, b, c) = (parts.next()?, parts.next()?, parts.next()?);
    let number = |s: &str| s.parse::<u32>().is_ok_and(|n| n.to_string() == s);
    let valid = if deno {
        [a, b, c].into_iter().all(number) && parts.next().is_none()
    } else {
        let year = a.parse::<u32>().ok()?;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let last = match b {
            "02" => 28 + u8::from(leap),
            "04" | "06" | "09" | "11" => 30,
            "01" | "03" | "05" | "07" | "08" | "10" | "12" => 31,
            _ => return None,
        };
        a.len() == 4
            && number(a)
            && c.len() == 2
            && c.bytes().all(|n| n.is_ascii_digit())
            && (1..=last).contains(&c.parse::<u8>().ok()?)
            && parts.next().is_none_or(number)
            && parts.next().is_none()
    };
    valid.then(|| tag.to_owned())
}

pub(super) fn upstream(token: &Control) -> [Option<String>; 2] {
    run(token, async {
        let (yt, deno) = join(
            fetch("https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest"),
            fetch("https://api.github.com/repos/denoland/deno/releases/latest"),
        )
        .await;
        Ok([
            yt.ok().and_then(|b| stable(&b, false)),
            deno.ok().and_then(|b| stable(&b, true)),
        ])
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_tags_only() {
        let parse = |s: &str, deno| {
            let json = serde_json::json!({"tag_name":s,"draft":false,"prerelease":false});
            stable(json.to_string().as_bytes(), deno)
        };
        assert_eq!(parse("v2.9.10", true).as_deref(), Some("2.9.10"));
        for tag in ["2026.12.12", "2024.02.29.1"] {
            assert_eq!(parse(tag, false).as_deref(), Some(tag));
        }
        for tag in ["2025.02.29", "2024.02.29.1.2", "2024.2.01", "2024.02.+1"] {
            assert!(parse(tag, false).is_none());
        }
        for tag in ["2.1.0", "v01.1.0", "v1.2.3-rc1", "v1.2.3.4"] {
            assert!(parse(tag, true).is_none());
        }
        let early = br#"{"tag_name":"v1.2.3","draft":false,"prerelease":true}"#;
        assert!(stable(early, true).is_none());
    }

    #[test]
    fn rejects_before_connecting() {
        let token = Control::default();
        for url in ["http://example.invalid", "https://a:b@example.invalid"] {
            assert_eq!(catalog(url, &token), Err(ADDRESS));
        }
        token.cancel();
        assert_eq!(catalog("https://example.invalid", &token), Err(STOP));
        assert_eq!(upstream(&token), [None, None]);
    }

    #[test]
    #[ignore = "requires live GitHub release metadata"]
    fn live_upstream() {
        assert!(upstream(&Control::default()).iter().all(Option::is_some));
    }
}
