#![forbid(unsafe_code)]
mod jobs;
use jobs::{Jobs, Mode, Outcome, Ticket};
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
        let name = if mode == Mode::Video {
            "PRIVATE_MARKER.mp4"
        } else {
            "PRIVATE_MARKER.img"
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
async fn start(id: String, jobs: State<'_, Jobs>) -> Result<Outcome, &'static str> {
    let job = jobs.find(&id)?;
    let result = tauri::async_runtime::spawn_blocking(move || job.run())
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
fn main() {
    tauri::Builder::default()
        .manage(Jobs::default())
        .invoke_handler(tauri::generate_handler![
            workspace_ready,
            smoke_done,
            choose,
            start,
            progress,
            close_job
        ])
        .run(tauri::generate_context!())
        .expect("unable to start DiskOtter");
}
