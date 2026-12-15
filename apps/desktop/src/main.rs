#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod export;
mod history;
mod jobs;
mod language;
#[cfg(windows)]
mod live;
#[cfg(target_os = "macos")]
mod mac;
mod session;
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
fn local_folder_enabled() -> bool {
    #[cfg(windows)]
    {
        !smoke()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[tauri::command]
async fn physical_disks(imaging: bool) -> Result<serde_json::Value, &'static str> {
    #[cfg(windows)]
    if !smoke() {
        let rows = tauri::async_runtime::spawn_blocking(move || live::list(imaging))
            .await
            .map_err(|_| "worker_failed")??;
        return serde_json::to_value(rows).map_err(|_| "report_failed");
    }
    let _ = imaging;
    Err("windows_only")
}
#[tauri::command]
async fn choose_disk(
    id: String,
    mode: Mode,
    jobs: State<'_, Jobs>,
) -> Result<Ticket, &'static str> {
    #[cfg(windows)]
    if !smoke() {
        let state = jobs.inner().clone();
        return tauri::async_runtime::spawn_blocking(move || state.open_disk(&id, mode))
            .await
            .map_err(|_| "worker_failed")?;
    }
    let _ = (id, mode, jobs);
    Err("windows_only")
}
#[tauri::command]
async fn choose_local_folder(
    app: tauri::AppHandle,
    place: Option<history::Place>,
    jobs: State<'_, Jobs>,
) -> Result<Option<Ticket>, &'static str> {
    #[cfg(windows)]
    {
        if !local_folder_enabled() {
            return Err("volume_unavailable");
        }
        let Some(path) = history::location(&app, place.unwrap_or(history::Place::Folder)).await?
        else {
            return Ok(None);
        };
        let shared = jobs.inner().clone();
        tauri::async_runtime::spawn_blocking(move || shared.open_local(path))
            .await
            .map_err(|_| "worker_failed")?
            .map(Some)
    }
    #[cfg(not(windows))]
    {
        let _ = (jobs, app, place);
        Err("windows_only")
    }
}

