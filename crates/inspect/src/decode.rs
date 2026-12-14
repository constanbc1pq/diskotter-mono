//! Optional, operator-configured decoder. Only an inherited input descriptor
//! crosses the process boundary. Do not accept programs or flags from IPC.
use super::{Report, Status};
use serde::Serialize;
use std::{
    fs::File,
    io::{Read, Seek, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Serialize)]
pub struct Decode {
    pub status: &'static str,
    pub frames: u64,
    pub expected_frames: u64,
    pub audio_tracks: usize,
    pub elapsed_ms: u64,
}
pub fn verify(file: File, report: &Report, active: impl Fn() -> bool) -> Decode {
    run(Some(file), None, report, active)
}
/// Stream only checked, bounded bytes to the isolated decoder. Move a tail
/// index in memory so a non-seekable pipe works without creating a temp file.
pub fn memory(bytes: Vec<u8>, active: impl Fn() -> bool) -> Decode {
    let data = super::remux::fast_start(&bytes).unwrap_or(bytes);
    let parsed = super::inspect(data.len() as u64, |o, n| {
        Some(data.get(o as usize..o as usize + n)?.to_vec())
    });
    run(None, Some(data), &parsed.report, active)
}
fn run(
    mut file: Option<File>,
    payload: Option<Vec<u8>>,
    report: &Report,
    active: impl Fn() -> bool,
) -> Decode {
    let mut video = report.tracks.iter().filter(|t| t.kind == "video");
    let mut result = Decode {
        status: "unchecked",
        frames: 0,
        expected_frames: video.next().map_or(0, |t| t.samples as u64),
        audio_tracks: report.tracks.iter().filter(|t| t.kind == "audio").count(),
        elapsed_ms: 0,
    };
    if report.checks.structure != Status::StructureReadable
        || result.expected_frames == 0
        || video.next().is_some()
        || file.as_mut().is_some_and(|f| f.rewind().is_err())
    {
        return result;
    }
    let Some(path) = std::env::var_os("DISKOTTER_FFMPEG")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
    else {
        return result;
    };
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.env_remove("FFREPORT")
        .env_remove("AV_LOG_FORCE_COLOR")
        .args([
            "-nostdin",
            "-nostats",
            "-loglevel",
            "error",
            "-xerror",
            "-err_detect",
            "explode",
            "-max_alloc",
            "134217728",
            "-threads",
            "1",
            "-protocol_whitelist",
            if file.is_some() { "fd" } else { "pipe" },
            "-f",
            "mov",
            "-enable_drefs",
            "0",
            "-use_absolute_path",
            "0",
            "-i",
            if file.is_some() { "fd:" } else { "pipe:0" },
            "-map",
            "0:v:0",
            "-map",
            "0:a?",
            "-fps_mode",
            "passthrough",
            "-progress",
            "pipe:1",
            "-f",
            "null",
            "-",
        ])
        .stdin(file.map(Stdio::from).unwrap_or_else(Stdio::piped))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let start = Instant::now();
    let Ok(mut child) = cmd.spawn() else {
        return result;
    };
    let writer = payload.map(|data| {
        let mut input = child.stdin.take().unwrap();
        std::thread::spawn(move || input.write_all(&data).is_ok())
    });
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let progress = std::thread::spawn(move || {
        let mut output = String::new();
        let _ = stdout.take(128 * 1024).read_to_string(&mut output);
        output
    });
    let errors = std::thread::spawn(move || {
        std::io::copy(&mut stderr, &mut std::io::sink()).unwrap_or(1) > 0
    });
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if active() && start.elapsed() < Duration::from_secs(60) => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                result.status = "interrupted";
                break false;
            }
        }
    };
    let output = progress.join().unwrap_or_default();
    let input_ok = writer.is_none_or(|w| w.join().unwrap_or(false));
    let errors = errors.join().unwrap_or(true) || !input_ok;
    result.frames = output
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("frame=")?.trim().parse().ok())
        .unwrap_or(0);
    result.elapsed_ms = start.elapsed().as_millis() as u64;
    if result.status != "interrupted" {
        result.status = if success
            && !errors
            && output.contains("progress=end")
            && result.frames == result.expected_frames
        {
            "decoded"
        } else {
            "not_verified"
        }
    }
    result
}
