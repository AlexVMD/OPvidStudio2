//! Contract tests for hosts outside the OPvid crate. Run in both feature sets.
use opvid2::{
    document::Format,
    engine::{FileJob, Queue},
    profile::Status,
};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn export(dir: &Path, name: &str) -> FileJob {
    FileJob::document(
        dir.join("dialog.en.srt"),
        dir.join(name),
        Format::Vtt,
        "UTF-8",
    )
    .unwrap()
}

const SAMPLE: &str = "1\n00:00:01,010 --> 00:00:02,560\nHello world\n";

#[test]
fn fifo_snapshot_cancel_and_no_clobber() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let src = dir.join("dialog.en.srt");
    fs::write(&src, SAMPLE).unwrap();
    let (mut queue, _) = Queue::open(dir).unwrap();
    let submit = |q: &mut Queue, name| q.enqueue_file(export(dir, name), None, "", false).unwrap();
    let a = submit(&mut queue, "first.vtt");
    let b = submit(&mut queue, "cancel.vtt");
    let c = submit(&mut queue, "first.vtt");
    let d = submit(&mut queue, "later");
    let e = submit(&mut queue, "also-cancel.vtt");
    assert_eq!(queue.pending(), 5);
    assert!(queue.cancel(b.id));
    assert!(!queue.cancel(b.id));
    e.cancel();
    fs::write(&src, "changed after enqueue").unwrap();
    let first = queue.run_next(|_, _, _| {}).unwrap();
    assert_eq!((first.id, first.status), (a.id, Status::Done));
    let result = fs::read(first.result.unwrap()).unwrap();
    assert!(
        std::str::from_utf8(&result)
            .unwrap()
            .contains("Hello world")
    );
    assert_eq!(
        queue.result_hash(a.id),
        Some(Sha256::digest(&result).into())
    );
    let conflict = queue.run_next(|_, _, _| {}).unwrap();
    assert_eq!((conflict.id, conflict.status), (c.id, Status::Failed));
    assert!(queue.issue(c.id).unwrap().contains("уже существует"));
    assert_eq!(fs::read(dir.join("first.vtt")).unwrap(), result);
    assert_eq!(queue.run_next(|_, _, _| {}).unwrap().id, d.id);
    assert!(queue.run_next(|_, _, _| {}).is_none());
    assert_eq!(fs::read(dir.join("later.vtt")).unwrap(), result);
    assert_eq!(queue.pending(), 0);
    drop(queue);
    let (queue, _) = Queue::open(dir).unwrap();
    assert_eq!(queue.history().len(), 5);
    for (id, name) in [(b.id, "cancel.vtt"), (e.id, "also-cancel.vtt")] {
        assert_eq!(queue.job(id).unwrap().status, Status::Cancelled);
        assert!(!dir.join(name).exists());
    }
    assert!(queue.result_hash(c.id).is_none());
}

#[test]
fn invalid_settings_do_not_enter_history() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("dialog.en.srt"), SAMPLE).unwrap();
    let (mut q, prefs) = Queue::open(dir).unwrap();
    for invalid in ["wrong.srt", "bad.exe"] {
        assert!(
            q.enqueue_file(export(dir, invalid), None, "", false)
                .is_err()
        );
    }
    let mut job = export(dir, "bad.vtt");
    job.target = job.language;
    job.translation = Some(prefs.translator().clone());
    assert!(q.enqueue_file(job, None, "", false).is_err());
    assert!(q.history().is_empty());
    assert!(q.run_next(|_, _, _| {}).is_none());
}

#[test]
fn single_owner_across_processes() {
    const CHILD: &str = "OPVID2_QA_OWNER_17";
    if let Some(dir) = std::env::var_os(CHILD) {
        let Err(err) = Queue::open(Path::new(&dir)) else {
            panic!("second owner")
        };
        assert!(err.contains("занят"), "{err}");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("dialog.en.srt"), SAMPLE).unwrap();
    let (mut q, _) = Queue::open(dir).unwrap();
    let ticket = q
        .enqueue_file(export(dir, "result.vtt"), None, "", false)
        .unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "single_owner_across_processes"])
        .env(CHILD, dir)
        .output()
        .unwrap();
    assert!(
        child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
        "{child:?}"
    );
    assert_eq!(q.run_next(|_, _, _| {}).unwrap().status, Status::Done);
    drop(q);
    let (q, _) = Queue::open(dir).unwrap();
    assert_eq!(q.history().len(), 1);
    assert_eq!(q.job(ticket.id).unwrap().status, Status::Done);
}

#[test]
fn dropped_owner_recovers_an_interrupted_task_without_resubmission() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("dialog.en.srt"), SAMPLE).unwrap();
    let (mut queue, _) = Queue::open(dir).unwrap();
    let task = queue
        .enqueue_file(export(dir, "untouched.vtt"), None, "", false)
        .unwrap();
    drop(queue);
    let (mut queue, _) = Queue::open(dir).unwrap();
    assert_eq!(queue.job(task.id).unwrap().status, Status::Interrupted);
    assert_eq!(queue.pending(), 0);
    assert!(queue.run_next(|_, _, _| panic!()).is_none());
    assert!(!dir.join("untouched.vtt").exists());
}
