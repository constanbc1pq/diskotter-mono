#![forbid(unsafe_code)]
#[tauri::command]
fn workspace_ready(app: tauri::AppHandle) -> &'static str {
    if cfg!(debug_assertions) && std::env::args().any(|s| s == "--smoke-test") {
        println!("DISKOTTER_UI_READY");
        app.exit(0);
    }
    "Ready"
}
fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![workspace_ready])
        .run(tauri::generate_context!())
        .expect("unable to start DiskOtter");
}
