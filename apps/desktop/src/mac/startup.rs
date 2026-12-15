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
// An unlocked FileVault volume can supply ordinary files and snapshots, but
// that does not make the bytes in its underlying physical store plaintext.
#[derive(Default, Debug, PartialEq)]
pub(super) enum DataVolume {
    #[default]
    Unverified,
    Protected,
    Ready(uuid::Uuid),
}

pub(super) fn data_volume(info: &Value, container: &Value) -> DataVolume {
    let mut matches = rows(container, "Volumes").iter().filter(|volume| {
        text(volume, "DeviceIdentifier") == text(info, "DeviceIdentifier")
            && rows(volume, "Roles")
                .iter()
                .any(|x| x.as_string() == Some("Data"))
    });
    let Some(volume) = matches.next() else {
        return DataVolume::Unverified;
    };
    if matches.next().is_some() || text(info, "DeviceIdentifier").is_empty() {
        return DataVolume::Unverified;
    }
    let mut encryption_known = false;
    for record in [info, volume] {
        for key in [
            "Locked",
            "FileVault",
            "Encryption",
            "Encrypted",
            "CryptoMigrationOn",
        ] {
            if let Some(flag) = field(record, key) {
                match flag.as_boolean() {
                    Some(true) => return DataVolume::Protected,
                    Some(false) => encryption_known |= matches!(key, "Encryption" | "Encrypted"),
                    None => return DataVolume::Unverified,
                }
            }
        }
    }
    if !encryption_known {
        return DataVolume::Unverified;
    }
    match uuid::Uuid::parse_str(text(volume, "APFSVolumeUUID")) {
        Ok(id) => DataVolume::Ready(id),
        Err(_) => DataVolume::Unverified,
    }
}

fn partition_geometry(meta: &Value, number: u32, name: &str) -> Result<(u64, u64)> {
    // diskutil info -plist reports WholeDisk on current macOS. Some
    // inventories use Whole. Require an explicit, unambiguous partition.
    let mut verified = false;
    for key in ["WholeDisk", "Whole"] {
        if let Some(value) = field(meta, key) {
            if value.as_boolean() != Some(false) {
                return Err(UNKNOWN);
            }
            verified = true;
        }
    }
    let parent = format!("disk{number}");
    if !verified
        || text(meta, "DeviceIdentifier") != name
        || !name.strip_prefix(&format!("{parent}s")).is_some_and(|v| {
            v.bytes().all(|b| b.is_ascii_digit()) && v.parse::<u32>().is_ok_and(|n| n > 0)
        })
        || field(meta, "ParentWholeDisk").is_some_and(|v| v.as_string() != Some(parent.as_str()))
        || field(meta, "PartitionMapPartition").is_some_and(|v| v.as_boolean() != Some(true))
        || !(text(meta, "Content") == "Apple_APFS"
            || text(meta, "Content").eq_ignore_ascii_case("7C3457EF-0000-11AA-AA11-00306543ECAC"))
    {
        return Err(UNKNOWN);
    }
    let bytes = field(meta, "TotalSize")
        .or_else(|| field(meta, "Size"))
        .and_then(Value::as_unsigned_integer)
        .ok_or(UNKNOWN)?;
    let sector = field(meta, "DeviceBlockSize")
        .and_then(Value::as_unsigned_integer)
        .ok_or(UNKNOWN)?;
    if !matches!(sector, 512 | 4096) || bytes < 4096 || bytes % sector != 0 {
        return Err(UNKNOWN);
    }
    Ok((bytes, sector))
}

// Metadata only. Never open a device just to show the list of recovery choices.
fn eligible_store(number: u32, info: &Info) -> Result<(String, String, u64, u64)> {
    if Path::new(&info.mount) != crate::history::startup() {
        return Err(UNKNOWN);
    }
    let id = match &info.data_volume {
        DataVolume::Protected => return Err("startup_encrypted"),
        DataVolume::Unverified => return Err(UNKNOWN),
        DataVolume::Ready(id) => id,
    };
    let [store] = info.stores.as_deref().ok_or(UNKNOWN)? else {
        return Err(UNKNOWN);
    };
    let name = &store.device;
    let (bytes, sector) = partition_geometry(&status(name)?, number, name)?;
    Ok((
        name.clone(),
        id.simple().to_string().to_uppercase(),
        bytes,
        sector,
    ))
}

