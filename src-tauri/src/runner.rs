use crate::output::OutputLog;
use crate::queue::{Job, Queue, Result, message};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

#[derive(Clone)]
pub struct Runtime {
    pub queue: Arc<Mutex<Queue>>,
    pub output: Arc<OutputLog>,
    worker: PathBuf,
    tools_ready: Arc<AtomicBool>,
    combine_lock: Arc<Mutex<()>>,
    changed: Arc<dyn Fn() + Send + Sync>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Update {
    Log {
        text: String,
    },
    Metadata {
        title: String,
        author: String,
        resolution: u32,
        extension: String,
        total: u64,
    },
    Progress {
        #[serde(default)]
        track: String,
        #[serde(default)]
        display: String,
        bytes: u64,
        total: u64,
    },
    Stage {
        stage: String,
    },
    Ready {
        extension: String,
    },
    Error {
        message: String,
        code: Option<String>,
    },
}
impl Runtime {
    pub fn new(q: Queue, worker: PathBuf, changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            queue: Arc::new(Mutex::new(q)),
            output: Arc::default(),
            worker,
            combine_lock: Arc::default(),
            tools_ready: Arc::new(AtomicBool::new(true)),
            changed: Arc::new(changed),
        }
    }
    pub fn notify(&self) {
        (self.changed)();
    }
    pub fn monitor_completed(&self) {
        let runtime = self.clone();
        thread::spawn(move || loop {
            if runtime.queue.lock().unwrap().stopping {
                break;
            }
            match runtime.refresh_completed() {
                Ok(true) => runtime.notify(),
                Err(error) => eprintln!("Cannot refresh completed downloads: {error}"),
                Ok(false) => {}
            }
            thread::sleep(std::time::Duration::from_secs(5));
        });
    }

