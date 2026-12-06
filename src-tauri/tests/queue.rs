use std::fs;
use tempfile::tempdir;
use tubedrawer::queue::{Queue, Settings};

#[test]
fn queue_settings_and_destination_snapshots_survive_relaunch() {
    let root = tempdir().unwrap();
    let folder = root.path().join("Downloads");
    let mut q = Queue::open(root.path(), folder.clone()).unwrap();
    assert_eq!(q.settings.limit, 2);
    assert_eq!(q.settings.appearance, "system");
    assert!(!q.settings.terminal_enabled);
    let ids = (0..5).map(|n| format!("AAAAAAAAAA{n}")).collect::<Vec<_>>();
    q.enqueue(ids.clone()).unwrap();
    q.enqueue(ids.clone()).unwrap();
    assert_eq!(q.jobs.len(), 5);
    for n in 0..2 {
        let i = q.next().unwrap();
        assert_eq!(i, n);
        q.jobs[i].stage = "Reading".into();
        q.running.insert(q.jobs[i].id.clone());
        q.save(i).unwrap();
    }
    assert!(q.next().is_none());
    q.preferences(Settings {
        folder: root.path().join("Other"),
        limit: 3,
        appearance: "dark".into(),
        terminal_enabled: true,
    })
    .unwrap();
    assert_eq!(q.next(), Some(2));
    q.preferences(Settings {
        folder: root.path().join("Other"),
        limit: 1,
        appearance: "dark".into(),
        terminal_enabled: true,
    })
    .unwrap();
    assert!(q.next().is_none());
    drop(q);
    let q = Queue::open(root.path(), folder.clone()).unwrap();
    assert_eq!(q.settings.limit, 1);
    assert_eq!(q.settings.appearance, "dark");
    assert!(q.settings.terminal_enabled);
    assert_eq!(q.jobs[0].folder, folder);
    assert_eq!(q.jobs[0].stage, "Interrupted");
    assert_eq!(q.jobs[2].stage, "Queued");
}
#[test]
fn existing_preferences_open_with_terminal_disabled() {
    let root = tempdir().unwrap();
    let downloads = root.path().join("Downloads");
    let queue = Queue::open(root.path(), downloads.clone()).unwrap();
    let old = serde_json::json!({"folder": downloads, "limit": 3, "appearance": "dark"});
    queue.db.execute("INSERT INTO prefs VALUES(1, ?1)", [old.to_string()]).unwrap();
    drop(queue);
    let queue = Queue::open(root.path(), downloads).unwrap();
    assert!(!queue.settings.terminal_enabled);
    assert_eq!(queue.settings.limit, 3);
    assert_eq!(queue.settings.appearance, "dark");
}

#[test]
fn publish_preserves_existing_files_and_recovers_after_link_creation() {
    let root = tempdir().unwrap();
    let dest = root.path().join("Downloads");
    fs::create_dir(&dest).unwrap();
    let mut q = Queue::open(root.path(), dest.clone()).unwrap();
    q.enqueue(vec!["abcdefghijk".into()])
        .unwrap();
    let work = dest.join(".tubedrawer-test");
    fs::create_dir(&work).unwrap();
    let src = work.join("result.mp4");
    fs::write(&src, "new").unwrap();
    fs::write(dest.join("film.mp4"), "original").unwrap();
    q.jobs[0].title = "film".into();
    q.jobs[0].work = Some(work.clone());
    q.publish(0, &work, "mp4").unwrap();
    assert_eq!(
        fs::read_to_string(dest.join("film.mp4")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(dest.join("film (2).mp4")).unwrap(),
        "new"
    );
    q.jobs[0].stage = "Publishing".into();
    q.save(0).unwrap();
    drop(q);
    let mut q = Queue::open(root.path(), dest.clone()).unwrap();
    assert_eq!(q.jobs[0].stage, "Completed");
    assert!(!work.exists());
    let id = q.jobs[0].id.clone();
    q.remove_record(&id).unwrap();
    drop(q);
    assert!(Queue::open(root.path(), dest.clone()).unwrap().jobs.is_empty());
    assert_eq!(fs::read_to_string(dest.join("film (2).mp4")).unwrap(), "new");
}

#[test]
fn removing_a_failed_job_persists_and_leaves_other_jobs_and_files_intact() {
    let root = tempdir().unwrap();
    let folder = root.path().join("Downloads");
    fs::create_dir(&folder).unwrap();
    let existing = folder.join("original.mp4");
    fs::write(&existing, "existing file").unwrap();
    let mut q = Queue::open(root.path(), folder.clone()).unwrap();
    q.enqueue(vec!["abcdefghijk".into(), "ABCDEFGHIJK".into()])
        .unwrap();
    let failed = q.jobs[0].id.clone();
    let queued = q.jobs[1].id.clone();
    assert!(q.remove_record(&queued).is_err());
    q.jobs[0].stage = "Failed".into();
    q.jobs[0].file = Some(existing.clone());
    q.save(0).unwrap();
    q.remove_record(&failed).unwrap();
    q.remove_record(&failed).unwrap();
    assert_eq!(q.jobs.len(), 1);
    drop(q);
    let q = Queue::open(root.path(), folder).unwrap();
    assert_eq!(q.jobs.len(), 1);
    assert_eq!(q.jobs[0].id, queued);
    assert_eq!(fs::read_to_string(existing).unwrap(), "existing file");
}

#[test]
fn a_saved_job_with_an_old_resolution_cap_uses_the_current_queue_policy() {
    let root = tempdir().unwrap();
    let dest = root.path().join("Downloads");
    let mut q = Queue::open(root.path(), dest.clone()).unwrap();
    let video = "abcdefghijk".to_string();
    q.enqueue(vec![video.clone()]).unwrap();
    q.db.execute("UPDATE jobs SET data=json_set(data,'$.quality','720')", []).unwrap();
    drop(q);
    let mut reopened = Queue::open(root.path(), dest).unwrap();
    reopened.enqueue(vec![video]).unwrap();
    assert_eq!(reopened.jobs.len(), 1);
    assert_eq!(reopened.next(), Some(0));
    assert!(serde_json::to_value(&reopened.jobs[0]).unwrap().get("quality").is_none());
}

#[test]
fn same_link_can_queue_both_formats_and_publish_mp3_after_restart() {
    use tubedrawer::queue::DownloadFormat;
    let root = tempdir().unwrap();
    let downloads = root.path().join("Downloads");
    fs::create_dir(&downloads).unwrap();
    let ids = vec!["abcdefghijk".to_owned()];
    let mut queue = Queue::open(root.path(), downloads.clone()).unwrap();
    queue.enqueue(ids.clone()).unwrap();
    for _ in 0..2 {
        queue.enqueue_format(ids.clone(), DownloadFormat::Mp3).unwrap();
    }
    assert_eq!(queue.jobs.len(), 2);
    drop(queue);
    let mut queue = Queue::open(root.path(), downloads.clone()).unwrap();
    assert_eq!(queue.jobs[1].format, DownloadFormat::Mp3);
    let temp = tempdir().unwrap();
    fs::write(temp.path().join("result.mp3"), "audio").unwrap();
    assert!(queue.publish(0, temp.path(), "mp3").is_err());
    queue.publish(1, temp.path(), "mp3").unwrap();
    assert_eq!(fs::read(downloads.join("abcdefghijk.mp3")).unwrap(), b"audio");
}
