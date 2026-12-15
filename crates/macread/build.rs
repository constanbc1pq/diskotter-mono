use std::process::Command;
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-changed=native/Reader.m");
    println!("cargo:rerun-if-changed=../../config/public.json");
    let out = std::env::var("OUT_DIR").unwrap();
    let settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string("../../config/public.json").unwrap())
            .unwrap();
    let team = settings["apple_team_id"].as_str().unwrap_or("");
    assert!(
        team.is_empty()
            || team.len() == 10
                && team
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    );
    let arch = if std::env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "aarch64" {
        "arm64"
    } else {
        "x86_64"
    };
    let mut clang = Command::new("xcrun");
    clang
        .args([
            "clang",
            "-arch",
            arch,
            "-mmacosx-version-min=12.0",
            "-fobjc-arc",
            "-fblocks",
            "-O2",
            "-c",
            "native/Reader.m",
            "-o",
        ])
        .arg(format!("{out}/reader.o"))
        .arg(format!("-DOTTER_TEAM=\"{team}\""));
    assert!(clang.status().unwrap().success());
    assert!(Command::new("ar")
        .args([
            "rcs",
            &format!("{out}/libotteraccess.a"),
            &format!("{out}/reader.o")
        ])
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-lib=static=otteraccess");
    for f in [
        "Foundation",
        "DiskArbitration",
        "IOKit",
        "ServiceManagement",
        "AppKit",
    ] {
        println!("cargo:rustc-link-lib=framework={f}")
    }
}
