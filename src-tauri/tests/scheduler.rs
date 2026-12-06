use std::{
    fs,
    os::unix::fs::PermissionsExt,
    thread,
    time::{Duration, Instant},
};
use tubedrawer::{queue::Queue, runner::Runtime};
fn until(condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "worker transition timed out");
        thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn cancellation_releases_one_slot_and_retry_publishes_once() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("Downloads");
    fs::create_dir(&dest).unwrap();
    let fixture = root.path().join("worker.ts");
    fs::write(
        &fixture,
        include_str!("../../tests/fixtures/queue-worker.ts"),
    )
    .unwrap();
    fs::set_permissions(&fixture, fs::Permissions::from_mode(0o755)).unwrap();
    let mut queue = Queue::open(root.path(), dest.clone()).unwrap();
    let videos: Vec<_> = (0..3).map(|n| format!("testvideo0{n}")).collect();
    queue.enqueue(videos.clone()).unwrap();
    let first = queue.jobs[0].id.clone();
    let runtime = Runtime::new(queue, fixture, || {});
    runtime.pump();
    until(|| {
        let q = runtime.queue.lock().unwrap();
        q.jobs.iter().filter(|j| j.stage == "Downloading").count() == 2
    });
    assert_eq!(runtime.queue.lock().unwrap().jobs[2].stage, "Queued");
    assert!(!runtime.prepare_idle_quit());
    assert!(!runtime.queue.lock().unwrap().stopping);
    runtime.cancel(&first).unwrap();
    until(|| runtime.queue.lock().unwrap().jobs[2].stage == "Downloading");
    runtime.retry(&first).unwrap();
    for video in videos {
        fs::write(root.path().join("Transfers").join(format!("{video}.release")), []).unwrap();
    }
    until(|| {
        runtime
            .queue
            .lock()
            .unwrap()
            .jobs
            .iter()
            .all(|j| j.stage == "Completed")
    });
    until(|| runtime.queue.lock().unwrap().running.is_empty());
    assert!(runtime.prepare_idle_quit());
    let q = runtime.queue.lock().unwrap();
    for job in &q.jobs {
        assert_eq!(
            fs::read_to_string(job.file.as_ref().unwrap()).unwrap(),
            "fixture transfer"
        );
    }
}

#[test]
fn log_is_visible_during_transfer_and_retained_after_failure() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("Downloads");
    fs::create_dir(&dest).unwrap();
    let fixture = root.path().join("worker.sh");
    fs::write(
        &fixture,
        r#"#!/bin/sh
echo '{"kind":"log","text":"[download] 10.0 MiB/s"}'
while test ! -f "$4/../release"; do sleep 0.05; done
echo '{"kind":"log","text":"ERROR: fragment returned HTTP 403"}'
echo '{"kind":"error","message":"ERROR: fragment returned HTTP 403"}'
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&fixture, fs::Permissions::from_mode(0o755)).unwrap();
    let mut queue = Queue::open(root.path(), dest.clone()).unwrap();
    queue
        .enqueue(vec!["9CizY2XBcno".into()])
        .unwrap();
    let runtime = Runtime::new(queue, fixture, || {});
    runtime.pump();
    until(|| {
        runtime
            .output
            .since(0)
            .iter()
            .any(|line| line.text.contains("MiB/s"))
    });
    let before = runtime.output.since(0);
    assert!(before.iter().all(|line| line.source == "9CizY2XBcno"));
    let cursor = before.last().unwrap().sequence;
    assert_ne!(runtime.queue.lock().unwrap().jobs[0].stage, "Failed");
    fs::write(root.path().join("Transfers/release"), []).unwrap();
    until(|| runtime.queue.lock().unwrap().jobs[0].stage == "Failed");
    let after = runtime.output.since(cursor);
    assert_eq!(after[0].text, "ERROR: fragment returned HTTP 403");
    assert!(
        runtime
            .output
            .since(after.last().unwrap().sequence)
            .is_empty()
    );
}

#[test]
fn completed_history_tracks_moves_deletions_and_replacements() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Downloads");
    fs::create_dir(&folder).unwrap();
    let mut queue = Queue::open(root.path(), folder.clone()).unwrap();
    let ids: Vec<_> = (0..4).map(|n| format!("testvideo0{n}")).collect();
    queue.enqueue(ids.clone()).unwrap();
    for i in 0..ids.len() {
        let stage = queue.transfer_dir(&folder).unwrap();
        assert!(stage.path().starts_with(root.path().join("Transfers")));
        fs::write(stage.path().join("result.mp4"), "original").unwrap();
        queue.publish(i, stage.path(), "mp4").unwrap();
    }
    // A saved record from before file identities were tracked.
    queue.jobs[3].file_inode = None;
    queue.save(3).unwrap();
    let runtime = Runtime::new(queue, root.path().join("unused-worker"), || {});
    let offline = root.path().join("temporarily unavailable");
    fs::rename(&folder, &offline).unwrap();
    assert!(!runtime.refresh_completed().unwrap());
    fs::rename(offline, &folder).unwrap();
    assert!(!runtime.refresh_completed().unwrap());
    assert!(runtime.queue.lock().unwrap().jobs[3].file_inode.is_some());

    let path = |i: usize| folder.join(format!("{}.mp4", ids[i]));
    let moved = root.path().join("moved.mp4");
    fs::rename(path(0), &moved).unwrap();
    fs::remove_file(path(1)).unwrap();
    let replacement = root.path().join("replacement.mp4");
    fs::write(&replacement, "different file").unwrap();
    fs::rename(replacement, path(2)).unwrap();
    assert!(runtime.refresh_completed().unwrap());
    assert!(!runtime.refresh_completed().unwrap());
    drop(runtime);
    let reopened = Queue::open(root.path(), folder.clone()).unwrap();
    assert_eq!(reopened.jobs.len(), 1);
    assert_eq!(reopened.jobs[0].video, ids[3]);
    assert_eq!(fs::read_to_string(moved).unwrap(), "original");
    assert_eq!(fs::read_to_string(path(2)).unwrap(), "different file");
}
