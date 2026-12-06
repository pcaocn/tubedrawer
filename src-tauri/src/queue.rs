use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Child,
};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, String>;
pub fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub folder: PathBuf,
    pub limit: usize,
    pub appearance: String,
    #[serde(default)]
    pub terminal_enabled: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadFormat {
    #[default]
    Mp4,
    Mp3,
}

impl DownloadFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mp3 => "mp3",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub video: String,
    pub title: String,
    pub author: String,
    pub folder: PathBuf,
    pub stage: String,
    pub error: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    pub file: Option<PathBuf>,
    #[serde(default)]
    pub file_inode: Option<u64>,
    #[serde(default)]
    pub format: DownloadFormat,
    pub resolution: u32,
    pub extension: String,
    pub bytes: u64,
    pub total: u64,
    #[serde(default)]
    pub track: String,
    #[serde(default)]
    pub progress_text: String,
    pub created: i64,
    pub finished: Option<i64>,
    pub work: Option<PathBuf>,
}
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
impl Job {
    pub fn busy(&self) -> bool {
        !matches!(
            self.stage.as_str(),
            "Queued" | "Failed" | "Completed" | "Canceled" | "Interrupted"
        )
    }
}
pub struct Queue {
    pub db: Connection,
    pub jobs: Vec<Job>,
    pub settings: Settings,
    pub children: HashMap<String, Child>,
    pub running: HashSet<String>,
    pub stopping: bool,
    staging: PathBuf,
    _instance: fs::File,
}
pub fn valid_video(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
impl Queue {
    pub fn open(dir: &Path, downloads: PathBuf) -> Result<Self> {
        fs::create_dir_all(dir).map_err(message)?;
        let instance = fs::File::create(dir.join("instance.lock")).map_err(message)?;
        instance
            .try_lock()
            .map_err(|_| "TubeDrawer is already running".to_string())?;
        let db = Connection::open(dir.join("queue.sqlite")).map_err(message)?;
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY, data TEXT NOT NULL); CREATE TABLE IF NOT EXISTS prefs(id INTEGER PRIMARY KEY, data TEXT NOT NULL);").map_err(message)?;
        let mut jobs = Vec::new();
        {
            let mut stmt = db
                .prepare("SELECT data FROM jobs ORDER BY rowid")
                .map_err(message)?;
            for row in stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(message)?
            {
                jobs.push(serde_json::from_str(&row.map_err(message)?).map_err(message)?);
            }
        }
        use rusqlite::OptionalExtension;
        let data = db
            .query_row("SELECT data FROM prefs WHERE id=1", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .map_err(message)?;
        let settings = match data {
            Some(d) => serde_json::from_str(&d).map_err(message)?,
            None => Settings {
                folder: downloads,
                limit: 2,
                appearance: "system".into(),
                terminal_enabled: false,
            },
        };
        let staging = dir.join("Transfers");
        fs::create_dir_all(&staging).map_err(message)?;
        let mut q = Self {
            staging,
            db,
            jobs,
            settings,
            children: HashMap::new(),
            running: HashSet::new(),
            stopping: false,
            _instance: instance,
        };
        for i in 0..q.jobs.len() {
            if q.jobs[i].busy() {
                let j = &mut q.jobs[i];
                let committed = j.stage == "Publishing"
                    && j.file
                        .as_ref()
                        .zip(j.work.as_ref())
                        .is_some_and(|(file, work)| {
                            let src = work.join(format!("result.{}", j.extension));
                            fs::metadata(src)
                                .ok()
                                .zip(fs::metadata(file).ok())
                                .is_some_and(|(a, b)| a.ino() == b.ino() && a.dev() == b.dev())
                        });
                j.stage = if committed {
                    "Completed"
                } else {
                    "Interrupted"
                }
                .into();
                if committed {
                    j.finished = Some(now());
                } else {
                    j.file = None;
                }
                q.save(i)?;
            }
            if let Some(work) = q.jobs[i].work.take() {
                if (work.parent() == Some(q.jobs[i].folder.as_path())
                    || work.parent() == Some(q.staging.as_path()))
                    && work
                        .file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with(".tubedrawer-"))
                {
                    let _ = fs::remove_dir_all(work);
                }
                q.save(i)?;
            }
        }
        Ok(q)
    }
    pub fn transfer_dir(&self, destination: &Path) -> Result<tempfile::TempDir> {
        // Publishing uses an atomic, no-overwrite hard link. On a separate volume
        // stage on that volume. For local Downloads, helpers only see app-owned files.
        let same_volume = fs::metadata(destination).map_err(message)?.dev()
            == fs::metadata(&self.staging).map_err(message)?.dev();
        let parent = if same_volume { self.staging.as_path() } else { destination };
        tempfile::Builder::new().prefix(".tubedrawer-").tempdir_in(parent)
            .map_err(|e| format!("Cannot create a transfer folder in {}: {e}", parent.display()))
    }
    pub fn save(&self, i: usize) -> Result<()> {
        let j = &self.jobs[i];
        self.db
            .execute(
                "INSERT INTO jobs VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
                params![j.id, serde_json::to_string(j).map_err(message)?],
            )
            .map_err(message)?;
        Ok(())
    }
    pub fn preferences(&mut self, s: Settings) -> Result<()> {
        if !(1..=3).contains(&s.limit)
            || !matches!(s.appearance.as_str(), "system" | "light" | "dark")
            || !s.folder.is_absolute()
        {
            return Err("Invalid settings".into());
        }
        self.db
            .execute(
                "INSERT OR REPLACE INTO prefs VALUES(1,?1)",
                [serde_json::to_string(&s).map_err(message)?],
            )
            .map_err(message)?;
        self.settings = s;
        Ok(())
    }
    pub fn enqueue(&mut self, videos: Vec<String>) -> Result<()> {
        self.enqueue_format(videos, DownloadFormat::Mp4)
    }
    pub fn enqueue_format(&mut self, videos: Vec<String>, format: DownloadFormat) -> Result<()> {
        if videos.iter().any(|s| !valid_video(s)) {
            return Err("Invalid video ID".into());
        }
        let mut added = Vec::<Job>::new();
        let tx = self.db.transaction().map_err(message)?;
        for video in videos {
            if self.jobs.iter().chain(added.iter()).any(|j| {
                j.video == video
                    && j.format == format
                    && j.folder == self.settings.folder
                    && (j.busy() || j.stage == "Queued")
            }) {
                continue;
            }
            let j = Job {
                id: Uuid::new_v4().to_string(),
                title: video.clone(),
                video,
                author: String::new(),
                folder: self.settings.folder.clone(),
                stage: "Queued".into(),
                error: None,
                error_code: None,
                file: None,
                file_inode: None,
                resolution: 0,
                format,
                extension: format.extension().into(),
                bytes: 0,
                total: 0,
                track: String::new(),
                progress_text: String::new(),
                created: now(),
                finished: None,
                work: None,
            };
            tx.execute(
                "INSERT INTO jobs VALUES(?1,?2)",
                params![j.id, serde_json::to_string(&j).map_err(message)?],
            )
            .map_err(message)?;
            added.push(j);
        }
        tx.commit().map_err(message)?;
        self.jobs.extend(added);
        Ok(())
    }
    pub fn remove_record(&mut self, id: &str) -> Result<()> {
        let Some(i) = self.jobs.iter().position(|job| job.id == id) else {
            return Ok(());
        };
        if !matches!(self.jobs[i].stage.as_str(), "Completed" | "Failed") || self.running.contains(id) {
            return Err("Only finished or failed downloads can be removed".into());
        }
        self.db
            .execute("DELETE FROM jobs WHERE id = ?1", [id])
            .map_err(message)?;
        self.jobs.remove(i);
        Ok(())
    }
    pub fn next(&self) -> Option<usize> {
        if self.stopping || self.running.len() >= self.settings.limit {
            return None;
        }
        self.jobs.iter().position(|j| j.stage == "Queued")
    }
    pub fn index(&self, id: &str) -> Result<usize> {
        self.jobs
            .iter()
            .position(|j| j.id == id)
            .ok_or_else(|| "Unknown job".into())
    }
    pub fn publish(&mut self, i: usize, work: &Path, ext: &str) -> Result<()> {
        let format = self.jobs[i].format;
        if ext != format.extension() && !(ext == "webm" && format == DownloadFormat::Mp4) {
            return Err("Unsupported output type".into());
        }
        let source = work.join(format!("result.{ext}"));
        let inode = fs::metadata(&source).map_err(message)?.ino();
        let title: String = self.jobs[i]
            .title
            .chars()
            .map(|c| {
                if c.is_control() || matches!(c, '/' | ':' | '\\') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let mut name = String::new();
        for ch in title.trim_matches(['.', ' ']).chars() {
            if name.len() + ch.len_utf8() > 180 {
                break;
            }
            name.push(ch);
        }
        if name.is_empty() {
            name = self.jobs[i].video.clone();
        }
        for n in 1.. {
            let filename = if n == 1 {
                format!("{name}.{ext}")
            } else {
                format!("{name} ({n}).{ext}")
            };
            let dst = self.jobs[i].folder.join(filename);
            self.jobs[i].stage = "Publishing".into();
            self.jobs[i].file = Some(dst.clone());
            self.jobs[i].file_inode = Some(inode);
            self.jobs[i].extension = ext.into();
            self.save(i)?;
            match fs::hard_link(&source, &dst) {
                Ok(()) => {
                    self.jobs[i].stage = "Completed".into();
                    self.jobs[i].finished = Some(now());
                    self.save(i)?;
                    return Ok(());
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(message(e)),
            }
        }
        unreachable!()
    }
}
