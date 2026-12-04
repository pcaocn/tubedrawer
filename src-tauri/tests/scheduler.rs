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
    queue.enqueue(videos.clone(), "best".into()).unwrap();
    let first = queue.jobs[0].id.clone();
    let runtime = Runtime::new(queue, fixture, || {});
    runtime.pump();
    until(|| {
        let q = runtime.queue.lock().unwrap();
        q.jobs.iter().filter(|j| j.stage == "Downloading").count() == 2
    });
    assert_eq!(runtime.queue.lock().unwrap().jobs[2].stage, "Queued");
    runtime.cancel(&first).unwrap();
    until(|| runtime.queue.lock().unwrap().jobs[2].stage == "Downloading");
    runtime.retry(&first).unwrap();
    for video in videos {
        fs::write(dest.join(format!("{video}.release")), []).unwrap();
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
    let q = runtime.queue.lock().unwrap();
    for job in &q.jobs {
        assert_eq!(
            fs::read_to_string(job.file.as_ref().unwrap()).unwrap(),
            "fixture transfer"
        );
    }
}
