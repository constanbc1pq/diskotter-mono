//! Optional, in-process, read-only access to the APFS store behind the
//! startup Data volume. No privileged reader, whole disk or user device paths.
use super::*;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
const LOCKED: &str = "startup_protected";

pub(super) struct Store {
    handle: Mutex<Option<fs::File>>,
    bytes: u64,
    sector: u64,
    generation: u64,
    device: u64,
    node: PathBuf,
}
impl Store {
    pub(super) fn close(&self) {
        if let Ok(mut file) = self.handle.lock() {
            file.take();
        }
    }
    pub(super) fn confirm(&self) -> Result<()> {
        let meta = fs::symlink_metadata(&self.node).map_err(|_| "device_changed")?;
        if self.generation != epoch()
            || !meta.file_type().is_block_device()
            || meta.rdev() != self.device
        {
            return Err("device_changed");
        }
        Ok(())
    }
}
impl Source for Store {
    fn len(&self) -> u64 {
        self.bytes
    }
    fn read(&self, off: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        if n > MAX_WINDOW || off > self.bytes || n as u64 > self.bytes - off {
            return Err(ReadError::Bounds);
        }
        if n == 0 {
            return Ok(vec![]);
        }
        let base = off / self.sector * self.sector;
        let len = ((off + n as u64).div_ceil(self.sector) * self.sector - base) as usize;
        let mut buf = vec![0; len];
        let guard = self.handle.lock().map_err(|_| ReadError::InvalidSource)?;
        let file = guard.as_ref().ok_or(ReadError::InvalidSource)?;
        if self.generation != epoch() {
            return Err(ReadError::InvalidSource);
        }
        file.read_exact_at(&mut buf, base)?;
        let skip = (off - base) as usize;
        Ok(buf[skip..skip + n].to_vec())
    }
}
pub fn open_startup(path: &Path, number: u32) -> Result<Binding> {
    let generation = epoch();
    let data = crate::history::startup();
    let (owner, info) = resolve(&data)?;
    if number != owner || generation == 0 || info.mount != data.to_string_lossy() {
        return Err(UNKNOWN);
    }
    let [store] = info.stores.as_deref().ok_or(UNKNOWN)? else {
        return Err(UNKNOWN);
    };
    let name = &store.device;
    if !name
        .strip_prefix(&format!("disk{number}s"))
        .is_some_and(|n| n.parse::<u32>().is_ok())
    {
        return Err(UNKNOWN);
    }
    let status = status(name)?;
    if text(&status, "Content") != "Apple_APFS"
        || field(&status, "Whole").and_then(Value::as_boolean) != Some(false)
    {
        return Err(UNKNOWN);
    }
    let bytes = field(&status, "TotalSize")
        .or_else(|| field(&status, "Size"))
        .and_then(Value::as_unsigned_integer)
        .ok_or(UNKNOWN)?;
    let sector = field(&status, "DeviceBlockSize")
        .and_then(Value::as_unsigned_integer)
        .ok_or(UNKNOWN)?;
    if !matches!(sector, 512 | 4096) || bytes < 4096 || bytes % sector != 0 {
        return Err(UNKNOWN);
    }
    let list = volumes()?;
    let container = rows(&list, "Containers")
        .iter()
        .find(|v| matches!(rows(v,"PhysicalStores"),[s] if text(s,"DeviceIdentifier")==name))
        .ok_or(UNKNOWN)?;
    let vol = rows(container, "Volumes")
        .iter()
        .find(|v| {
            text(v, "DeviceIdentifier") == info.device
                && rows(v, "Roles")
                    .iter()
                    .any(|r| r.as_string() == Some("Data"))
        })
        .ok_or(UNKNOWN)?;
    if ["Locked", "FileVault", "Encrypted"]
        .iter()
        .any(|k| field(vol, k).and_then(Value::as_boolean) == Some(true))
    {
        return Err(LOCKED);
    }
    let volume = uuid::Uuid::parse_str(text(vol, "APFSVolumeUUID"))
        .map_err(|_| UNKNOWN)?
        .simple()
        .to_string()
        .to_uppercase();
    let rel = crate::history::relative(path)?;
    let pin = if rel.as_os_str().is_empty() {
        None
    } else {
        let m = local(path)?;
        Some(Pin {
            path: path.to_owned(),
            ino: m.ino(),
            dev: m.dev(),
            relative: rel.to_str().ok_or(UNKNOWN)?.into(),
        })
    };
    let node = PathBuf::from("/dev").join(name);
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&node)
        .map_err(|_| LOCKED)?;
    let meta = file.metadata().map_err(|_| UNKNOWN)?;
    if !meta.file_type().is_block_device() {
        return Err(UNKNOWN);
    }
    let raw = Store {
        handle: Mutex::new(Some(file)),
        bytes,
        sector,
        generation,
        device: meta.rdev(),
        node,
    };
    let head = raw.read(0, 4096).map_err(|_| LOCKED)?;
    if head.get(32..36) != Some(b"NXSB") {
        return Err(LOCKED);
    }
    let stamp = format!("{:x}", Sha256::digest(format!("{name}:{volume}:{bytes}")));
    let pick = Pick {
        parts: Vec::new(),
        volume: Some(volume),
        node: info.device,
        number,
        time: generation,
        label: "APFS · Data".into(),
        scope: "volume",
        imaging: false,
    };
    let b = Binding {
        permit: Authorization { pick, pin },
        startup: Some(raw),
        regions: vec![Region { start: 0, bytes }],
        readers: vec![],
        stamp,
    };
    b.confirm()?;
    Ok(b)
}
