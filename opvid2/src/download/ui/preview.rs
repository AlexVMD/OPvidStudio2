use super::Link;
use iced::widget::image::Handle;

// Never follow an arbitrary thumbnail URL from a remote manifest. Link::parse
// has already validated the YouTube id and removed other query parameters.
pub(super) fn url(link: &Link) -> Option<String> {
    if !link.is_youtube() {
        return None;
    }
    let (_, id) = link.url.query_pairs().find(|(key, _)| key == "v")?;
    Some(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"))
}

pub(crate) fn load(url: String) -> Option<Vec<u8>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .ok()?;
    let bytes = runtime.block_on(fetch(url));
    runtime.shutdown_background();
    bytes
}
/// The stored picture is limited exactly like the downloaded one.
pub(crate) fn decode(bytes: &[u8]) -> Option<Handle> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    reader.limits(limits);
    let pic = reader.decode().ok()?.to_rgba8();
    Some(Handle::from_rgba(pic.width(), pic.height(), pic.into_raw()))
}

async fn fetch(url: String) -> Option<Vec<u8>> {
    let mut response = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .ok()?
        .get(url)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 512 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

#[cfg(test)]
#[test]
fn only_a_canonical_youtube_id_is_used() {
    assert_eq!(
        url(&Link::parse("https://youtu.be/jNQXAC9IVRw?x=test").unwrap()).as_deref(),
        Some("https://i.ytimg.com/vi/jNQXAC9IVRw/mqdefault.jpg")
    );
    assert!(url(&Link::parse("https://example.org/?v=jNQXAC9IVRw").unwrap()).is_none());
}
