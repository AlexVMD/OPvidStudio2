use super::*;

pub(super) fn canonical(s: &str) -> Result<String> {
    const BAD: &str = "Нужна HTTPS-ссылка YouTube на одно видео.";
    let id = [
        "https://www.youtube.com/watch?v=",
        "https://youtube.com/watch?v=",
        "https://m.youtube.com/watch?v=",
        "https://www.youtube.com/live/",
        "https://youtu.be/",
        "https://www.youtube.com/shorts/",
    ]
    .iter()
    .find_map(|prefix| s.strip_prefix(*prefix))
    .ok_or(BAD)?;
    let (id, params) = id.split_at_checked(11).ok_or(BAD)?;
    if !params.is_empty() {
        let separator = if s.contains("/watch?v=") { '&' } else { '?' };
        for part in params.strip_prefix(separator).ok_or(BAD)?.split('&') {
            let (key, value) = part.split_once('=').ok_or(BAD)?;
            if !matches!(key, "si" | "t" | "start" | "feature" | "pp")
                || value.is_empty()
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'%'))
            {
                return Err(BAD);
            }
        }
    }
    if id.len() != 11
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(BAD);
    }
    Ok(format!("https://www.youtube.com/watch?v={id}"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_canonical_youtube_video_ids_reach_the_inspector() {
        assert!(
            crate::download::Link::parse(&canonical("https://youtu.be/Abcd_1234-x").unwrap())
                .unwrap()
                .is_youtube()
        );
        for shared in [
            "https://youtu.be/Abcd_1234-x?si=test&t=12",
            "https://www.youtube.com/watch?v=Abcd_1234-x&t=20s",
        ] {
            assert_eq!(
                canonical(shared).unwrap(),
                "https://www.youtube.com/watch?v=Abcd_1234-x"
            );
        }
        for invalid in [
            "http://youtu.be/Abcd_1234-x",
            "https://youtu.be/Abcd_1234-x#id",
            "https://youtu.be/Abcd_1234-x?si=x&v=aaaaaaaaaaa",
            "https://www.youtube.com/watch?v=Abcd_1234-x&list=x",
            "https://www.youtube.com/watch?v=Abcd_1234-%",
            "https://youtube.com.example.org/watch?v=Abcd_1234-x",
            "https://test@youtu.be/Abcd_1234-x",
            "https://localhost/Abcd_1234-x",
        ] {
            assert!(canonical(invalid).is_err());
        }
    }
}
