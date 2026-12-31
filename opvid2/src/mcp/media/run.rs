//! Only resume a chain reached from the tracked engine ticket. A basename
//! collision alone is never evidence that an earlier output belongs to us.
use super::*;
use crate::{
    diagnostics::Area,
    profile::{Job, Status},
};
use sha2::{Digest, Sha256};
use std::cell::Cell;

pub(super) const CANCEL: &str = "Задача отменена.";
const STALE: &str = "Предыдущий результат изменился или недоступен. Проверьте папку и историю.";
const PAID: &str = "Автоматическое повторение облачного перевода запрещено.";

fn digest(path: &Path, token: &Control) -> Result<[u8; 32]> {
    let mut file = std::fs::File::open(path).map_err(|_| STALE)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        if token.cancelled() {
            return Err(CANCEL);
        }
        let n = file.read(&mut buf).map_err(|_| STALE)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().into())
}

// The tracker persists a hash only. Include the complete pinned local file
// and the effective defaults that are not represented by explicit arguments.
pub(super) fn signature(
    name: &str,
    args: &Value,
    input: Option<&Path>,
    prefs: &Preferences,
    token: &Control,
    revision: Option<[u8; 32]>,
) -> Result<Vec<u8>> {
    let hash = input.map(|path| digest(path, token)).transpose()?;
    let mut data = vec![json!(1), json!(name), args.clone(), json!(hash)];
    if let Some(path) = input {
        data.push(json!(path.to_str().ok_or(INVALID)?));
    }
    if matches!(name, "transcribe" | "run_pipeline") {
        let output = Path::new(text(args, "output")?);
        let fmt = format(args, input.map(|_| output))?;
        let speech = speech_settings(args, prefs, fmt)?;
        data.push(json!([
            speech.model,
            speech.engine,
            speech.unit,
            speech.threads
        ]));
    }
    if args["translator"] == "profile" {
        let cfg = prefs.translator();
        data.push(json!([
            cfg.provider.tag(),
            cfg.model,
            cfg.style,
            cfg.shared,
            cfg.effort.key(),
            revision
        ]));
    }
    serde_json::to_vec(&data).map_err(|_| INVALID)
}

fn stage(ticket: &Ticket) -> &'static str {
    match ticket.area {
        Area::Download => "download",
        Area::Convert => "convert",
        Area::Speech => "transcribe",
        Area::Translate => "translate",
        _ => "export",
    }
}

fn next(
    q: &mut Queue,
    ws: &Workspace,
    track: Option<&Tracker>,
    id: i64,
    auth: &Authorization,
) -> Result<Option<Ticket>> {
    if track.is_some_and(Tracker::cancelled) {
        return Err(CANCEL);
    }
    let recipe = q.job(id).and_then(|j| j.next.as_ref()).ok_or(STALE)?;
    if [&recipe.transcript, &recipe.translated]
        .into_iter()
        .flatten()
        .any(|d| ws.folder_for(&d.join("child")).is_err())
        || recipe
            .translation
            .as_ref()
            .is_some_and(|cfg| !auth.allows(cfg))
    {
        return Err(DENIED);
    }
    let prep = q.begin(id).ok_or(STALE)?;
    if let Some(t) = track {
        t.watch(prep.token.clone());
    }
    // Always hand preparation back to the queue, including cancellation and
    // validation failure, so that the exclusive preparation slot is released.
    let prepared = prep.execute().and_then(|item| {
        if let Some(child) = &item {
            let dest = &child.snapshot.destination;
            if let Some(cfg) = &child.snapshot.translation
                && cfg.engine().is_none()
            {
                if !auth.allows(cfg) {
                    return Err(DENIED);
                }
                let crate::engine::Input::Document(doc) = &child.input else {
                    return Err(DENIED);
                };
                cloud_budget(doc, auth.limit, cfg)?;
            }
            if ws.folder_for(dest)?.output(basename(dest)?)? != *dest {
                return Err(INVALID);
            }
        }
        Ok(item)
    });
    q.accept_instruction(
        id,
        prepared,
        |cfg| auth.allows(cfg),
        auth.custom.as_ref().map(|(s, r)| (*r, s.expose())),
    )
    .map_err(|_| {
        if track.is_some_and(Tracker::cancelled) {
            CANCEL
        } else {
            "Не удалось подготовить следующий этап. Предыдущий результат сохранён."
        }
    })
}

