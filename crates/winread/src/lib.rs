//! Read-only Windows transport. Disk numbers and offsets always come from a host
//! inventory, never a renderer path. This crate is also checked on non-Windows.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub type Result<T> = std::result::Result<T, &'static str>;
pub const DENIED: &str = "volume_unavailable";
pub const CHANGED: &str = "device_changed";
pub const FLAG: &str = "--diskotter-read-only";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partition {
    pub number: u32,
    pub letter: String,
    pub guid: String,
    pub start: u64,
    pub bytes: u64,
    pub fs: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    pub number: u32,
    pub bytes: u64,
    pub sector: u32,
    pub model: String,
    pub bus: String,
    // Never include these values in renderer replies, command lines or logs.
    identity: String,
    pub startup: bool,
    #[serde(default)]
    whole: bool,
    pub partitions: Vec<Partition>,
}
impl Disk {
    pub fn validate(&self) -> Result<()> {
        if self.identity.trim().is_empty()
            || self.bytes == 0
            || self.partitions.is_empty()
            || self.partitions.len() > 128
            || ![512, 4096].contains(&self.sector)
            || self.bytes % self.sector as u64 != 0
        {
            return Err(DENIED);
        }
        let mut end = 0;
        for p in &self.partitions {
            if p.number == 0
                || p.start < end
                || p.start == 0
                || p.bytes == 0
                || p.guid.len() != 49
                || !p.guid.starts_with(r"\\?\Volume{")
                || !p.guid.ends_with("}\\")
                || p.letter.len() > 1
                || !p.letter.bytes().all(|x| x.is_ascii_uppercase())
                || p.start % self.sector as u64 != 0
                || p.bytes % self.sector as u64 != 0
            {
                return Err(DENIED);
            }
            let id = p
                .guid
                .get(11..47)
                .and_then(|v| uuid::Uuid::parse_str(v).ok())
                .ok_or(DENIED)?;
            if id.is_nil() {
                return Err(DENIED);
            }
            end = p
                .start
                .checked_add(p.bytes)
                .filter(|n| *n <= self.bytes)
                .ok_or(DENIED)?;
        }
        Ok(())
    }
    pub fn select(&self, number: Option<u32>) -> Result<Self> {
        let mut copy = self.clone();
        if let Some(n) = number {
            copy.partitions.retain(|p| p.number == n);
        }
        copy.validate()?;
        Ok(copy)
    }
    pub fn imaging(&self) -> Result<Self> {
        if self.startup
            || !matches!(self.bus.as_str(), "USB" | "SD" | "MMC")
            || std::env::var_os("DISKOTTER_TEST_VOLUME_ID").is_some()
        {
            return Err(DENIED);
        }
        self.validate()?;
        let mut full = self.clone();
        full.whole = true;
        Ok(full)
    }
    pub fn whole(&self) -> bool {
        self.whole
    }
    pub fn ntfs(&self) -> Result<Self> {
        let mut d = self.clone();
        d.partitions.retain(|p| p.fs.eq_ignore_ascii_case("NTFS"));
        d.validate()?;
        Ok(d)
    }
    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(serde_json::to_vec(self).expect("inventory is serializable")).into()
    }
    // Enforce bounds *after* expanding to logical sectors. The helper cannot
    // serve an unselected partition even when a read straddles a boundary.
    pub fn aligned(&self, pos: u64, n: usize) -> Result<(u64, usize, usize)> {
        if n == 0 || n > diskotter_source::MAX_WINDOW {
            return Err(DENIED);
        }
        let sector = self.sector as u64;
        let base = pos / sector * sector;
        let end = pos
            .checked_add(n as u64)
            .and_then(|x| x.checked_add(sector - 1))
            .ok_or(DENIED)?
            / sector
            * sector;
        if end > self.bytes
            || (!self.whole
                && !self.partitions.iter().any(|p| {
                    p.start <= base && p.start.checked_add(p.bytes).is_some_and(|last| last >= end)
                }))
        {
            return Err(DENIED);
        }
        Ok((base, (end - base) as usize, (pos - base) as usize))
    }
}
#[cfg(windows)]
mod platform;
#[cfg(windows)]
mod transport;
#[cfg(windows)]
pub use platform::{
    check_destination, disk_number, file_identity, finish_image, folder, inventory,
    previous_versions, regular_unique, user_sid,
};
#[cfg(windows)]
pub use transport::{serve, Reader};
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_physical_ranges() {
        let mut d = Disk {
            number: 3,
            identity: "fixture".into(),
            whole: false,
            startup: false,
            bytes: 1 << 20,
            sector: 512,
            model: "demo".into(),
            bus: "USB".into(),
            partitions: vec![Partition {
                number: 1,
                start: 4096,
                bytes: 4096,
                guid: format!("\\\\?\\Volume{{{}}}\\", uuid::Uuid::new_v4()),
                letter: "E".into(),
                fs: "NTFS".into(),
            }],
        };
        d.validate().unwrap();
        assert_eq!(d.aligned(4097, 1).unwrap(), (4096, 512, 1));
        assert!(d.aligned(8191, 2).is_err());
        assert!(d.aligned(4095, 1).is_err());
        assert!(d.aligned(u64::MAX, 1).is_err());
        assert!(d.select(Some(3)).is_err());
        d.startup = true;
        assert!(d.imaging().is_err());
        assert_eq!(
            d.select(Some(1)).unwrap().aligned(4096, 512).unwrap().0,
            4096
        );
        d.partitions[0].bytes = u64::MAX;
        assert!(d.validate().is_err());
    }
}

#[cfg(all(windows, test))]
mod vhd;
