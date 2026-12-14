//! Flat, no-clobber exports to a separately chosen local disk on Windows.
use crate::jobs::Job;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek, Write},
    path::Path,
};
type Result<T> = std::result::Result<T, &'static str>;

#[cfg(windows)]
pub(crate) fn disk(path: &Path) -> Result<u32> {
    diskotter_winread::disk_number(path).map_err(|_| "unknown_disk")
}
#[cfg(not(windows))]
pub(crate) fn disk(_: &Path) -> Result<u32> {
    Err("windows_only")
}

fn safe_leaf(index: usize, name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(86)
        .collect();
    format!("{:05}-{}", index + 1, clean.trim_end_matches([' ', '.']))
}
pub fn save(job: &Job, layout: usize, mut items: Vec<usize>, dir: &Path) -> Result<usize> {
    let layouts = job.results()?;
    let entries = &layouts.get(layout).ok_or("invalid_selection")?.candidates;
    job.confirm_source()?;
    let target = dir.canonicalize().map_err(|_| "invalid_folder")?;
    let destination = disk(dir)?;
    if !target.is_dir() || disk(&target)? != destination || destination == job.source_disk()? {
        return Err("same_disk");
    }
    items.sort_unstable();
    items.dedup();
    let mut required = 1u64 << 20;
    for &i in &items {
        let f = entries.get(i).ok_or("invalid_selection")?;
        required = required
            .checked_add(f.length.parse().map_err(|_| "invalid_size")?)
            .ok_or("invalid_size")?;
    }
    if fs2::available_space(&target).map_err(|_| "space_unknown")? < required {
        return Err("no_space");
    }
    job.check()?;
    let folder = target.join(format!("DiskOtter-{}", uuid::Uuid::new_v4()));
    job.confirm_source()?;
    if disk(&target)? != destination {
        return Err("unknown_disk");
    }
    std::fs::create_dir(&folder).map_err(|_| "cannot_create")?;
    for &i in &items {
        job.check()?;
        let entry = &entries[i];
        if disk(&folder)? != destination {
            return Err("unknown_disk");
        }
        let mut part = tempfile::NamedTempFile::new_in(&folder).map_err(|_| "cannot_create")?;
        entry
            .stream(job, |b| job.check().is_ok() && part.write_all(b).is_ok())
            .map_err(|_| "stream_failed")?;
        part.as_file_mut().sync_all().map_err(|_| "write_failed")?;
        part.rewind().map_err(|_| "verify_failed")?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            job.check()?;
            let n = part.read(&mut buf).map_err(|_| "verify_failed")?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        if format!("{:x}", hash.finalize()) != entry.sha256 {
            return Err("verify_failed");
        }
        job.check()?;
        if disk(&folder)? != destination {
            return Err("unknown_disk");
        }
        part.persist_noclobber(folder.join(safe_leaf(i, &entry.name)))
            .map_err(|_| "cannot_commit")?;
    }
    Ok(items.len())
}
#[test]
fn names_are_single_components() {
    for name in [
        "",
        "..",
        "../a.txt",
        "NUL",
        "test:stream",
        "trailing. ",
        r"C:\foo",
    ] {
        let leaf = safe_leaf(0, name);
        assert_eq!(Path::new(&leaf).components().count(), 1);
        assert!(!leaf.contains([':', '/', '\\']));
        assert_ne!(leaf, safe_leaf(1, name));
    }
}
