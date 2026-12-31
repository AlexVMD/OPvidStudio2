//! One download can consist of independently reported video and audio streams.
//! Reserve the tail for muxing and verification. Nothing here runs on a timer.
use super::Stream;

pub(super) const TEMPLATE: &str = concat!(
    "download:OPVID_PROGRESS %(info.format_id)s %(progress.status)s ",
    "%(progress.downloaded_bytes)s %(progress.total_bytes)s ",
    "%(progress.total_bytes_estimate)s %(progress.fragment_index)s %(progress.fragment_count)s"
);
pub(super) const TRANSFER: usize = 85;
pub(super) const MUX: usize = TRANSFER + 1;
pub(super) const CHECK: usize = 95;
pub(super) const HASH: usize = 97;

struct Part<'a> {
    id: &'a str,
    weight: f64,
    fraction: f64,
}
pub(super) struct Meter<'a>(Vec<Part<'a>>);

fn number(value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.)
}

impl<'a> Meter<'a> {
    pub(super) fn new(streams: &[&'a Stream]) -> Self {
        // No reliable byte sizes for all tracks? Measure each stream independently.
        let weighted = streams.iter().all(|s| s.bytes.is_some());
        Self(
            streams
                .iter()
                .map(|s| Part {
                    id: s.id(),
                    weight: if weighted {
                        s.bytes.unwrap_or(1) as f64
                    } else {
                        1.
                    },
                    fraction: 0.,
                })
                .collect(),
        )
    }

    pub(super) fn update(&mut self, line: &str) -> Option<usize> {
        let mut fields = line.split_whitespace();
        let id = fields.next()?;
        let part = self.0.iter_mut().find(|p| p.id == id)?;
        let fraction = match fields.next()? {
            "finished" => 1.,
            "downloading" => {
                let bytes = fields.next().and_then(number);
                let total = fields.next().and_then(number);
                let estimate = fields.next().and_then(number);
                let value = if let (Some(done), Some(size)) = (bytes, total.or(estimate)) {
                    done / size
                } else {
                    number(fields.next()?)? / number(fields.next()?)?
                };
                value.min(0.9999)
            }
            _ => return None,
        };
        part.fraction = part.fraction.max(fraction);
        let total: f64 = self.0.iter().map(|p| p.weight).sum();
        let done: f64 = self.0.iter().map(|p| p.weight * p.fraction).sum();
        Some((TRANSFER as f64 * done / total) as usize)
    }
}

pub(super) fn frame(line: &str, total: Option<f64>) -> Option<usize> {
    let frames = number(line.strip_prefix("frame=")?.trim())?;
    Some(MUX + ((frames / total?).min(1.) * (CHECK - 1 - MUX) as f64) as usize)
}

pub(super) fn timestamp(line: &str, duration: f64, start: usize, end: usize) -> Option<usize> {
    if duration <= 0. || !duration.is_finite() {
        return None;
    }
    let us = number(line.strip_prefix("out_time_us=")?)?;
    let ratio = (us / 1_000_000. / duration).min(1.);
    Some(start + (ratio * (end - start) as f64) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stream(id: &str, size: Option<u64>) -> Stream {
        Stream::parse(&serde_json::json!({"format_id":id,"filesize":size,"ext":"mp4"})).unwrap()
    }
    #[test]
    fn separate_audio_never_restarts_video_progress() {
        let (video, audio) = (stream("v", Some(900)), stream("a", Some(100)));
        let mut m = Meter::new(&[&video, &audio]);
        assert_eq!(m.update("v downloading 450 900 NA NA NA"), Some(38));
        assert_eq!(m.update("v finished 900 900 NA NA NA"), Some(76));
        assert_eq!(m.update("a downloading 5 100 NA NA NA"), Some(76));
        assert_eq!(m.update("a downloading 50 NA 100 NA NA"), Some(80));
        assert_eq!(m.update("a downloading 10 100 NA NA NA"), Some(80));
        assert_eq!(m.update("a finished"), Some(TRANSFER));
    }
    #[test]
    fn unknown_sizes_wait_for_measured_data() {
        let (v, a) = (stream("v", None), stream("a", Some(20)));
        let mut m = Meter::new(&[&v, &a]);
        assert_eq!(m.update("v downloading 3 NA NA NA NA"), None);
        assert_eq!(m.update("other finished"), None);
        assert_eq!(m.update("v downloading 3 NA NA 4 8"), Some(21));
        assert_eq!(m.update("v finished"), Some(42));
        assert_eq!(m.update("v finished"), Some(42));
        assert_eq!(timestamp("out_time_us=5000000", 10., MUX, 94), Some(90));
        assert_eq!(timestamp("out_time_us=5000000", 0., MUX, 94), None);
        assert_eq!(timestamp("out_time_us=NA", 10., MUX, 94), None);
    }
}
