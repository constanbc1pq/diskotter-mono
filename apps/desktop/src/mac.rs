//! Resolve a local file to exactly one physical device. Never treat APFS
//! volume, snapshot or synthesized container numbers as whole disks.
use serde::Deserialize;
use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
    process::Command,
};
type Result<T> = std::result::Result<T, &'static str>;
const UNKNOWN: &str = "unknown_disk";
#[derive(Deserialize)]
struct Info {
    #[serde(rename = "DeviceIdentifier")]
    device: String,
    #[serde(rename = "APFSPhysicalStores")]
    stores: Option<Vec<Store>>,
    #[serde(rename = "MountPoint")]
    mount: String,
}
#[derive(Deserialize)]
struct Store {
    #[serde(rename = "APFSPhysicalStore")]
    device: String,
}
#[derive(Deserialize)]
struct List {
    #[serde(rename = "AllDisksAndPartitions")]
    disks: Vec<Whole>,
}
#[derive(Deserialize)]
struct Whole {
    #[serde(rename = "DeviceIdentifier")]
    device: String,
    #[serde(rename = "Partitions", default)]
    partitions: Vec<Slice>,
}
#[derive(Deserialize)]
struct Slice {
    #[serde(rename = "DeviceIdentifier")]
    device: String,
}

fn owner(info: &Info, list: &List) -> Result<u32> {
    let id = match info.stores.as_deref() {
        Some([s]) => &s.device,
        Some(_) => return Err(UNKNOWN),
        None => &info.device,
    };
    let mut matches = list
        .disks
        .iter()
        .filter(|d| d.device == *id || d.partitions.iter().any(|s| s.device == *id));
    let disk = matches.next().ok_or(UNKNOWN)?;
    if matches.next().is_some() {
        return Err(UNKNOWN);
    }
    disk.device
        .strip_prefix("disk")
        .ok_or(UNKNOWN)?
        .parse()
        .map_err(|_| UNKNOWN)
}
fn command(mut cmd: Command) -> Result<Vec<u8>> {
    let out = cmd
        .env_clear()
        .env("LC_ALL", "C")
        .output()
        .map_err(|_| UNKNOWN)?;
    if out.status.success() && out.stdout.len() < 8 * 1024 * 1024 {
        Ok(out.stdout)
    } else {
        Err(UNKNOWN)
    }
}
fn query<T: serde::de::DeserializeOwned>(args: &[&str]) -> Result<T> {
    let mut cmd = Command::new("/usr/sbin/diskutil");
    cmd.args(args);
    plist::from_bytes(&command(cmd)?).map_err(|_| UNKNOWN)
}
pub fn disk(path: &Path) -> Result<u32> {
    if !path.is_absolute() || path.canonicalize().map_err(|_| UNKNOWN)? != path {
        return Err(UNKNOWN);
    }
    let before = fs::symlink_metadata(path).map_err(|_| UNKNOWN)?;
    if !before.is_file() && !before.is_dir() {
        return Err(UNKNOWN);
    }
    // df follows macOS firmlinks. Confirm the block device against stat,
    // even when mount names contain whitespace or line breaks.
    let mut cmd = Command::new("/bin/df");
    cmd.arg("-P").arg(path);
    let data = command(cmd)?;
    let node = std::str::from_utf8(&data)
        .map_err(|_| UNKNOWN)?
        .lines()
        .nth(1)
        .and_then(|v| v.split_ascii_whitespace().next())
        .ok_or(UNKNOWN)?;
    let suffix = node.strip_prefix("/dev/disk").ok_or(UNKNOWN)?;
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit() || b == b's') {
        return Err(UNKNOWN);
    }
    let device = fs::symlink_metadata(node).map_err(|_| UNKNOWN)?;
    if !device.file_type().is_block_device() || device.rdev() != before.dev() {
        return Err(UNKNOWN);
    }
    let info: Info = query(&["info", "-plist", node])?;
    if !info.mount.starts_with('/')
        || node.strip_prefix("/dev/") != Some(info.device.as_str())
        || fs::metadata(&info.mount).map_err(|_| UNKNOWN)?.dev() != before.dev()
    {
        return Err(UNKNOWN);
    }
    let number = owner(&info, &query(&["list", "-plist", "physical"])?)?;
    let after = fs::symlink_metadata(path).map_err(|_| UNKNOWN)?;
    if after.dev() != before.dev() || after.ino() != before.ino() {
        return Err(UNKNOWN);
    }
    Ok(number)
}

#[test]
fn volumes_and_snapshots_share_a_physical_owner() {
    let list = List {
        disks: vec![Whole {
            device: "disk7".into(),
            partitions: vec![Slice {
                device: "disk7s2".into(),
            }],
        }],
    };
    let store = || Store {
        device: "disk7s2".into(),
    };
    let mut info = Info {
        device: "disk9s1s1".into(),
        stores: Some(vec![store()]),
        mount: "/".into(),
    };
    assert_eq!(owner(&info, &list), Ok(7));
    info.device = "disk9s5".into();
    assert_eq!(owner(&info, &list), Ok(7));
    info.stores = Some(vec![store(), store()]);
    assert_eq!(owner(&info, &list), Err(UNKNOWN));
    info.stores = None;
    assert_eq!(owner(&info, &list), Err(UNKNOWN));
    info.device = "disk7s2".into();
    assert_eq!(owner(&info, &list), Ok(7));
}
#[test]
#[ignore = "requires a native macOS host with a local physical checkout"]
fn native_checkout() {
    let p = std::env::current_dir().unwrap().canonicalize().unwrap();
    let dir = disk(&p).unwrap();
    assert_eq!(disk(&p.join("Cargo.toml")), Ok(dir));
    assert_eq!(disk(Path::new("Cargo.toml")), Err(UNKNOWN));
}
