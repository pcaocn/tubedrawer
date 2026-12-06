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
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub video: String,
    pub title: String,
    pub author: String,
    pub quality: String,
    pub folder: PathBuf,
    pub stage: String,
    pub error: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    pub file: Option<PathBuf>,
    pub resolution: u32,
    pub extension: String,
    pub bytes: u64,
    pub total: u64,
    #[serde(default)]
    pub track: String,
    #[serde(default)]
    pub track_done: bool,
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
    _instance: fs::File,
}
pub fn valid_video(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
pub fn valid_quality(s: &str) -> bool {
    matches!(s, "best" | "1080" | "720")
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
            },
        };
        let mut q = Self {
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
                if work.parent() == Some(q.jobs[i].folder.as_path())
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
    pub fn enqueue(&mut self, videos: Vec<String>, quality: String) -> Result<()> {
        if !valid_quality(&quality) || videos.iter().any(|s| !valid_video(s)) {
            return Err("Invalid video or quality".into());
        }
        let mut added = Vec::<Job>::new();
        let tx = self.db.transaction().map_err(message)?;
        for video in videos {
            if self.jobs.iter().chain(added.iter()).any(|j| {
                j.video == video
                    && j.quality == quality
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
                quality: quality.clone(),
                folder: self.settings.folder.clone(),
                stage: "Queued".into(),
                error: None,
                error_code: None,
                file: None,
                resolution: 0,
                extension: String::new(),
                bytes: 0,
                total: 0,
                track: String::new(),
                track_done: false,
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
        if !matches!(ext, "mp4" | "webm") {
            return Err("Unsupported output type".into());
        }
        let source = work.join(format!("result.{ext}"));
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