#[tauri::command]
async fn choose(mode: Mode, jobs: State<'_, Jobs>) -> Result<Option<Ticket>, &'static str> {
    // The smoke harness selects generated files by fixed names only, never IPC paths.
    #[cfg(debug_assertions)]
    if smoke() {
        let name = match mode {
            Mode::Apple | Mode::Research | Mode::Anonymous | Mode::Logical => "APPLE.img",
            Mode::Video => "PRIVATE_MARKER.mp4",
            Mode::Folder => "FOLDER.img",
            Mode::Card | Mode::Fragments | Mode::Imaging => "PRIVATE_MARKER.img",
            Mode::Deleted | Mode::Formatted => "PRIVATE_MARKER_NTFS.img",
        };
        return jobs
            .open(mode, &std::path::Path::new("qa/generated").join(name))
            .map(Some);
    }
    let dialog = rfd::AsyncFileDialog::new();
    let dialog = if mode == Mode::Video {
        dialog.add_filter(language::video(), &["mp4", "mov"])
    } else {
        dialog.add_filter(language::image(), &["img", "raw", "dd"])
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
async fn close_job(id: String, jobs: State<'_, Jobs>) -> Result<(), &'static str> {
    let jobs = jobs.inner().clone();
    tauri::async_runtime::spawn_blocking(move || jobs.close(&id))
        .await
        .map_err(|_| "worker_failed")?
}
#[tauri::command]
async fn preview(
    id: String,
    layout: usize,
    item: usize,
    jobs: State<'_, Jobs>,
) -> Result<serde_json::Value, &'static str> {
    let j = jobs.find(&id)?;
    tauri::async_runtime::spawn_blocking(move || {
        j.confirm_source()?;
        let data = j.results()?;
        let file = data
            .get(layout)
            .and_then(|v| v.candidates.get(item))
            .ok_or("invalid_selection")?;
        let bytes = file.preview(&*j).map_err(|_| "read_error")?;
        let evidence = file.validate(&*j);
        j.check()?;
        Ok(serde_json::json!({"bytes":bytes,"evidence":evidence,"spans":file.range_summary()}))
    })
    .await
    .map_err(|_| "worker_failed")?
}
/// Bounded, hash-verified preview for the selected candidate. No path
/// protocol, local HTTP listener or on-disk preview cache is exposed.
#[tauri::command]
async fn preview_media(
    id: String,
    layout: usize,
    item: usize,
    jobs: State<'_, Jobs>,
) -> Result<tauri::ipc::Response, &'static str> {
    let j = jobs.find(&id)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        j.confirm_source()?;
        let data = j.results()?;
        let f = data
            .get(layout)
            .and_then(|l| l.candidates.get(item))
            .ok_or("invalid_selection")?;
        let len = f.length.parse::<usize>().map_err(|_| "invalid_size")?;
        if len == 0 || len > 16 << 20 {
            return Err("preview_limit");
        }
        let head = f.preview(&*j).map_err(|_| "read_error")?;
        if !head.starts_with(&[255, 216, 255]) && head.get(4..8) != Some(b"ftyp") {
            return Err("invalid_selection");
        }
        let mut bytes = Vec::with_capacity(len);
        f.stream(&*j, |b| {
            if j.check().is_err() || b.len() > len - bytes.len() {
                return false;
            }
            bytes.extend_from_slice(b);
            true
        })
        .map_err(|_| "source_changed")?;
        j.check()?;
        Ok::<_, &'static str>(bytes)
    })
    .await
    .map_err(|_| "worker_failed")??;
    jobs.find(&id)?;
    Ok(tauri::ipc::Response::new(bytes))
}
#[tauri::command]
async fn load_batch(
    id: String,
    layout: usize,
    jobs: State<'_, Jobs>,
) -> Result<Option<Vec<usize>>, &'static str> {
    let job = jobs.find(&id)?;
    #[cfg(any(windows, target_os = "macos"))]
    {
        let Some(folder) = rfd::AsyncFileDialog::new()
            .set_title(language::batch())
            .pick_folder()
            .await
        else {
            return Ok(None);
        };
        let selection = tauri::async_runtime::spawn_blocking(move || {
            export::reopen(&job, layout, folder.path())
        })
        .await
        .map_err(|_| "worker_failed")??;
        jobs.find(&id)?;
        Ok(Some(selection))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (job, layout);
        Err("windows_only")
    }
}
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Hint {
    version: u8,
    mode: Mode,
    input: String,
    layout: usize,
    recursive: Option<bool>,
    count: usize,
}

#[tauri::command]
async fn task_hint() -> Result<Option<Hint>, &'static str> {
    use std::io::Read;
    let Some(dir) = rfd::AsyncFileDialog::new()
        .set_title(language::task())
        .pick_folder()
        .await
    else {
        return Ok(None);
    };
    let file = dir.path().join("scan.json");
    if !file.is_file() || file.is_symlink() {
        return Err("invalid_batch");
    }
    let f = std::fs::File::open(file).map_err(|_| "invalid_batch")?;
    let hint: Hint = serde_json::from_reader(f.take(1024)).map_err(|_| "invalid_batch")?;
    if hint.version != 2
        || hint.layout > 65535
        || !(1..=1000).contains(&hint.count)
        || !matches!(
            hint.input.as_str(),
            "physical" | "image" | "logical" | "history"
        )
        || matches!(hint.mode, Mode::Video | Mode::Imaging)
        || (!matches!(hint.mode, Mode::Apple | Mode::Research | Mode::Logical)
            && hint.recursive.is_some() != (hint.mode == Mode::Folder))
    {
        return Err("invalid_batch");
    }
    Ok(Some(hint))
}
#[tauri::command]
fn preferences() -> serde_json::Value {
    let prefs = session::public();
    #[cfg(target_os = "macos")]
    let prefs = {
        let mut value = prefs;
        value["language"] = serde_json::json!(if diskotter_macread::prefers_chinese() {
            "zh-CN"
        } else {
            "en"
        });
        value
    };
    prefs
}

#[tauri::command]
async fn set_language(window: tauri::WebviewWindow, language: String) -> Result<(), &'static str> {
    language::set(&window, &language)
}