    pub fn refresh_completed(&self) -> Result<bool> {
        // Network volumes and macOS permission checks can block. Probe files outside
        // the scheduler lock so active downloads can continue to report progress.
        let files: Vec<_> = {
            let q = self.queue.lock().unwrap();
            q.jobs.iter()
                .filter(|j| j.stage == "Completed" && !q.running.contains(&j.id))
                .filter_map(|j| Some((j.id.clone(), j.file.clone()?, j.file_inode)))
                .collect()
        };
        let mut removed = false;
        for (id, path, saved_inode) in files {
            let inode = match std::fs::metadata(&path) {
                Ok(m) if m.is_file() => Some(m.ino()),
                Ok(_) => None,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // An unavailable destination (e.g. an unplugged disk) can
                    // make every child appear missing. Keep its history for now.
                    if !path.parent().is_some_and(|parent| parent.is_dir()) {
                        continue;
                    }
                    None
                }
                Err(_) => continue,
            };
            if inode.is_some() && saved_inode == inode {
                continue;
            }
            let mut q = self.queue.lock().unwrap();
            let Ok(i) = q.index(&id) else { continue };
            if saved_inode.is_none() && inode.is_some() {
                // Older history records have only a path. Learn the file identity.
                q.jobs[i].file_inode = inode;
                q.save(i)?;
            } else {
                q.remove_record(&id)?;
                removed = true;
            }
        }
        Ok(removed)
    }
    pub fn set_tools_ready(&self, ready: bool) {
        self.tools_ready.store(ready, Ordering::Release);
        self.pump();
    }
    pub fn pump(&self) {
        if !self.tools_ready.load(Ordering::Acquire) {
            self.notify();
            return;
        }
        let mut q = self.queue.lock().unwrap();
        while let Some(i) = q.next() {
            let job = q.jobs[i].clone();
            q.jobs[i].stage = "Reading".into();
            if let Err(e) = q.save(i) {
                q.jobs[i].stage = "Failed".into();
                q.jobs[i].error = Some(e);
                break;
            }
            q.running.insert(job.id.clone());
            let runtime = self.clone();
            thread::spawn(move || runtime.run(job));
        }
        drop(q);
        self.notify();
    }
    pub fn cancel(&self, id: &str) -> Result<()> {
        let mut q = self.queue.lock().unwrap();
        let i = q.index(id)?;
        if q.jobs[i].stage != "Queued" && !q.jobs[i].busy() {
            return Ok(());
        }
        if let Some(child) = q.children.get_mut(id) {
            stop_worker(child);
        }
        q.jobs[i].stage = "Canceled".into();
        q.save(i)?;
        drop(q);
        self.pump();
        Ok(())
    }
    pub fn retry(&self, id: &str) -> Result<()> {
        let mut q = self.queue.lock().unwrap();
        let i = q.index(id)?;
        if !matches!(
            q.jobs[i].stage.as_str(),
            "Failed" | "Canceled" | "Interrupted"
        ) || q.running.contains(id)
        {
            return Err("This download is still finishing".into());
        }
        if q.jobs[i].work.is_some() {
            return Err("Wait for the worker to finish".into());
        }
        let job = &mut q.jobs[i];
        job.stage = "Queued".into();
        job.bytes = 0;
        job.total = 0;
        job.track.clear();
        job.progress_text.clear();
        job.resolution = 0;
        job.error = None;
        job.error_code = None;
        job.file = None;
        q.save(i)?;
        drop(q);
        self.pump();
        Ok(())
    }
    fn run(&self, job: Job) {
        self.output
            .push(&job.video, "[TubeDrawer] Starting download");
        let result = self.run_inner(&job);
        let mut q = self.queue.lock().unwrap();
        q.running.remove(&job.id);
        if let Some(mut child) = q.children.remove(&job.id) {
            stop_worker(&mut child);
            let _ = child.wait();
        }
        let i = q.index(&job.id).unwrap();
        if let Err(e) = result {
            if q.stopping && q.jobs[i].busy() {
                q.jobs[i].stage = "Interrupted".into();
                q.jobs[i].error = None;
            } else if q.jobs[i].stage != "Canceled" && q.jobs[i].stage != "Completed" {
                q.jobs[i].stage = "Failed".into();
                self.output.push(&job.video, &format!("[TubeDrawer] {e}"));
                q.jobs[i].error = Some(e);
                q.jobs[i].file = None;
            }
        }
        if let Some(path) = q.jobs[i].work.take() {
            let _ = std::fs::remove_dir_all(path);
        }
        if let Err(e) = q.save(i) {
            eprintln!("Could not save download state: {e}");
        }
        drop(q);
        self.pump();
    }
    fn run_inner(&self, job: &Job) -> Result<()> {
        let (stdout, work) = {
            let mut q = self.queue.lock().unwrap();
            let i = q.index(&job.id)?;
            if q.stopping || q.jobs[i].stage != "Reading" {
                return Err("Download stopped".into());
            }
            let dir = q.transfer_dir(&job.folder)?;
            let work = dir.path().to_owned();
            q.jobs[i].work = Some(work.clone());
            q.save(i)?;
            let _ = dir.keep();
            let operation = match job.format {
                crate::queue::DownloadFormat::Mp4 => "download",
                crate::queue::DownloadFormat::Mp3 => "download-mp3",
            };
            let mut child = Command::new(&self.worker)
                .process_group(0)
                .args(["--worker", operation, &job.video])
                .arg(&work)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(message)?;
            let stdout = child.stdout.take().unwrap();
            q.children.insert(job.id.clone(), child);
            (stdout, work)
        };
        let mut ready = None;
        for line in BufReader::new(stdout).lines() {
            let event: Update = serde_json::from_str(&line.map_err(message)?)
                .map_err(|_| "Unexpected worker response".to_string())?;
            let mut q = self.queue.lock().unwrap();
            let i = q.index(&job.id)?;
            let j = &mut q.jobs[i];
            if j.stage == "Canceled" {
                return Ok(());
            }
            let mut persist = true;
            match event {
                Update::Log { text } => {
                    drop(q);
                    self.output.push(&job.video, &text);
                    continue;
                }
                Update::Metadata {
                    title,
                    author,
                    resolution,
                    extension,
                    total,
                } => {
                    j.title = title;
                    j.author = author;
                    j.resolution = resolution;
                    j.extension = extension;
                    j.total = total;
                    j.stage = "Downloading".into();
                }
                Update::Progress { bytes, total, track, display } => {
                    if !display.is_empty() {
                        self.output.push(&job.video, &format!("[download] {display}"));
                    }
                    j.track = track;
                    j.progress_text = display;
                    j.bytes = bytes;
                    j.total = total;
                    persist = false;
                }
                Update::Stage { stage } if matches!(stage.as_str(), "Merging" | "Preparing MP3" | "Validating") => {
                    j.stage = stage
                }
                Update::Stage { .. } => return Err("Unknown worker stage".into()),
                Update::Error { message, code } => {
                    j.error_code = code;
                    return Err(message);
                }
                Update::Ready { extension } => ready = Some(extension),
            }
            if persist {
                q.save(i)?;
            }
            drop(q);
            self.notify();
        }
        let mut q = self.queue.lock().unwrap();
        let i = q.index(&job.id)?;
        if q.jobs[i].stage == "Canceled" {
            return Ok(());
        }
        let status = q
            .children
            .get_mut(&job.id)
            .unwrap()
            .wait()
            .map_err(message)?;
        if !status.success() {
            return Err("Download worker exited before finishing.".into());
        }
        let ext = ready.ok_or("Worker exited without a verified output file")?;
        q.publish(i, &work, &ext)
    }
    pub fn playlist(&self, id: &str) -> Result<serde_json::Value> {
        if !(2..=128).contains(&id.len())
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err("Invalid playlist ID".into());
        }
        let key = format!("playlist-{}", uuid::Uuid::new_v4());
        let stdout = {
            let mut q = self.queue.lock().unwrap();
            if q.stopping {
                return Err("TubeDrawer is quitting".into());
            }
            let mut child = Command::new(&self.worker)
                .process_group(0)
                .args(["--worker", "playlist", id])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn().map_err(message)?;
            let stdout = child.stdout.take().unwrap();
            q.children.insert(key.clone(), child);
            stdout
        };
        let mut payload = None;
        let read = (|| -> Result<()> {
            for line in BufReader::new(stdout).lines() {
                let event: serde_json::Value =
                    serde_json::from_str(&line.map_err(message)?).map_err(message)?;
                match event["kind"].as_str() {
                    Some("log") => self
                        .output
                        .push(id, event["text"].as_str().unwrap_or_default()),
                    Some("playlist" | "error") => payload = Some(event),
                    _ => return Err("Unexpected playlist worker response".into()),
                }
            }
            Ok(())
        })();
        let mut child = self.queue.lock().unwrap().children.remove(&key).unwrap();
        if read.is_err() {
            stop_worker(&mut child);
        }
        let status = child.wait().map_err(message)?;
        read?;
        let payload = payload.ok_or("Cannot read playlist")?;
        if !status.success() || payload["kind"] == "error" {
            return Err(payload["message"]
                .as_str()
                .unwrap_or("Playlist unavailable")
                .into());
        }
        Ok(payload)
    }
    pub fn combine(&self, ids: &[String], destination: PathBuf, fetch_matching: bool) -> Result<crate::combine::CombineResult> {
        let _export = self.combine_lock.try_lock().map_err(|_| "An export is already running")?;
        let sources = {
            let q = self.queue.lock().unwrap();
            if q.stopping { return Err("TubeDrawer is quitting".into()); }
            let mut seen = std::collections::HashSet::new();
            let mut sources = Vec::new();
            for id in ids {
                let j = &q.jobs[q.index(id)?];
                if j.stage != "Completed" || !seen.insert(id) {
                    return Err("Choose distinct completed videos.".into());
                }
                sources.push(crate::combine::Source {
                    path: j.file.clone().ok_or("Missing completed file")?,
                    inode: j.file_inode,
                    video: j.video.clone(),
                });
            }
            sources
        };
        crate::combine::export(&sources, &destination, fetch_matching, || self.queue.lock().unwrap().stopping)
    }
    pub fn prepare_idle_quit(&self) -> bool {
        let mut q = self.queue.lock().unwrap();
        if !q.stopping && (q.jobs.iter().any(Job::busy) || self.combine_lock.try_lock().is_err()) {
            return false;
        }
        q.stopping = true;
        true
    }
    pub fn shutdown(&self) {
        let mut q = self.queue.lock().unwrap();
        q.stopping = true;
        for child in q.children.values_mut() {
            stop_worker(child);
        }
        drop(q);
        // Allow the export to reap FFmpeg and remove its temporary output before exit.
        drop(self.combine_lock.lock().unwrap());
    }
}

fn stop_worker(child: &mut std::process::Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    // Each worker owns a process group, including yt-dlp, Deno and FFmpeg.
    // The child is still unreaped here, so its group ID cannot be reused.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
}
