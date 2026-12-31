//! Convert Whisper offsets to independent, ordered SRT cues.
use super::*;

type Cue = (u64, u64, String);

pub(super) fn parse_result(
    json: &[u8],
    silence: &[(u64, u64)],
    duration: u64,
) -> Result<(Document, Option<&'static str>)> {
    let data: Value = serde_json::from_slice(json).map_err(|_| BAD_RESULT)?;
    let segments = data["transcription"].as_array().ok_or(BAD_RESULT)?;
    let detected = data["result"]["language"]
        .as_str()
        .and_then(spoken_language);
    let mut cues = Vec::new();
    for seg in segments {
        let text = seg["text"]
            .as_str()
            .ok_or(BAD_RESULT)?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() {
            continue;
        }
        let offsets = &seg["offsets"];
        let mut start = offsets["from"].as_u64().ok_or(BAD_RESULT)?;
        let mut end = offsets["to"].as_u64().ok_or(BAD_RESULT)?.min(duration);
        if start >= duration || start >= end {
            return Err(BAD_RESULT);
        }
        // VAD may map the next phrase onto the end of the previous one.
        // Trim quiet margins only when a nonempty spoken interval remains.
        let first = silence.partition_point(|&(_, b)| b < start);
        for &(a, b) in &silence[first..] {
            if a > end {
                break;
            }
            if a <= start.saturating_add(150) && start < b && end.saturating_sub(b) > 100 {
                start = b;
            }
            if a.saturating_sub(start) > 100 && end <= b && end > a {
                end = a;
            }
        }
        cues.push((start, end, text));
    }
    resolve_overlaps(&mut cues, silence)?;
    document(cues, detected)
}

pub(super) fn document(
    cues: Vec<Cue>,
    detected: Option<&'static str>,
) -> Result<(Document, Option<&'static str>)> {
    let mut body = String::new();
    for (i, (start, end, text)) in cues.into_iter().enumerate() {
        let count = i + 1;
        body.push_str(&format!(
            "{count}\n{} --> {}\n{}\n\n",
            time(start).replace('.', ","),
            time(end).replace('.', ","),
            text.replace("-->", "→")
        ));
    }
    if body.is_empty() {
        return Err(NO_SPEECH);
    }
    Ok((
        Document::parse(body, Format::Srt).map_err(|_| BAD_RESULT)?,
        detected,
    ))
}

// A batch of words can share a single VAD interval. Dividing it once avoids
// repeatedly shortening the last word until its duration rounds to zero.
fn distribute(group: &mut [Cue], mut start: u64, end: u64) -> Result<()> {
    let count = group.len() as u64;
    let span = end.saturating_sub(start);
    if span < count {
        return Err(BAD_RESULT);
    }
    for (i, cue) in group.iter_mut().enumerate() {
        cue.0 = start;
        start += span / count + u64::from((i as u64) < span % count);
        cue.1 = start;
    }
    Ok(())
}

fn resolve_overlaps(cues: &mut [Cue], silence: &[(u64, u64)]) -> Result<()> {
    let mut previous: Option<&mut [Cue]> = None;
    for group in cues.chunk_by_mut(|a, b| a.1 == b.1) {
        let (mut start, end, _) = group[0];
        if group.len() > 1 && group.iter().any(|c| c.2.contains(' ')) {
            return Err(BAD_RESULT);
        }
        if let Some(prev) = previous {
            let to = prev[prev.len() - 1].1;
            start = start.max(to);
            // VAD may put the preceding word(s) wholly inside a pause.
            // Share the next audible interval only when it borders that pause.
            let i = silence.partition_point(|&(_, b)| b < to);
            if let Some(&(a, b)) = silence.get(i)
                && prev[0].0 >= a
                && b - to <= 250
                && start.abs_diff(b) <= 150
                && (160..=1500).contains(&end.saturating_sub(b))
                && !prev[0].2.contains(' ')
                && !group[0].2.contains(' ')
            {
                let chars = |words: &[Cue]| {
                    words
                        .iter()
                        .map(|c| c.2.chars().count() as u64)
                        .sum::<u64>()
                };
                let left = chars(prev);
                let span = end - b;
                let min = 80.max(prev.len() as u64);
                let right = 80.max(group.len() as u64);
                if min + right <= span {
                    let split = b + (span * left / (left + chars(group))).clamp(min, span - right);
                    distribute(prev, b, split)?;
                    start = split;
                }
            }
        }
        distribute(group, start, end)?;
        previous = Some(group);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turbo_identical_offsets_keep_both_words_and_the_next_overlap() {
        let data = serde_json::json!({
            "result": {"language": "ru"},
            "transcription": [
                {"text":" У","offsets":{"from":10020,"to":10120}},
                {"text":" входа","offsets":{"from":10020,"to":10120}},
                {"text":" стояла","offsets":{"from":10060,"to":10610}}
            ]
        });
        let (doc, lang) =
            parse_result(data.to_string().as_bytes(), &[(9135, 10021)], 10600).unwrap();
        let (srt, _) = doc.preview(Format::Srt).unwrap();
        assert_eq!(lang, Some("Русский"));
        assert!(srt.contains("00:00:10,020 --> 00:00:10,070\nУ"));
        assert!(srt.contains("00:00:10,070 --> 00:00:10,120\nвхода"));
        assert!(srt.contains("00:00:10,120 --> 00:00:10,600\nстояла"));
    }

    #[test]
    fn a_long_group_uses_only_its_remaining_window() {
        let mut cues = vec![(0, 1023, "before".into())];
        cues.extend((0..76).map(|i| (1000, 1100, i.to_string())));
        resolve_overlaps(&mut cues, &[]).unwrap();
        assert_eq!(cues[0].1, 1023);
        assert_eq!(cues[76].1, 1100);
        assert!(cues.windows(2).all(|w| w[0].1 == w[1].0 && w[1].0 < w[1].1));
    }

    #[test]
    fn move_the_whole_group_out_of_the_pause() {
        let mut cues = [
            (100, 200, "one".into()),
            (100, 200, "two".into()),
            (200, 900, "three".into()),
        ];
        resolve_overlaps(&mut cues, &[(0, 300)]).unwrap();
        assert_eq!(cues[0].0, 300);
        assert_eq!(cues[2].1, 900);
        assert!(cues.windows(2).all(|w| w[0].1 == w[1].0 && w[0].0 < w[0].1));
    }

    #[test]
    fn reject_backward_ends_or_too_little_space_for_all_words() {
        let mut backwards = [(0, 60, "one".into()), (10, 50, "two".into())];
        let mut short = [(0, 1, "one".into()), (0, 1, "two".into())];
        assert_eq!(resolve_overlaps(&mut backwards, &[]), Err(BAD_RESULT));
        assert_eq!(resolve_overlaps(&mut short, &[]), Err(BAD_RESULT));
    }
}
