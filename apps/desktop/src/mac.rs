//! Resolve a local file to exactly one physical device. Never treat APFS
//! volume, snapshot or synthesized container numbers as whole disks.
use crate::language;
use serde::Deserialize;
use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
    process::Command,
};
type Result<T> = std::result::Result<T, &'static str>;
const UNKNOWN: &str = "unknown_source_disk";
#[derive(Deserialize)]
struct Info {
    #[serde(rename = "DeviceIdentifier")]
    device: String,
    #[serde(rename = "APFSPhysicalStores")]
    stores: Option<Vec<Store>>,
    #[serde(rename = "MountPoint")]
    mount: String,
    // Derived from the matched APFS volume, never from user-supplied paths.
    #[serde(skip)]
    data_volume: startup::DataVolume,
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
    Ok(resolve(path)?.0)
}
fn resolve(path: &Path) -> Result<(u32, Info)> {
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
    let info = mounted(node)?;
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
    Ok((number, info))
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
        data_volume: Default::default(),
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

use diskotter_macread::{epoch, Medium, Reader};
use diskotter_ntfs::recovery::apple::{Catalog, Region};
use diskotter_source::{ReadError, Source, MAX_WINDOW};
use plist::Value;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_dictionary()?.get(key)
}
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    field(v, key).and_then(Value::as_string).unwrap_or("")
}
fn rows<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    field(v, key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn volumes() -> Result<Value> {
    query(&["apfs", "list", "-plist"])
}
fn mounted(node: &str) -> Result<Info> {
    let data: Value = query(&["info", "-plist", node])?;
    let mut info: Info = plist::from_value(&data).map_err(|_| UNKNOWN)?;
    let container = text(&data, "APFSContainerReference");
    if !container.is_empty() {
        let list = volumes()?;
        let c = rows(&list, "Containers")
            .iter()
            .find(|x| text(x, "ContainerReference") == container)
            .ok_or(UNKNOWN)?;
        let [one] = rows(c, "PhysicalStores") else {
            return Err(UNKNOWN);
        };
        let name = text(one, "DeviceIdentifier");
        if name.is_empty()
            || info
                .stores
                .as_ref()
                .is_some_and(|s| s.len() != 1 || s[0].device != name)
        {
            return Err(UNKNOWN);
        }
        info.data_volume = startup::data_volume(&data, c);
        info.stores = Some(vec![Store {
            device: name.into(),
        }]);
    }
    Ok(info)
}

#[derive(Clone)]
struct Part {
    medium: Medium,
    stamp: String,
}
#[derive(Clone)]
struct Pick {
    parts: Vec<Part>,
    volume: Option<String>,
    node: String,
    number: u32,
    time: u64,
    label: String,
    scope: &'static str,
    imaging: bool,
}
#[derive(Serialize)]
pub struct Choice {
    scope: &'static str,
    id: String,
    label: String,
}
static CHOICES: OnceLock<Mutex<HashMap<String, Pick>>> = OnceLock::new();
fn catalog() -> &'static Mutex<HashMap<String, Pick>> {
    CHOICES.get_or_init(Default::default)
}
pub fn clear() {
    if let Ok(mut map) = catalog().lock() {
        map.clear()
    }
}
fn status(name: &str) -> Result<Value> {
    let data: Value = query(&["info", "-plist", name])?;
    if text(&data, "DeviceIdentifier") != name
        || matches!(text(&data, "SMARTStatus"), "Failing" | "Failed")
        || field(&data, "RAIDSetUUID").is_some()
    {
        return Err("device_disabled");
    }
    Ok(data)
}
fn part(m: Medium, d: &Value) -> Part {
    let stamp = format!(
        "{}/{}/{}/{}/{}/{}/{}/{}",
        m.model,
        m.bus,
        m.base,
        m.bytes,
        m.sector,
        text(d, "DiskUUID"),
        text(d, "MediaUUID"),
        text(d, "VolumeUUID")
    );
    Part { medium: m, stamp }
}
fn enumerate(imaging: bool) -> Result<Vec<Pick>> {
    let time = epoch();
    if time == 0 {
        return Err(UNKNOWN);
    }
    let disks: List = query(&["list", "-plist", "physical"])?;
    let boot = owner(&mounted("/")?, &disks)?;
    let settings = crate::session::settings();
    let apfs = volumes().unwrap_or(Value::Array(vec![]));
    let mut all = Vec::new();
    for disk in disks.disks {
        let Some(number) = disk
            .device
            .strip_prefix("disk")
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if number == boot {
            continue;
        }
        let Ok(m) = Medium::describe(&disk.device) else {
            continue;
        };
        if m.whole != disk.device
            || m.base != 0
            || settings
                .disabled_buses
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&m.bus))
            || settings
                .disabled_models
                .iter()
                .any(|x| !x.is_empty() && m.model.to_lowercase().contains(&x.to_lowercase()))
        {
            continue;
        }
        let Ok(desc) = status(&disk.device) else {
            continue;
        };
        let label = format!(
            "{} · {} · {:.2} GB · {}",
            m.model,
            m.bus,
            m.bytes as f64 / 1e9,
            m.name
        );
        let pick = |parts, volume, node, label, scope| Pick {
            scope,
            parts,
            volume,
            node,
            number,
            time,
            label,
            imaging,
        };
        if imaging {
            all.push(pick(
                vec![part(m, &desc)],
                None,
                String::new(),
                label,
                "disk",
            ));
            continue;
        }
        let mut group = Vec::new();
        let mut choices = Vec::new();
        let mut end = 0;
        let mut valid = true;
        let mut names: Vec<String> = disk.partitions.into_iter().map(|x| x.device).collect();
        if names.is_empty() {
            names.push(disk.device.clone())
        }
        for name in names {
            let Ok(d) = status(&name) else { continue };
            let ty = text(&d, "Content");
            let apple = ty == "Apple_APFS"
                || ty.eq_ignore_ascii_case("7C3457EF-0000-11AA-AA11-00306543ECAC");
            if !apple
                && !matches!(
                    ty,
                    "Apple_HFS"
                        | "Apple_HFSX"
                        | "Windows_NTFS"
                        | "Microsoft Basic Data"
                        | "DOS_FAT_32"
                        | "DOS_FAT_32_LBA"
                        | "Windows_FAT_32"
                        | "Microsoft Basic Data Partition"
                )
                && !matches!(
                    text(&d, "FilesystemType"),
                    "ntfs" | "msdos" | "exfat" | "hfs"
                )
            {
                continue;
            }
            let Ok(v) = Medium::describe(&name) else {
                continue;
            };
            if v.whole != m.name
                || v.base < end
                || v.base.checked_add(v.bytes).is_none_or(|e| e > m.bytes)
            {
                valid = false;
                break;
            }
            end = v.base + v.bytes;
            let p = part(v, &d);
            let title = format!("{label} / {name} · {ty}");
            if apple {
                let Some(c)=rows(&apfs,"Containers").iter().find(|c|matches!(rows(c,"PhysicalStores"),[one] if text(one,"DeviceIdentifier")==name)) else{continue};
                if field(c, "Fusion").and_then(Value::as_boolean) == Some(true) {
                    continue;
                }
                for vol in rows(c, "Volumes") {
                    if !rows(vol, "Roles").is_empty()
                        || field(vol, "Locked").and_then(Value::as_boolean) == Some(true)
                    {
                        continue;
                    }
                    let Ok(uuid) = uuid::Uuid::parse_str(text(vol, "APFSVolumeUUID")) else {
                        continue;
                    };
                    let node = text(vol, "DeviceIdentifier");
                    if node.is_empty() {
                        continue;
                    }
                    choices.push(pick(
                        vec![p.clone()],
                        Some(uuid.simple().to_string().to_uppercase()),
                        node.into(),
                        format!("{title} / {} · {node}", text(vol, "Name")),
                        "volume",
                    ));
                }
            }
            group.push(p.clone());
            choices.push(pick(
                vec![p],
                None,
                if apple { String::new() } else { name },
                title,
                "partition",
            ));
        }
        if valid && !group.is_empty() {
            all.push(pick(group, None, String::new(), label, "group"));
            all.extend(choices)
        }
    }
    if epoch() != time {
        return Err("device_changed");
    }
    Ok(all)
}
pub fn list(imaging: bool) -> Result<Vec<Choice>> {
    clear();
    let choices = enumerate(imaging)?;
    let mut guard = catalog().lock().map_err(|_| "busy")?;
    guard.clear();
    Ok(choices
        .into_iter()
        .map(|choice| {
            let id = uuid::Uuid::new_v4().to_string();
            let label = choice.label.clone();
            let scope = choice.scope;
            guard.insert(id.clone(), choice);
            Choice { id, label, scope }
        })
        .collect())
}
struct Pin {
    path: PathBuf,
    dev: u64,
    ino: u64,
    relative: String,
}
impl Pin {
    fn new(path: &Path, mount: &str) -> Result<Self> {
        let meta = local(path)?;
        if !meta.is_dir() {
            return Err("invalid_folder");
        }
        let relative = path
            .strip_prefix(mount)
            .ok()
            .and_then(Path::to_str)
            .filter(|s| !s.is_empty())
            .ok_or("invalid_scope")?;
        Ok(Self {
            path: path.into(),
            dev: meta.dev(),
            ino: meta.ino(),
            relative: relative.into(),
        })
    }
    fn verify(&self) -> Result<()> {
        let m = local(&self.path)?;
        if m.ino() != self.ino || m.dev() != self.dev {
            return Err("source_changed");
        }
        Ok(())
    }
}
pub struct Authorization {
    pick: Pick,
    pin: Option<Pin>,
}
pub fn authorize(id: &str, folder: Option<PathBuf>, imaging: bool) -> Result<Authorization> {
    let (pick, pin) = if let Some(path) = folder {
        if imaging || !id.is_empty() {
            return Err("invalid_scope");
        }
        let (number, mount) = resolve(&path)?;
        let pin = Pin::new(&path, &mount.mount)?;
        let mut choices = enumerate(false)?
            .into_iter()
            .filter(|p| p.node == mount.device && p.number == number);
        let pick = choices.next().ok_or("mac_system")?;
        if choices.next().is_some() {
            return Err(UNKNOWN);
        }
        (pick, Some(pin))
    } else {
        let mut choices = catalog().lock().map_err(|_| "busy")?;
        let pick = choices.remove(id).ok_or("stale_handle")?;
        choices.clear();
        (pick, None)
    };
    if pick.imaging != imaging || epoch() != pick.time {
        return Err("device_changed");
    }
    Ok(Authorization { pick, pin })
}
impl Authorization {
    pub fn description(&self) -> String {
        let scope = self
            .pin
            .as_ref()
            .map(|p| p.relative.as_str())
            .unwrap_or_else(|| match self.pick.scope {
                "disk" => language::whole(),
                "group" => language::eligible(),
                _ => language::selected(),
            });
        format!("{}\n{}\n{}", self.pick.label, scope, language::read())
    }
    pub fn open(self) -> Result<Binding> {
        let mut readers = vec![];
        let mut hash = Sha256::new();
        let mut regions = vec![];
        for p in &self.pick.parts {
            hash.update(p.stamp.as_bytes());
            let r = p.medium.open()?;
            let region = Region {
                start: p.medium.base,
                bytes: r.len(),
            };
            regions.push(region);
            if self.pick.imaging {
                for start in [0, r.len() / 2, r.len().saturating_sub(65536)] {
                    hash.update(
                        r.read(start, (r.len() - start).min(65536) as usize)
                            .map_err(|_| "read_error")?,
                    );
                }
            }
            readers.push(r)
        }
        hash.update(self.pick.volume.as_deref().unwrap_or_default());
        let binding = Binding {
            permit: self,
            startup: None,
            regions,
            readers,
            stamp: format!("{:x}", hash.finalize()),
        };
        binding.confirm()?;
        Ok(binding)
    }
}
mod startup;
pub use startup::{history_source, open_startup};
pub struct Binding {
    startup: Option<startup::Store>,
    permit: Authorization,
    pub regions: Vec<Region>,
    readers: Vec<Reader>,
    pub stamp: String,
}
impl Binding {
    pub fn startup(&self) -> bool {
        self.startup.is_some()
    }
    pub fn number(&self) -> u32 {
        self.permit.pick.number
    }
    pub fn label(&self) -> String {
        self.permit.pick.label.clone()
    }
    pub fn volume(&self) -> Option<&str> {
        self.permit.pick.volume.as_deref()
    }
    pub fn pinned(&self) -> bool {
        self.permit.pin.is_some()
    }
    pub fn close(&self) {
        if let Some(s) = &self.startup {
            s.close()
        }
        for r in &self.readers {
            r.close()
        }
    }
    pub fn confirm(&self) -> Result<()> {
        let p = &self.permit.pick;
        if p.time != epoch() {
            return Err("device_changed");
        }
        if let Some(s) = &self.startup {
            s.confirm()?
        }
        for v in &p.parts {
            if Medium::describe(&v.medium.name)? != v.medium {
                return Err("device_changed");
            }
        }
        if let Some(pin) = &self.permit.pin {
            pin.verify()?
        }
        Ok(())
    }
    pub fn scope(&self, c: &Catalog, i: usize) -> Option<usize> {
        let pin = self.permit.pin.as_ref()?;
        let v = c.views.get(i)?;
        let apple = matches!(v.format, "APFS" | "HFS+" | "HFSX");
        let hit = v.matching_folder(&pin.relative, apple.then_some(pin.ino))?;
        let d = &v.folders[hit];
        if apple && v.kind != "current" {
            let live = c
                .views
                .iter()
                .find(|l| l.offset == v.offset && l.uuid == v.uuid && l.kind == "current")?;
            let reference = &live.folders[live.matching_folder(&pin.relative, Some(pin.ino))?];
            if reference.born != d.born || d.born == 0 {
                return None;
            }
        }
        Some(hit)
    }
}
impl Source for Binding {
    fn len(&self) -> u64 {
        self.regions
            .last()
            .map(|v| v.start + v.bytes)
            .unwrap_or_default()
    }
    fn read(&self, off: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        if let Some(s) = &self.startup {
            return s.read(off, n);
        }
        for (r, region) in self.readers.iter().zip(&self.regions) {
            if let Some(at) = off.checked_sub(region.start) {
                if at < region.bytes && n as u64 <= region.bytes - at {
                    return r.read(at, n);
                }
            }
        }
        Err(ReadError::Bounds)
    }
}

