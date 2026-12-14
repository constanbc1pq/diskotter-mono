//! Incremental, restartable survey of a single immutable image. No data is written here.
use crate::{ReadError, Result, Source, MAX_WINDOW};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_MARKS: u64 = 1 << 20;
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    Verified([u8; 32]),
    Unknown,
}
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scan {
    version: u8,
    bytes: u64,
    window: u32,
    blocks: Vec<Mark>,
}
impl Scan {
    pub fn new(source: &dyn Source, window: u32) -> Result<Self> {
        if !(4096..=MAX_WINDOW as u32).contains(&window)
            || source.len().div_ceil(window as u64) > MAX_MARKS
        {
            return Err(ReadError::Budget);
        }
        Ok(Self {
            version: 1,
            bytes: source.len(),
            window,
            blocks: Vec::new(),
        })
    }
    pub fn blocks(&self) -> &[Mark] {
        &self.blocks
    }
    pub fn covered(&self) -> u64 {
        (self.blocks.len() as u64 * self.window as u64).min(self.bytes)
    }
    pub fn advance(&mut self, source: &dyn Source) -> Result<bool> {
        if self.bytes != source.len() {
            return Err(ReadError::InvalidSource);
        }
        let off = self.covered();
        if off == self.bytes {
            return Ok(false);
        }
        let len = (self.bytes - off).min(self.window as u64) as usize;
        let mark = match source.read(off, len) {
            Ok(b) if b.len() == len => Mark::Verified(Sha256::digest(&b).into()),
            Ok(_) | Err(ReadError::Gap { .. } | ReadError::Short { .. }) => Mark::Unknown,
            Err(e) => return Err(e),
        };
        self.blocks.push(mark);
        Ok(true)
    }
    /// Checkpoint data is local only. Re-read every prior window; never trust serialized hashes.
    pub fn resume(source: &dyn Source, snapshot: &[u8]) -> Result<Self> {
        if snapshot.len() > 160 * 1024 * 1024 {
            return Err(ReadError::Budget);
        }
        let s: Self = serde_json::from_slice(snapshot).map_err(|_| ReadError::InvalidSource)?;
        let mut checked = Self::new(source, s.window)?;
        if s.version != 1 || s.bytes != source.len() || s.blocks.len() as u64 > MAX_MARKS {
            return Err(ReadError::InvalidSource);
        }
        for expected in s.blocks {
            if !checked.advance(source)? || checked.blocks.last() != Some(&expected) {
                return Err(ReadError::InvalidSource);
            }
        }
        Ok(checked)
    }
}
