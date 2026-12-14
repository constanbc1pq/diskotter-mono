#![forbid(unsafe_code)]
mod export;
mod jobs;
use jobs::{Jobs, Mode, Outcome, Selection, Ticket};
use tauri::State;
fn smoke() -> bool {
    cfg!(debug_assertions) && std::env::args().any(|s| s == "--smoke-test")
}

#[tauri::command]
fn workspace_ready() -> bool {
    smoke()
}

#[tauri::command]
fn smoke_done(app: tauri::AppHandle) {
    if smoke() {
        println!("DISKOTTER_UI_READY");
        app.exit(0)
    }
}

#[tauri::command]
async fn choose(mode: Mode, jobs: State<'_, Jobs>) -> Result<Option<Ticket>, &'static str> {
    // The smoke harness selects generated files by fixed names only, never IPC paths.
    #[cfg(debug_assertions)]
    if smoke() {
        let name = match mode {
            Mode::Video => "PRIVATE_MARKER.mp4",
            Mode::Folder => "FOLDER.img",
            Mode::Card => "PRIVATE_MARKER.img",
            Mode::Deleted | Mode::Formatted => "PRIVATE_MARKER_NTFS.img",
        };
        return jobs
            .open(mode, &std::path::Path::new("qa/generated").join(name))
            .map(Some);
    }
    let dialog = rfd::AsyncFileDialog::new();
    let dialog = if mode == Mode::Video {
        dialog.add_filter("Video copy", &["mp4", "mov"])
    } else {
        dialog.add_filter("Raw image", &["img", "raw", "dd"])
    };
    let Some(file) = dialog.pick_file().await else {
        return Ok(None);
    };
    jobs.open(mode, file.path()).map(Some)
}
#[tauri::command]
async fn list_folders(id: String, jobs: State<'_, Jobs>) -> Result<Vec<String>, &'static str> {
    let job = jobs.find(&id)?;
    let list = tauri::async_runtime::spawn_blocking(move || job.list_folders())
        .await
        .map_err(|_| "worker_failed")??;
    jobs.find(&id)?;
    Ok(list)
}
#[tauri::command]
fn change_folder(id: String, jobs: State<'_, Jobs>) -> Result<Ticket, &'static str> {
    jobs.change_folder(&id)
}
#[tauri::command]
async fn start(
    id: String,
    scope: Option<Selection>,
    jobs: State<'_, Jobs>,
) -> Result<Outcome, &'static str> {
    let job = jobs.find(&id)?;
    let result = tauri::async_runtime::spawn_blocking(move || job.run(scope))
        .await
        .map_err(|_| "worker_failed")??;
    jobs.find(&id)?;
    Ok(result)
}
#[tauri::command]
fn progress(id: String, jobs: State<'_, Jobs>) -> Result<String, &'static str> {
    Ok(jobs.find(&id)?.progress())
}
#[tauri::command]
fn close_job(id: String, jobs: State<'_, Jobs>) -> Result<(), &'static str> {
    jobs.close(&id)
}
#[tauri::command]
fn preview(
    id: String,
    layout: usize,
    item: usize,
    jobs: State<'_, Jobs>,
) -> Result<Vec<u8>, &'static str> {
    let j = jobs.find(&id)?;
    let data = j.results()?;
    let file = data
        .get(layout)
        .and_then(|v| v.candidates.get(item))
        .ok_or("invalid_selection")?;
    file.preview(&*j).map_err(|_| "read_error")
}
#[tauri::command]
async fn save_candidates(
    id: String,
    layout: usize,
    items: Vec<usize>,
    jobs: State<'_, Jobs>,
) -> Result<usize, &'static str> {
    let job = jobs.find(&id)?;
    if !cfg!(windows) {
        return Err("windows_only");
    }
    if items.is_empty() || items.len() > 1000 {
        return Err("invalid_selection");
    }
    let Some(dir) = rfd::AsyncFileDialog::new()
        .set_title("Select a folder on a separate physical drive")
        .pick_folder()
        .await
    else {
        return Ok(0);
    };
    let path = dir.path().to_owned();
    tauri::async_runtime::spawn_blocking(move || export::save(&job, layout, items, &path))
        .await
        .map_err(|_| "worker_failed")?
}
fn main() {
    tauri::Builder::default()
        .manage(Jobs::default())
        .invoke_handler(tauri::generate_handler![
            workspace_ready,
            smoke_done,
            choose,
            start,
            list_folders,
            change_folder,
            progress,
            preview,
            save_candidates,
            close_job
        ])
        .run(tauri::generate_context!())
        .expect("unable to start DiskOtter");
}
