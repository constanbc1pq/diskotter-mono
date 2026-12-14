//! Checked positional I/O for regular files. No device or output handle is exposed.
#![forbid(unsafe_code)]
use std::{
    fs::{self, File},
    io,
    ops::Range,
    path::Path,
};
pub const MAX_WINDOW: usize = 1024 * 1024;

#[derive(Debug)]
pub enum ReadError {
    Bounds,
    Budget,
    InvalidSource,
    Short { expected: usize, actual: usize },
    Gap { offset: u64, len: u64 },
    Io(io::ErrorKind),
}
impl From<io::Error> for ReadError {
    fn from(e: io::Error) -> Self {
        Self::Io(e.kind())
    }
}
pub type Result<T> = std::result::Result<T, ReadError>;

pub trait Source: Send + Sync {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Return a complete bounded window, never fabricated bytes or a partial buffer.
    fn read(&self, offset: u64, size: usize) -> Result<Vec<u8>>;
}
fn bounds(len: u64, off: u64, n: usize) -> Result<u64> {
    let end = off
        .checked_add(n as u64)
        .filter(|end| *end <= len)
        .ok_or(ReadError::Bounds)?;
    if n > MAX_WINDOW {
        return Err(ReadError::Budget);
    }
    Ok(end)
}
pub struct Memory(Vec<u8>);
impl Memory {
    pub fn new(data: Vec<u8>) -> Self {
        Self(data)
    }
}
impl Source for Memory {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn read(&self, o: u64, n: usize) -> Result<Vec<u8>> {
        let end = bounds(self.len(), o, n)?;
        Ok(self.0[o as usize..end as usize].to_vec())
    }
}

pub struct Image {
    file: File,
    len: u64,
}
impl Image {
    /// Inherit the same read-only regular file in a separate decoder process.
    pub fn decoder_input(&self) -> Result<File> {
        Ok(self.file.try_clone()?)
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        #[cfg(windows)]
        {
            use std::path::{Component, Prefix};
            for part in path.components() {
                if let Component::Prefix(p) = part {
                    if !matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
                        return Err(ReadError::InvalidSource);
                    }
                }
            }
        }
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(ReadError::InvalidSource);
        }
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(ReadError::InvalidSource);
        }
        Ok(Self {
            file,
            len: meta.len(),
        })
    }
}
impl Source for Image {
    fn len(&self) -> u64 {
        self.len
    }
    fn read(&self, o: u64, n: usize) -> Result<Vec<u8>> {
        bounds(self.len, o, n)?;
        let mut data = vec![0; n];
        let mut count = 0;
        while count < n {
            let pos = o + count as u64;
            #[cfg(unix)]
            let result = std::os::unix::fs::FileExt::read_at(&self.file, &mut data[count..], pos);
            #[cfg(windows)]
            let result =
                std::os::windows::fs::FileExt::seek_read(&self.file, &mut data[count..], pos);
            match result {
                Ok(0) => {
                    return Err(ReadError::Short {
                        expected: n,
                        actual: count,
                    })
                }
                Ok(k) => count += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(data)
    }
}

/// A sparse image's unread regions are distinct from valid zero bytes.
pub struct WithGaps<S> {
    source: S,
    gaps: Vec<Range<u64>>,
}
impl<S: Source> WithGaps<S> {
    pub fn new(source: S, mut input: Vec<Range<u64>>) -> Result<Self> {
        input.sort_unstable_by_key(|r| r.start);
        let mut gaps: Vec<Range<u64>> = vec![];
        for r in input {
            if r.start >= r.end || r.end > source.len() {
                return Err(ReadError::Bounds);
            }
            if let Some(last) = gaps.last_mut() {
                if last.end >= r.start {
                    last.end = last.end.max(r.end);
                    continue;
                }
            }
            gaps.push(r);
        }
        Ok(Self { source, gaps })
    }
}
impl<S: Source> Source for WithGaps<S> {
    fn len(&self) -> u64 {
        self.source.len()
    }
    fn read(&self, o: u64, n: usize) -> Result<Vec<u8>> {
        let end = bounds(self.len(), o, n)?;
        let i = self.gaps.partition_point(|r| r.end <= o);
        if let Some(gap) = self.gaps.get(i) {
            let offset = o.max(gap.start);
            if offset < end {
                return Err(ReadError::Gap {
                    offset,
                    len: gap.end.min(end) - offset,
                });
            }
        }
        self.source.read(o, n)
    }
}

pub mod scan;
