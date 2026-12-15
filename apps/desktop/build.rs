fn main() {
    println!("cargo:rerun-if-changed=../../config/public.json");
    tauri_build::build()
}
