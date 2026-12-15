use super::*;
use std::{
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    process::Command,
};
const DATA: &str = "/System/Volumes/Data";
pub fn startup() -> PathBuf {
    DATA.into()
}
pub fn disk(path: &Path) -> Result<u32> {
    crate::mac::disk(path)
}
pub fn trash(home: PathBuf) -> Result<PathBuf> {
    Ok(home.join(".Trash"))
}
pub fn trash_name(path: &Path, _: &fs::Metadata) -> Option<PathBuf> {
    Some(path.file_name()?.into())
}
pub fn ordinary(m: &fs::Metadata) -> bool {
    !m.is_symlink() && std::os::macos::fs::MetadataExt::st_flags(m) & 0x40000000 == 0
}
pub fn directory(path: &Path) -> Result<Identity> {
    let m = fs::symlink_metadata(path).map_err(denied)?;
    if !m.is_dir() || !ordinary(&m) || path.canonicalize().map_err(denied)? != path {
        return Err("history_denied");
    }
    Ok(Identity(m.dev(), m.ino()))
}
pub fn file(path: &Path) -> Result<(File, Identity)> {
    if path.extension().is_some_and(|ext| ext == "icloud")
        || path.canonicalize().map_err(denied)? != path
    {
        return Err("history_denied");
    }
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(denied)?;
    let m = f.metadata().map_err(denied)?;
    if !ordinary(&m) || !m.is_file() || m.nlink() != 1 {
        return Err("history_denied");
    }
    Ok((f, Identity(m.dev(), m.ino())))
}

// /Users/... and /System/Volumes/Data/Users/... may be the same directory.
// Compare the actual directory IDs before translating any firmlink.
pub fn relative(live: &Path) -> Result<PathBuf> {
    let rel = live
        .strip_prefix(DATA)
        .or_else(|_| live.strip_prefix("/"))
        .map_err(|_| "invalid_folder")?;
    let mapped = startup().join(rel);
    if directory(live)? != directory(&mapped)? {
        return Err("history_scope");
    }
    Ok(rel.to_owned())
}
pub fn is_startup(path: &Path) -> bool {
    path == Path::new("/")
        || fs::metadata(DATA)
            .ok()
            .zip(fs::metadata(path).ok())
            .is_some_and(|(a, b)| a.dev() == b.dev())
}
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
pub fn versions(live: &Path) -> Result<Vec<(String, String)>> {
    relative(live)?;
    let result = Command::new("/usr/sbin/diskutil")
        .args(["apfs", "listSnapshots", "-plist", DATA])
        .output();
    let mut names = Vec::new();
    let mut read = false;
    if let Ok(out) = result {
        if let Ok(p) = plist::from_bytes::<plist::Value>(&out.stdout) {
            if let Some(list) = p
                .as_dictionary()
                .and_then(|d| d.get("Snapshots"))
                .and_then(|v| v.as_array())
            {
                read = out.status.success();
                for row in list {
                    if let Some(n) = row
                        .as_dictionary()
                        .and_then(|d| d.get("Name").or_else(|| d.get("SnapshotName")))
                        .and_then(|v| v.as_string())
                    {
                        names.push(n.to_string());
                    }
                }
            }
        }
    }
    if names.is_empty() {
        if let Ok(out) = Command::new("/usr/bin/tmutil")
            .args(["listlocalsnapshots", DATA])
            .output()
        {
            if out.status.success() {
                read = true;
                names.extend(
                    String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .filter(|n| n.starts_with("com.apple.TimeMachine."))
                        .map(String::from),
                )
            }
        }
    }
    if !read {
        return Err("history_denied");
    }
    names.retain(|n| safe_name(n) && !n.starts_with("com.apple.os.update"));
    names.sort_unstable();
    names.dedup();
    Ok(names
        .into_iter()
        .rev()
        .take(64)
        .map(|n| {
            let label = n
                .strip_prefix("com.apple.TimeMachine.")
                .unwrap_or(&n)
                .trim_end_matches(".local")
                .to_owned();
            (n, label)
        })
        .collect())
}

// A private, non-browsable mount of ONE existing snapshot. No create/delete
// snapshot operations. Never recursively remove a mountpoint (even on error).
pub struct Mount {
    dir: PathBuf,
}
impl Drop for Mount {
    fn drop(&mut self) {
        let _ = Command::new("/usr/sbin/diskutil")
            .arg("unmount")
            .arg(&self.dir)
            .output();
        let _ = fs::remove_dir(&self.dir);
    }
}
pub fn version(live: &Path, token: &str) -> Result<(PathBuf, Option<Mount>)> {
    let rel = relative(live)?;
    if !safe_name(token) || !versions(live)?.iter().any(|(k, _)| k == token) {
        return Err("history_missing");
    }
    let dir = tempfile::Builder::new()
        .prefix("DiskOtter-")
        .tempdir_in("/private/tmp")
        .map_err(denied)?
        .keep();

    let args = [
        "-o",
        "rdonly,nobrowse,nosuid,nodev,noexec",
        "-s",
        token,
        DATA,
    ];
    if !Command::new("/sbin/mount_apfs")
        .args(args)
        .arg(&dir)
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let _ = fs::remove_dir(&dir);
        return Err("snapshot_mount");
    }
    let m = Mount { dir };
    let root = m.dir.join(rel);
    if directory(&root)?.1 != directory(live)?.1 {
        return Err("directory_changed");
    }
    Ok((root, Some(m)))
}