fn step(
    q: &mut Queue,
    track: Option<&Tracker>,
    ticket: &Ticket,
    install_speech: bool,
) -> Result<crate::engine::Completion> {
    let stage = stage(ticket);
    if let Some(t) = track {
        if let Err(reason) = t.start(ticket, stage) {
            q.cancel(ticket.id);
            return Err(reason);
        }
        if t.cancelled() {
            q.cancel(ticket.id);
            return Err(CANCEL);
        }
    }
    let last = Cell::new(0usize);
    let preparing = Cell::new(false);
    let report = |p: crate::models::Progress| {
        preparing.set(true);
        // Silero is a small prerequisite. Reserve the rest of the range for Whisper.
        let pct = match p.phase {
            _ if p.is_silero() => p.percent() / 100,
            crate::models::Phase::Download => p.percent() * 30 / 100,
            _ => 30 + p.percent() * 5 / 100,
        };
        last.set(last.get().max(pct));
        if let Some(t) = track {
            t.progress(last.get(), 100);
        }
    };
    q.run_next_with_models(
        |_, done, total| {
            if let Some(t) = track {
                if stage == "download" {
                    // yt-dlp restarts its counter for each stream. The engine
                    // reserves 91 for muxing and 95 for final verification.
                    let pct = last.get().max(done.min(95));
                    last.set(pct);
                    t.progress(pct, 100);
                } else if preparing.get() {
                    t.progress(35 + done.min(100) * 65 / 100, 100);
                } else {
                    t.progress(done, total);
                }
            }
        },
        if install_speech { Some(&report) } else { None },
    )
    .filter(|result| result.id == ticket.id)
    .ok_or_else(|| {
        if track.is_some_and(Tracker::cancelled) {
            CANCEL
        } else {
            FAILED
        }
    })
}

struct Chain {
    root: i64,
    artifacts: Vec<String>,
}
impl Chain {
    fn execute(
        mut self,
        q: &mut Queue,
        ws: &Workspace,
        track: Option<&Tracker>,
        mut current: Option<Ticket>,
        auth: &Authorization,
    ) -> Result<Value> {
        while let Some(ticket) = current {
            let finished = step(q, track, &ticket, auth.install_speech)?;
            let path = finished.result.map_err(|_| {
                if track.is_some_and(Tracker::cancelled) {
                    CANCEL
                } else if self.artifacts.is_empty() {
                    FAILED
                } else {
                    "Не удалось выполнить следующий этап. Предыдущий результат сохранён."
                }
            })?;
            let name = basename(&path)?;
            if (track.is_some() || finished.has_next)
                && ws.folder_for(&path)?.artifact(name)? != path
            {
                return Err(STALE);
            }
            if let Some(t) = track {
                t.published(ticket.id, &path, q.result_hash(ticket.id).ok_or(STALE)?)?;
                t.progress(100, 100);
            }
            self.artifacts.push(name.to_owned());
            if track.is_some_and(Tracker::cancelled) {
                return Err(CANCEL);
            }
            if !finished.has_next {
                break;
            }
            current = next(q, ws, track, ticket.id, auth)?;
        }
        Ok(json!({"job_id":self.root,"status":"done","artifacts":self.artifacts}))
    }
}

pub(super) fn execute(
    q: &mut Queue,
    ws: &Workspace,
    track: Option<&Tracker>,
    first: Ticket,
    auth: &Authorization,
) -> Result<Value> {
    Chain {
        root: first.id,
        artifacts: vec![],
    }
    .execute(q, ws, track, Some(first), auth)
}

fn lineage<'a>(q: &'a Queue, checkpoint: i64, output: &str) -> Result<Vec<&'a Job>> {
    let mut job = q.job(checkpoint).ok_or(STALE)?;
    let mut chain = Vec::new();
    loop {
        if chain.len() >= 4 {
            return Err(STALE);
        }
        chain.push(job);
        let Some(parent) = job.parent else { break };
        let previous = q.job(parent).ok_or(STALE)?;
        if parent >= job.id
            || previous.snapshot.destination != job.snapshot.source
            || previous.next.is_none()
        {
            return Err(STALE);
        }
        job = previous;
    }
    if basename(&job.snapshot.destination)? != output {
        return Err(STALE);
    }
    chain.reverse();
    match chain.last().ok_or(STALE)?.status {
        Status::Done => {}
        Status::Interrupted | Status::Failed | Status::Cancelled => {
            chain.pop();
        }
        _ => return Err(STALE),
    }
    if chain.iter().any(|j| j.status != Status::Done) {
        return Err(STALE);
    }
    Ok(chain)
}