async fn confirm_output(job: &jobs::Job, ordinary_confirmed: Option<bool>) -> bool {
    // Only the format advisory lives in the UI. Keep media isolation and
    // privileged read confirmations in their native trust boundary.
    if cfg!(target_os = "macos")
        && matches!(job.mode, Mode::Apple | Mode::Research | Mode::Logical)
        && ordinary_confirmed != Some(true)
    {
        return false;
    }
    #[cfg(target_os = "macos")]
    if job.input_type() == "image" && !mac::consent(language::save(), language::isolate()).await {
        return false;
    }
    true
}
#[tauri::command]
async fn batch_action(
    id: String,
    ordinary_confirmed: Option<bool>,
    layout: usize,
    items: Vec<usize>,
    action: String,
    jobs: State<'_, Jobs>,
) -> Result<Option<serde_json::Value>, &'static str> {
    let job = jobs.find(&id)?;
    if items.is_empty() || items.len() > 1000 {
        return Err("invalid_selection");
    }
    if matches!(action.as_str(), "check" | "retry")
        && !confirm_output(&job, ordinary_confirmed).await
    {
        return Ok(None);
    }
    let title = if action == "check" {
        language::save_task()
    } else {
        language::original_batch()
    };
    let Some(dir) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .pick_folder()
        .await
    else {
        return Ok(None);
    };
    let target = if action == "retry" {
        let Some(out) = rfd::AsyncFileDialog::new()
            .set_title(language::copy())
            .pick_folder()
            .await
        else {
            return Ok(None);
        };
        Some(out.path().to_owned())
    } else {
        None
    };
    tauri::async_runtime::spawn_blocking(move || {
        session::handle(&job, layout, items, dir.path(), &action, target.as_deref())
    })
    .await
    .map_err(|_| "worker_failed")?
    .map(Some)
}
#[tauri::command]
async fn save_candidates(
    id: String,
    ordinary_confirmed: Option<bool>,
    layout: usize,
    items: Vec<usize>,
    jobs: State<'_, Jobs>,
) -> Result<usize, &'static str> {
    let job = jobs.find(&id)?;
    if !session::preview() {
        return Err("authorization_required");
    }
    if !cfg!(any(windows, target_os = "macos")) {
        return Err("windows_only");
    }
    if items.is_empty() || items.len() > 1000 {
        return Err("invalid_selection");
    }
    if !confirm_output(&job, ordinary_confirmed).await {
        return Ok(0);
    }
    let Some(dir) = rfd::AsyncFileDialog::new()
        .set_title(language::destination())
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
#[tauri::command]
async fn image_disk(id: String, jobs: State<'_, Jobs>) -> Result<Option<String>, &'static str> {
    let job = jobs.find(&id)?;
    #[cfg(any(windows, target_os = "macos"))]
    {
        let Some(dir) = rfd::AsyncFileDialog::new()
            .set_title(language::image_target())
            .pick_folder()
            .await
        else {
            return Ok(None);
        };
        return tauri::async_runtime::spawn_blocking(move || export::image(&job, dir.path()))
            .await
            .map_err(|_| "worker_failed")?
            .map(Some);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = job;
        Err("windows_only")
    }
}

#[tauri::command]
async fn mac_control(
    request: serde_json::Value,
    jobs: State<'_, Jobs>,
) -> Result<serde_json::Value, &'static str> {
    #[cfg(target_os = "macos")]
    {
        mac::command_ipc(request, jobs.inner().clone()).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (request, jobs);
        Err("invalid_mode")
    }
}
fn main() {
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some("--unregister-reader") {
        let status = diskotter_macread::registration(0);
        let ok = status == 0 || status == 3 || diskotter_macread::registration(2) == 0;
        std::process::exit(if ok { 0 } else { 1 })
    }
    #[cfg(windows)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == live::FLAG)
    {
        std::process::exit(if live::serve().is_ok() { 0 } else { 1 })
    }
    tauri::Builder::default()
        .manage(Jobs::default())
        .invoke_handler(tauri::generate_handler![
            workspace_ready,
            history::history_locations,
            history::history_open,
            mac_control,
            preferences,
            set_language,
            task_hint,
            batch_action,
            smoke_done,
            choose,
            local_folder_enabled,
            choose_local_folder,
            physical_disks,
            image_disk,
            choose_disk,
            start,
            list_folders,
            change_folder,
            progress,
            preview,
            preview_media,
            save_candidates,
            load_batch,
            close_job
        ])
        .build(tauri::generate_context!())
        .expect("unable to start DiskOtter")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if matches!(event, tauri::RunEvent::Exit) {
                use tauri::Manager;
                let _ = app.state::<Jobs>().revoke_mac();
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}
