use serde::Serialize;
use std::{process::Command, sync::{Arc, atomic::{AtomicBool, Ordering}}};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri::{
    Emitter, Manager, State,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
};
use tubedrawer::{
    queue::{DownloadFormat, Job, Queue, Result, Settings, message},
    runner::Runtime,
    tools::{self, ToolStatus},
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
fn terminal_output(runtime: State<Runtime>, after: u64) -> Vec<tubedrawer::output::OutputLine> {
    runtime.output.since(after)
}
#[tauri::command]
fn enqueue(runtime: State<Runtime>, videos: Vec<String>, format: Option<DownloadFormat>) -> Result<()> {
    runtime.queue.lock().unwrap().enqueue_format(videos, format.unwrap_or_default())?;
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
fn remove_record(runtime: State<Runtime>, id: String) -> Result<()> {
    runtime.queue.lock().unwrap().remove_record(&id)?;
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
#[tauri::command]
fn download_tools(runtime: State<Runtime>) -> ToolStatus {
    let status = tools::status();
    runtime.set_tools_ready(status.missing.is_empty());
    status
}
#[tauri::command]
async fn combine_completed(runtime: State<'_, Runtime>, ids: Vec<String>, destination: std::path::PathBuf, fetch_matching: bool) -> Result<tubedrawer::combine::CombineResult> {
    let runtime = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || runtime.combine(&ids, destination, fetch_matching)).await.map_err(message)?
}
#[tauri::command]
async fn install_download_tools(runtime: State<'_, Runtime>, ffmpeg_only: Option<bool>) -> Result<ToolStatus> {
    let status = tauri::async_runtime::spawn_blocking(move || tools::install(ffmpeg_only.unwrap_or(false)))
        .await
        .map_err(message)??;
    runtime.set_tools_ready(status.missing.is_empty());
    Ok(status)
}
#[tauri::command]
fn homebrew_website() -> Result<()> {
    let status = Command::new("/usr/bin/open")
        .arg("https://brew.sh/")
        .status()
        .map_err(message)?;
    if status.success() {
        Ok(())
    } else {
        Err("Could not open the Homebrew website".into())
    }
}
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .menu(|app| {
            let prefs = MenuItem::with_id(app, "settings", "Settings…", true, Some("CmdOrCtrl+,"))?;
            let quit = MenuItem::with_id(app, "quit", "Quit TubeDrawer", true, Some("CmdOrCtrl+Q"))?;
            let application = Submenu::with_items(
                app,
                "TubeDrawer",
                true,
                &[
                    &prefs,
                    &PredefinedMenuItem::separator(app)?,
                    &quit,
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
            if event.id().as_ref() == "quit" {
                app.exit(0);
            } else if event.id().as_ref() == "settings" {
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
                window.app_handle().exit(0);
            }
        })
        .setup(|app| {
            let q = Queue::open(&app.path().app_data_dir()?, app.path().download_dir()?)?;
            let handle = app.handle().clone();
            let runtime = Runtime::new(q, std::env::current_exe()?, move || {
                let _ = handle.emit("queue-changed", ());
            });
            app.manage(runtime.clone());
            runtime.monitor_completed();
            runtime.set_tools_ready(tools::status().missing.is_empty());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            terminal_output,
            combine_completed,
            enqueue,
            settings,
            cancel,
            retry,
            remove_record,
            playlist,
            open_item,
            download_tools,
            install_download_tools,
            homebrew_website
        ])
        .build(tauri::generate_context!())
        .expect("Unable to start TubeDrawer");
    let prompt_open = Arc::new(AtomicBool::new(false));
    app.run(move |handle, event| match event {
        tauri::RunEvent::Reopen { .. } => {
            if let Some(w) = handle.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }
        tauri::RunEvent::ExitRequested { api, .. } => {
            let runtime = handle.state::<Runtime>();
            if runtime.prepare_idle_quit() {
                runtime.shutdown();
                return;
            }
            api.prevent_exit();
            if prompt_open.swap(true, Ordering::AcqRel) {
                return;
            }
            let pending = prompt_open.clone();
            let app = handle.clone();
            let mut dialog = handle.dialog()
                .message("Quitting will interrupt active downloads and exports.")
                .title("Quit TubeDrawer?")
                .buttons(MessageDialogButtons::OkCancelCustom("Quit".into(), "Keep Working".into()));
            if let Some(window) = handle.get_webview_window("main") {
                dialog = dialog.parent(&window);
            }
            dialog.show(move |quit| {
                if quit {
                    app.state::<Runtime>().shutdown();
                    app.exit(0);
                } else {
                    pending.store(false, Ordering::Release);
                }
            });
        }
        _ => {}
    });
}