fn verified(q: &Queue, ws: &Workspace, job: &Job, token: &Control) -> Result<[u8; 32]> {
    let path = &job.snapshot.destination;
    if ws.folder_for(path)?.artifact(basename(path)?)? != *path {
        return Err(STALE);
    }
    let hash = q.result_hash(job.id).ok_or(STALE)?;
    if digest(path, token)? != hash {
        return Err(STALE);
    }
    Ok(hash)
}

pub(super) fn recover(
    q: &mut Queue,
    ws: &Workspace,
    t: &Tracker,
    id: i64,
    args: &Value,
    token: &Control,
    auth: &Authorization,
) -> Result<Option<Value>> {
    let jobs = lineage(q, id, text(args, "output")?)?;
    let Some(first) = jobs.first() else {
        if args["cloud"] == true {
            return Err(PAID);
        }
        return Ok(None);
    };
    let mut chain = Chain {
        root: first.id,
        artifacts: vec![],
    };
    let mut outputs = vec![];
    for job in &jobs {
        let path = &job.snapshot.destination;
        let name = basename(path)?;
        let hash = verified(q, ws, job, token)?;
        outputs.push((job.id, path, hash));
        chain.artifacts.push(name.to_owned());
    }
    // Complete an interrupted publication even if its engine record reached
    // Done just before the external tracking file was updated.
    for (id, path, hash) in outputs {
        t.published(id, path, hash)?;
    }
    let last = jobs.last().ok_or(STALE)?;
    let last_id = last.id;
    let next = if last.next.is_some() {
        if args["cloud"] == true {
            return Err(PAID);
        }
        next(q, ws, Some(t), last_id, auth)?
    } else {
        None
    };
    chain.execute(q, ws, Some(t), next, auth).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_binds_source_bytes_and_effective_speech_settings() {
        let temp = tempfile::tempdir().unwrap();
        let input = temp.path().join("sample.wav");
        std::fs::write(&input, b"first").unwrap();
        let mut prefs = Preferences::default();
        let args = json!({"input":"sample.wav","output":"captions.srt"});
        let token = Control::default();
        let make =
            |prefs: &Preferences| signature("transcribe", &args, Some(&input), prefs, &token, None);
        let first = make(&prefs).unwrap();
        prefs.speech.threads = 2;
        assert_ne!(first, make(&prefs).unwrap());
        prefs.speech = Default::default();
        std::fs::write(&input, b"other").unwrap();
        assert_ne!(first, make(&prefs).unwrap());
        token.cancel();
        assert_eq!(make(&prefs), Err(CANCEL));
    }

    #[test]
    fn interrupted_child_keeps_only_verified_ancestors() {
        let db = tempfile::tempdir().unwrap();
        let (mut q, _) = Queue::open(db.path()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in.txt");
        let output = dir.path().join("out.txt");
        std::fs::write(&src, "example").unwrap();
        let file = FileJob::document(src, output.clone(), Format::Text, "UTF-8").unwrap();
        let root = q.enqueue_file(file, None, "", false).unwrap().id;
        q.run_next(|_, _, _| {}).unwrap().result.unwrap();
        // Simulate history after the engine interrupted a follow-up job.
        let mut child = q.job(root).unwrap().clone();
        child.id = root + 1;
        child.parent = Some(root);
        child.snapshot.source = output.clone();
        child.snapshot.destination = dir.path().join("out.ru.txt");
        child.status = Status::Interrupted;
        q.jobs[0].next = Some(Arc::new(Recipe {
            conversion: None,
            speech: None,
            track: None,
            translation: Some(Local::Argos.config().clone()),
            instruction_revision: None,
            language: "Английский",
            target: "Русский",
            format: Format::Text,
            transcript: None,
            translated: None,
        }));
        q.jobs.push(child);
        let chain = lineage(&q, root + 1, "out.txt").unwrap();
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].id, root);
        let verify = || {
            verified(
                &q,
                &Workspace::open(dir.path()).unwrap(),
                chain[0],
                &Control::default(),
            )
        };
        assert!(verify().is_ok());
        assert!(lineage(&q, root + 1, "other.txt").is_err());
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("out.txt"), "example").unwrap();
        assert!(
            verified(
                &q,
                &Workspace::open(other.path()).unwrap(),
                chain[0],
                &Control::default()
            )
            .is_err()
        );
        std::fs::write(&output, "changed").unwrap();
        assert_eq!(verify(), Err(STALE));
    }
}
