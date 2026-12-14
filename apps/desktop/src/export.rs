//! Isolated, no-clobber exports to a separately chosen local disk on Windows.
use crate::jobs::Job;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek, Write},
    path::Path,
};
type Result<T> = std::result::Result<T, &'static str>;

#[cfg(windows)]
pub(crate) fn disk(path: &Path) -> Result<u32> {
    // The test runner uses a virtual file-backed source and a separate
    // virtual system disk. The release build always rejects virtual media.
    #[cfg(test)]
    if std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
        && std::env::var_os("DISKOTTER_CI_SCRATCH").is_some()
    {
        return diskotter_winread::disk_number(path).map_err(|_| "unknown_disk");
    }
    diskotter_winread::check_destination(path).map_err(|_| "unknown_disk")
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
// Reconstruct the directory hierarchy only from sanitized, prefixed names.
// The short digest keeps distinct case variants and trimmed names apart.
fn tree_folder(root: &Path, path: Option<&str>, disk_id: u32) -> Result<std::path::PathBuf> {
    let mut out = root.to_owned();
    let Some((parents, _)) = path.and_then(|p| p.rsplit_once('/')) else {
        return Ok(out);
    };
    if parents.len() > 4096 {
        return Err("invalid_folder");
    }
    for (depth, name) in parents.split('/').enumerate() {
        if depth >= 128 || name.is_empty() || name == "." || name == ".." {
            return Err("invalid_folder");
        }
        let key = format!("{:x}", Sha256::digest(name.as_bytes()));
        let safe = safe_leaf(0, name);
        out.push(format!("d-{}-{}", &key[..10], &safe[6..]));
        match std::fs::create_dir(&out) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            _ => return Err("cannot_create"),
        }
        if disk(&out)? != disk_id || !out.is_dir() {
            return Err("unknown_disk");
        }
    }
    Ok(out)
}
fn verify_bytes(job: &Job, source: &mut impl Read, expected: &str) -> Result<()> {
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        job.check()?;
        let n = source.read(&mut buf).map_err(|_| "verify_failed")?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n])
    }
    if format!("{:x}", hash.finalize()) != expected {
        return Err("verify_failed");
    }
    Ok(())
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
    let key = job.batch_key(&layouts[layout], &items)?;
    let folder = target.join(format!("DiskOtter-{key}"));
    job.confirm_source()?;
    if disk(&target)? != destination {
        return Err("unknown_disk");
    }
    match std::fs::create_dir(&folder) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        _ => return Err("cannot_create"),
    }
    if !folder.is_dir() || disk(&folder)? != destination {
        return Err("unknown_disk");
    }
    let mut required = 1u64 << 20;
    let mut pending = vec![];
    for &i in &items {
        job.check()?;
        let f = entries.get(i).ok_or("invalid_selection")?;
        let size = f.length.parse::<u64>().map_err(|_| "invalid_size")?;
        let dir = tree_folder(&folder, f.path.as_deref(), destination)?;
        let file = dir.join(safe_leaf(i, &f.name));
        if file.try_exists().map_err(|_| "invalid_folder")? {
            if disk(&file)? != destination || !file.is_file() {
                return Err("unknown_disk");
            }
            let mut existing = std::fs::File::open(&file).map_err(|_| "already_exists")?;
            if existing.metadata().map_err(|_| "invalid_size")?.len() != size {
                return Err("already_exists");
            }
            verify_bytes(job, &mut existing, &f.sha256).map_err(|_| "already_exists")?;
            continue;
        }
        required = required.checked_add(size).ok_or("invalid_size")?;
        pending.push((i, dir));
    }
    if fs2::available_space(&target).map_err(|_| "space_unknown")? < required {
        return Err("no_space");
    }
    for (i, folder) in pending {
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
        verify_bytes(job, &mut part, &entry.sha256)?;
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

/// A .partial is the checkpoint. Never skip over an unknown sector or use
/// a length alone as proof that a pre-existing prefix belongs to the source.
#[cfg(windows)]
pub fn image(job: &Job, dir: &Path) -> Result<String> {
    use diskotter_source::{Source, MAX_WINDOW};
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    let stamp = job.imaging_id()?;
    let target = dir.canonicalize().map_err(|_| "invalid_folder")?;
    let dest = disk(dir)?;
    if dest == job.source_disk()? || disk(&target)? != dest {
        return Err("same_disk");
    }
    let name = format!("DiskOtter-{stamp}");
    let part = target.join(format!("{name}.partial"));
    let done = target.join(format!("{name}.img"));
    if done.try_exists().map_err(|_| "invalid_folder")? {
        return Err("already_exists");
    }
    job.confirm_source()?;
    let resume = part.try_exists().map_err(|_| "invalid_folder")?;
    if resume && disk(&part)? != dest {
        return Err("unknown_disk");
    }
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create_new(!resume)
        .custom_flags(0x00200000)
        .share_mode(0)
        .open(&part)
        .map_err(|_| "cannot_create")?;
    diskotter_winread::regular_unique(&file)?;
    let prior = file.metadata().map_err(|_| "invalid_folder")?.len();
    let len = job.len();
    if prior > len {
        return Err("checkpoint_mismatch");
    }
    if fs2::available_space(&target).map_err(|_| "space_unknown")?
        < (len - prior).saturating_add(1 << 20)
    {
        return Err("no_space");
    }
    let mut offset = 0;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; MAX_WINDOW];
    let mut last = std::time::Instant::now();
    let mut written = 0;
    while offset < len {
        job.check()?;
        let left = if offset < prior {
            prior - offset
        } else {
            len - offset
        };
        let n = left.min(MAX_WINDOW as u64) as usize;
        let data = job.read(offset, n).map_err(|_| "image_interrupted")?;
        if offset < prior {
            file.read_exact(&mut buf[..n])
                .map_err(|_| "checkpoint_mismatch")?;
            if data != buf[..n] {
                return Err("checkpoint_mismatch");
            }
        } else {
            file.write_all(&data).map_err(|_| "write_failed")?;
            written += n;
            if written >= 64 << 20 || last.elapsed().as_secs() >= 5 {
                file.sync_data().map_err(|_| "write_failed")?;
                written = 0;
                last = std::time::Instant::now();
            }
        }
        hash.update(&data);
        offset += n as u64;
    }
    file.sync_all().map_err(|_| "write_failed")?;
    file.rewind().map_err(|_| "verify_failed")?;
    let mut readback = Sha256::new();
    loop {
        job.check()?;
        let n = file.read(&mut buf).map_err(|_| "verify_failed")?;
        if n == 0 {
            break;
        }
        readback.update(&buf[..n])
    }
    let digest = hash.finalize();
    if digest != readback.finalize() {
        return Err("verify_failed");
    }
    job.confirm_source()?;
    if disk(&target)? != dest {
        return Err("unknown_disk");
    }
    drop(file);
    diskotter_winread::finish_image(&part, &done)?;
    Ok(format!("{name}.img · SHA-256 {digest:x}"))
}
