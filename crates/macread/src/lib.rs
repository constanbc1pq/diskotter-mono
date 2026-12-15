//! Typed boundary around Disk Arbitration, optional signed XPC and aligned reads.
//! The renderer never gets these handles or the underlying device identifiers.
#![cfg(target_os = "macos")]
use diskotter_source::{ReadError, Source, MAX_WINDOW};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{c_char, c_void, CString},
    sync::Mutex,
};
type Result<T> = std::result::Result<T, &'static str>;
extern "C" {
    fn otter_snapshot_mount(dir: *const c_char) -> i32;
    fn otter_prefers_chinese() -> i32;
    fn otter_arrivals() -> u64;
    fn otter_epoch() -> u64;
    fn otter_info(name: *const c_char, bytes: *mut u8, size: usize) -> i32;
    fn otter_registration(action: i32) -> i32;
    fn otter_open(name: *const c_char, id: u64, size: u64) -> *mut c_void;
    fn otter_read(handle: *mut c_void, offset: u64, len: u32, b: *mut u8) -> i32;
    fn otter_close(handle: *mut c_void);
}
/// Only a language flag crosses the native boundary. This does not start the disk observer.
pub fn prefers_chinese() -> bool {
    unsafe { otter_prefers_chinese() != 0 }
}
pub fn is_readonly_mount(dir: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(name) = CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: The terminating string lives through statfs.
    unsafe { otter_snapshot_mount(name.as_ptr()) != 0 }
}
pub fn arrivals() -> u64 {
    unsafe { otter_arrivals() }
}
pub fn epoch() -> u64 {
    unsafe { otter_epoch() }
}
pub fn registration(action: i32) -> i32 {
    if !(0..=2).contains(&action) {
        return -1;
    }
    unsafe { otter_registration(action) }
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Medium {
    pub name: String,
    pub whole: String,
    pub entry: u64,
    pub bytes: u64,
    pub sector: u64,
    pub base: u64,
    pub model: String,
    pub bus: String,
}
impl Medium {
    pub fn describe(bsd: &str) -> Result<Self> {
        let name = CString::new(bsd).map_err(|_| "device_changed")?;
        let mut buf = [0u8; 8192];
        // The native function copies at most the supplied buffer capacity.
        let n = unsafe { otter_info(name.as_ptr(), buf.as_mut_ptr(), buf.len()) };
        if n <= 0 {
            return Err("device_disabled");
        }
        serde_json::from_slice(&buf[..n as usize]).map_err(|_| "device_changed")
    }
    pub fn open(&self) -> Result<Reader> {
        let epoch = epoch();
        if epoch == 0 || &Self::describe(&self.name)? != self {
            return Err("device_changed");
        }
        let name = CString::new(self.name.as_str()).map_err(|_| "device_changed")?;
        let h = unsafe { otter_open(name.as_ptr(), self.entry, self.bytes) };
        if h.is_null() {
            return Err("mac_permission");
        }
        Ok(Reader {
            epoch,
            medium: self.clone(),
            handle: Mutex::new(Some(Handle(h))),
        })
    }
}
struct Handle(*mut c_void);
// The retained native object has a single owner. Reads and close are serialized.
unsafe impl Send for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { otter_close(self.0) }
    }
}
pub struct Reader {
    epoch: u64,
    medium: Medium,
    handle: Mutex<Option<Handle>>,
}
impl Reader {
    pub fn close(&self) {
        if let Ok(mut guard) = self.handle.lock() {
            guard.take();
        }
    }
}
impl Source for Reader {
    fn len(&self) -> u64 {
        self.medium.bytes
    }
    fn read(&self, off: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        if n > MAX_WINDOW || off > self.len() || n as u64 > self.len() - off {
            return Err(ReadError::Bounds);
        }
        if n == 0 {
            return Ok(vec![]);
        }
        let sector = self.medium.sector;
        let start = off / sector * sector;
        let size = ((off + n as u64).div_ceil(sector) * sector - start) as usize;
        let mut out = vec![0; size];
        let mut guard = self.handle.lock().map_err(|_| ReadError::InvalidSource)?;
        let h = guard.as_ref().ok_or(ReadError::InvalidSource)?;
        // On success the native reader initialized exactly size bytes before returning.
        if epoch() != self.epoch
            || unsafe { otter_read(h.0, start, size as u32, out.as_mut_ptr()) } != 1
            || epoch() != self.epoch
        {
            guard.take();
            return Err(ReadError::InvalidSource);
        }
        let delta = (off - start) as usize;
        Ok(out[delta..delta + n].to_vec())
    }
}

pub fn finish_image(part: &std::path::Path, done: &std::path::Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let path =
        |p: &std::path::Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| "invalid_folder");
    let from = path(part)?;
    let to = path(done)?;
    // Both paths are NUL-terminated and remain live. Never replace a destination.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err("cannot_create");
    }
    Ok(())
}