fn local(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path).map_err(|_| "mac_permission")?;
    if (!m.is_file() && !m.is_dir())
        || std::os::macos::fs::MetadataExt::st_flags(&m) & 0x40000000 != 0
        || path.canonicalize().map_err(|_| "mac_permission")? != path
        || path.extension().is_some_and(|e| e == "icloud")
    {
        return Err("mac_placeholder");
    }
    Ok(m)
}
struct FileRef {
    path: PathBuf,
    offset: u64,
    len: u64,
    ino: u64,
    modified: std::time::SystemTime,
}
pub struct Logical {
    root: Pin,
    files: Vec<FileRef>,
    len: u64,
    skipped: usize,
    pub number: u32,
    pub stamp: String,
    epoch: u64,
}
impl Logical {
    pub fn open(path: PathBuf) -> Result<Self> {
        let time = epoch();
        let meta = local(&path)?;
        if !meta.is_dir() || time == 0 {
            return Err("invalid_folder");
        }
        let (number, mount) = resolve(&path)?;
        let root = Pin {
            path: path.clone(),
            dev: meta.dev(),
            ino: meta.ino(),
            relative: String::new(),
        };
        if path == Path::new(&mount.mount) {
            return Err("invalid_scope");
        }
        let mut index = Self {
            number,
            root,
            files: vec![],
            len: 0,
            skipped: 0,
            stamp: String::new(),
            epoch: time,
        };
        let mut todo = vec![path];
        let mut budget = 50000usize;
        while let Some(dir) = todo.pop() {
            index.confirm()?;
            let Ok(it) = fs::read_dir(&dir) else {
                index.skipped += 1;
                continue;
            };
            for entry in it {
                budget = budget.checked_sub(1).ok_or("image_too_large")?;
                let Ok(e) = entry else {
                    index.skipped += 1;
                    continue;
                };
                let file = e.path();
                let Ok(m) = local(&file) else {
                    index.skipped += 1;
                    continue;
                };
                if m.dev() != index.root.dev || file.to_str().is_none() {
                    index.skipped += 1;
                    continue;
                }
                if m.is_dir() {
                    todo.push(file);
                    continue;
                }
                if m.nlink() != 1 || m.len() == 0 || m.len() > 8 << 30 {
                    index.skipped += 1;
                    continue;
                }
                index.files.push(FileRef {
                    path: file,
                    offset: 0,
                    len: m.len(),
                    ino: m.ino(),
                    modified: m.modified().map_err(|_| "read_error")?,
                })
            }
        }
        if index.files.is_empty() {
            return Err("mac_no_files");
        }
        index.files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut hash = Sha256::new();
        hash.update(index.root.ino.to_le_bytes());
        hash.update(text(&status(&mount.device)?, "VolumeUUID"));
        for f in &mut index.files {
            f.offset = index.len;
            index.len = index.len.checked_add(f.len).ok_or("image_too_large")?;
            hash.update(f.ino.to_le_bytes());
            hash.update(f.len.to_le_bytes());
            hash.update(format!("{:?}", f.modified));
        }
        index.stamp = format!("{:x}", hash.finalize());
        Ok(index)
    }
    pub fn entries(&self, recursive: bool) -> (Vec<(String, u64, u64)>, usize) {
        (
            self.files
                .iter()
                .filter_map(|f| {
                    let rel = f.path.strip_prefix(&self.root.path).ok()?;
                    if !recursive && rel.components().count() != 1 {
                        return None;
                    }
                    Some((rel.to_str()?.to_owned(), f.offset, f.len))
                })
                .collect(),
            self.skipped,
        )
    }
    pub fn confirm(&self) -> Result<()> {
        if epoch() != self.epoch {
            return Err("device_changed");
        }
        self.root.verify()
    }
}
impl Source for Logical {
    fn len(&self) -> u64 {
        self.len
    }
    fn read(&self, off: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        use std::os::unix::fs::{FileExt, OpenOptionsExt};
        let bad = || ReadError::InvalidSource;
        self.confirm().map_err(|_| bad())?;
        let i = self
            .files
            .partition_point(|e| e.offset <= off)
            .checked_sub(1)
            .ok_or_else(bad)?;
        let f = &self.files[i];
        let at = off - f.offset;
        if n > MAX_WINDOW || at > f.len || n as u64 > f.len - at {
            return Err(ReadError::Bounds);
        }
        let valid = |m: fs::Metadata| {
            m.is_file()
                && m.dev() == self.root.dev
                && m.ino() == f.ino
                && m.len() == f.len
                && m.modified().ok() == Some(f.modified)
                && m.nlink() == 1
        };
        if !valid(local(&f.path).map_err(|_| bad())?) {
            return Err(bad());
        }
        let fd = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&f.path)
            .map_err(|_| bad())?;
        let mut bytes = vec![0; n];
        if !valid(fd.metadata().map_err(|_| bad())?)
            || fd.read_exact_at(&mut bytes, at).is_err()
            || !valid(fd.metadata().map_err(|_| bad())?)
        {
            return Err(bad());
        }
        Ok(bytes)
    }
}

