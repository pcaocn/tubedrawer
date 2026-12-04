use serde::Serialize;
use std::{path::PathBuf, process::Command};
use tauri::{
    Emitter, Manager, State,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
};
use tubedrawer::{
    queue::{Job, Queue, Result, Settings, message, valid_video},
    runner::Runtime,
};

#[derive(Serialize)]
struct Snapshot {
    jobs: Vec<Job>,
    settings: Settings,
}
#[tauri::command]
fn snapshot(runtime: State<Runtime>) -> Snapshot {
    let q = runtime.queue.lock().unwrap();
    Snapshot {
        jobs: q.jobs.clone(),
        settings: q.settings.clone(),
    }
}
#[tauri::command]
fn enqueue(runtime: State<Runtime>, videos: Vec<String>, quality: String) -> Result<()> {
    runtime.queue.lock().unwrap().enqueue(videos, quality)?;
    runtime.pump();
    Ok(())
}
#[tauri::command]
fn settings(runtime: State<Runtime>, prefs: Settings) -> Result<()> {
    runtime.queue.lock().unwrap().preferences(prefs)?;
    runtime.pump();
    Ok(())
}
#[tauri::command]
fn cancel(runtime: State<Runtime>, id: String) -> Result<()> {
    runtime.cancel(&id)
}
#[tauri::command]
fn remove_failed(runtime: State<Runtime>, id: String) -> Result<()> {
    runtime.queue.lock().unwrap().remove_failed(&id)?;
    runtime.notify();
    Ok(())
}
#[tauri::command]
fn retry(runtime: State<Runtime>, id: String) -> Result<()> {
    runtime.retry(&id)
}
#[tauri::command]
async fn playlist(runtime: State<'_, Runtime>, id: String) -> Result<serde_json::Value> {
    let r = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || r.playlist(&id))
        .await
        .map_err(message)?
}
#[tauri::command]
fn open_video(runtime: State<Runtime>, id: String) -> Result<()> {
    let video = {
        let q = runtime.queue.lock().unwrap();
        q.jobs[q.index(&id)?].video.clone()
    };
    if !valid_video(&video) {
        return Err("Invalid YouTube video ID".into());
    }
    let status = Command::new("/usr/bin/open")
        .arg(format!("https://www.youtube.com/watch?v={video}"))
        .status()
        .map_err(message)?;
    if !status.success() {
        return Err("macOS could not open this video".into());
    }
    Ok(())
}
#[tauri::command]
fn open_item(runtime: State<Runtime>, id: Option<String>, reveal: bool) -> Result<()> {
    let q = runtime.queue.lock().unwrap();
    let mut cmd = Command::new("/usr/bin/open");
    let path = match id {
        None => q.settings.folder.clone(),
        Some(id) => {
            let j = &q.jobs[q.index(&id)?];
            if j.stage != "Completed" {
                return Err("Download is incomplete".into());
            }
            if reveal {
                cmd.arg("-R");
            }
            j.file.clone().ok_or("Missing output path")?
        }
    };
    drop(q);
    if !path.exists() {
        return Err("The file or folder has moved.".into());
    }
    if !cmd.arg(path).status().map_err(message)?.success() {
        return Err("macOS could not open this item".into());
    }
    Ok(())
}
fn worker_path() -> std::io::Result<PathBuf> {
    let path = std::env::current_exe()?.with_file_name("tubedrawer-worker");
    #[cfg(debug_assertions)]
    if !path.is_file() {
        return Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("binaries/tubedrawer-worker-aarch64-apple-darwin"));
    }
    Ok(path)
}
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .menu(|app| {
            let prefs = MenuItem::with_id(app, "settings", "Settings…", true, Some("CmdOrCtrl+,"))?;
            let application = Submenu::with_items(
                app,
                "TubeDrawer",
                true,
                &[
                    &prefs,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::quit(app, None)?,
                ],
            )?;
            let edit = Submenu::with_items(
                app,
                "Edit",
                true,
                &[
                    &PredefinedMenuItem::copy(app, None)?,
                    &PredefinedMenuItem::paste(app, None)?,
                    &PredefinedMenuItem::select_all(app, None)?,
                ],
            )?;
            Menu::with_items(app, &[&application, &edit])
        })
        .on_menu_event(|app, event| {
            if event.id().as_ref() == "settings" {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
                let _ = app.emit("show-settings", ());
            }
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(|app| {
            let q = Queue::open(&app.path().app_data_dir()?, app.path().download_dir()?)?;
            let handle = app.handle().clone();
            let runtime = Runtime::new(q, worker_path()?, move || {
                let _ = handle.emit("queue-changed", ());
            });
            app.manage(runtime.clone());
            runtime.pump();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot, enqueue, settings, cancel, retry, remove_failed, playlist, open_item, open_video
        ])
        .build(tauri::generate_context!())
        .expect("Unable to start TubeDrawer");
    app.run(|handle, event| match event {
        tauri::RunEvent::Reopen { .. } => {
            if let Some(w) = handle.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }
        tauri::RunEvent::ExitRequested { .. } => handle.state::<Runtime>().shutdown(),
        _ => {}
    });
}