// Failure to qualify for the optional raw reader must not disable comparison
// of OS-authorized snapshots, backups or the current user's Trash.
pub fn history_source(path: &Path, startup: bool) -> Result<(u32, Option<&'static str>)> {
    let (number, info) = resolve(path)?;
    let blocked = if startup {
        eligible_store(number, &info).err()
    } else {
        None
    };
    Ok((number, blocked))
}

pub fn open_startup(path: &Path, number: u32) -> Result<Binding> {
    let generation = epoch();
    let data = crate::history::startup();
    let (owner, info) = resolve(&data)?;
    if number != owner || generation == 0 {
        return Err("device_changed");
    }
    // Revalidate after the user's native authorization. No stale eligibility.
    let (name, volume, bytes, sector) = eligible_store(number, &info)?;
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
    let node = PathBuf::from("/dev").join(&name);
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn partition_requires_consistent_whole_disk_metadata() {
        let mut fields = json!({
            "DeviceIdentifier": "disk0s2", "ParentWholeDisk": "disk0",
            "Content": "Apple_APFS", "PartitionMapPartition": true,
            "WholeDisk": false, "TotalSize": 994662584320_u64, "DeviceBlockSize": 4096
        });
        let check =
            |m: &serde_json::Value| partition_geometry(&plist::to_value(m).unwrap(), 0, "disk0s2");
        assert_eq!(check(&fields), Ok((994662584320, 4096)));
        for (key, value) in [
            ("WholeDisk", json!(true)),
            ("Whole", json!(true)),
            ("WholeDisk", json!("false")),
            ("ParentWholeDisk", json!("disk1")),
            ("DeviceIdentifier", json!("disk0")),
            ("PartitionMapPartition", json!(false)),
            ("Content", json!("Apple_HFS")),
            ("DeviceBlockSize", json!(0)),
            ("TotalSize", json!(4097)),
        ] {
            let mut bad = fields.clone();
            bad[key] = value;
            assert_eq!(check(&bad), Err(UNKNOWN), "{key}");
        }
        fields.as_object_mut().unwrap().remove("WholeDisk");
        assert_eq!(check(&fields), Err(UNKNOWN));
        fields["Whole"] = json!(false);
        assert_eq!(check(&fields), Ok((994662584320, 4096)));
    }

    #[test]
    fn unlocked_encrypted_data_volume_has_no_raw_reader() {
        let mut info = json!({"DeviceIdentifier":"disk3s5","FileVault":true});
        let mut container = json!({"Volumes":[
            {"DeviceIdentifier":"disk3s1","Roles":["System"],"Encryption":true},
            {"DeviceIdentifier":"disk3s5","Roles":["Data"],"Locked":false,"Encryption":true,
             "APFSVolumeUUID":"11111111-1111-1111-1111-111111111111"}
        ]});
        let classify = |i: &serde_json::Value, c: &serde_json::Value| {
            data_volume(&plist::to_value(i).unwrap(), &plist::to_value(c).unwrap())
        };
        let data_volume = classify(&info, &container);
        assert_eq!(data_volume, DataVolume::Protected);
        let mounted = Info {
            device: "disk3s5".into(),
            mount: "/System/Volumes/Data".into(),
            stores: None,
            data_volume,
        };
        assert_eq!(eligible_store(0, &mounted), Err("startup_encrypted"));
        info["FileVault"] = json!(false);
        assert_eq!(classify(&info, &container), DataVolume::Protected);
        container["Volumes"][1]["Encryption"] = json!(false);
        assert!(matches!(classify(&info, &container), DataVolume::Ready(_)));
        container["Volumes"][1]
            .as_object_mut()
            .unwrap()
            .remove("Encryption");
        assert_eq!(classify(&info, &container), DataVolume::Unverified);
        info["FileVault"] = json!(true);
        assert_eq!(classify(&info, &container), DataVolume::Protected);
        info["DeviceIdentifier"] = json!("disk3s1");
        assert_eq!(classify(&info, &container), DataVolume::Unverified);
    }
}