use crate::jobs::{Jobs, Mode};
use serde_json::{json, Value as Json};
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Devices {
        imaging: bool,
    },
    Open {
        id: String,
        finder: bool,
        imaging: bool,
    },
    Logical,
    Views {
        id: String,
    },
    Reselect {
        id: String,
    },
    Scan {
        id: String,
        view: Option<usize>,
        folder: Option<usize>,
        recursive: bool,
        formatted: bool,
    },
    Status,
    Register,
    Revoke,
    Epoch,
}
async fn worker<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|_| "worker_failed")?
}
pub(crate) async fn consent(title: &str, message: &str) -> bool {
    use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult};
    let proceed = language::confirm();
    matches!(
        AsyncMessageDialog::new()
            .set_title(title)
            .set_description(message)
            .set_buttons(MessageButtons::OkCancelCustom(proceed.into(),language::cancel().into()))
            .show()
            .await,
        MessageDialogResult::Custom(label) if label==proceed
    )
}
pub async fn command_ipc(input: Json, jobs: Jobs) -> Result<Json> {
    let action: Request = serde_json::from_value(input).map_err(|_| "invalid_scope")?;
    if crate::smoke()
        && !matches!(
            action,
            Request::Views { .. } | Request::Scan { .. } | Request::Reselect { .. }
        )
    {
        return Err("invalid_mode");
    }
    match action {
        Request::Epoch => Ok(
            json!({"epoch":epoch().to_string(),"arrivals":diskotter_macread::arrivals().to_string()}),
        ),
        Request::Devices { imaging } => worker(move || Ok(json!(list(imaging)?))).await,
        Request::Status | Request::Register | Request::Revoke => {
            let code = match action {
                Request::Register => 1,
                Request::Revoke => 2,
                _ => 0,
            };
            if code != 0 {
                if !consent(
                    language::access(),
                    if code == 1 {
                        language::enable()
                    } else {
                        language::revoke()
                    },
                )
                .await
                {
                    return Err("permission_cancelled");
                }
                jobs.revoke_mac()?;
            }
            worker(move || Ok(json!(diskotter_macread::registration(code)))).await
        }
        Request::Logical => {
            let Some(folder) = rfd::AsyncFileDialog::new()
                .set_title(language::logical())
                .pick_folder()
                .await
            else {
                return Ok(Json::Null);
            };
            worker(move || {
                Ok(json!(jobs.open_mac(
                    Mode::Logical,
                    None,
                    Some(Logical::open(folder.path().into())?)
                )?))
            })
            .await
        }
        Request::Open {
            id,
            finder,
            imaging,
        } => {
            let folder = if finder {
                let Some(path) = rfd::AsyncFileDialog::new()
                    .set_title(language::finder())
                    .pick_folder()
                    .await
                else {
                    return Ok(Json::Null);
                };
                Some(path.path().to_owned())
            } else {
                None
            };
            if let Some(p) = folder.as_ref().filter(|p| crate::history::is_startup(p)) {
                if imaging || !id.is_empty() {
                    return Err("invalid_scope");
                }
                let target = if p == Path::new("/") {
                    crate::history::startup()
                } else {
                    p.clone()
                };
                return worker(move || crate::history::prepare(target, false)).await;
            }
            let grant = worker(move || authorize(&id, folder, imaging)).await?;
            if !consent(language::access(), &grant.description()).await {
                return Err("permission_cancelled");
            }
            worker(move || {
                Ok(json!(jobs.open_mac(
                    if imaging { Mode::Imaging } else { Mode::Apple },
                    Some(grant.open()?),
                    None
                )?))
            })
            .await
        }
        Request::Reselect { id } => worker(move || Ok(json!(jobs.mac_reselect(&id)?))).await,
        Request::Views { id } => {
            worker(move || {
                let data = jobs.find(&id)?.mac_views()?;
                jobs.find(&id)?;
                Ok(data)
            })
            .await
        }
        Request::Scan {
            id,
            view,
            folder,
            recursive,
            formatted,
        } => {
            worker(move || {
                let data = jobs
                    .find(&id)?
                    .mac_scan(view, folder, recursive, formatted)?;
                jobs.find(&id)?;
                Ok(data)
            })
            .await
        }
    }
}
