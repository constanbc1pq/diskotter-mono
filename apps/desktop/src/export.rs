//! Isolated, no-clobber exports to a separately chosen local disk on Windows or macOS.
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
#[cfg(target_os = "macos")]
pub(crate) fn disk(path: &Path) -> Result<u32> {
    #[cfg(test)]
    if let Some((a, b)) = lab::TARGETS.with(|v| v.borrow().clone()) {
        if path.starts_with(&a) {
            return Ok(10001);
        }
        if path.starts_with(b) {
            return Ok(10002);
        }
        if a.parent().is_some_and(|p| path.starts_with(p)) {
            return Ok(10000);
        }
    }
    crate::mac::disk(path).map_err(|_| "unknown_disk")
}
#[cfg(not(any(windows, target_os = "macos")))]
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
        let package = cfg!(target_os = "macos")
            && name.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "app"
                        | "bundle"
                        | "framework"
                        | "photoslibrary"
                        | "photolibrary"
                        | "pages"
                        | "numbers"
                        | "key"
                        | "rtfd"
                        | "pkg"
                        | "xcodeproj"
                        | "band"
                        | "logicx"
                        | "imovielibrary"
                )
            });
        out.push(format!(
            "d-{}-{}{}",
            &key[..10],
            &safe[6..],
            if package { ".files" } else { "" }
        ));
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
/// A saved selection cannot supply source or destination paths, extents or
/// permissions. Always match it against a newly checked host-side result.
#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Batch {
    version: u8,
    selection: Vec<usize>,
    key: String,
}
const BATCH: &str = "DiskOtter-selection.json";
fn read_batch(file: &Path) -> Result<Batch> {
    let handle = std::fs::File::open(file).map_err(|_| "invalid_batch")?;
    let meta = handle.metadata().map_err(|_| "invalid_batch")?;
    if !meta.is_file() || meta.len() > 32768 {
        return Err("invalid_batch");
    }
    let value: Batch = serde_json::from_reader(handle.take(32769)).map_err(|_| "invalid_batch")?;
    if value.version != 1
        || value.selection.is_empty()
        || value.selection.len() > 1000
        || value.selection.windows(2).any(|w| w[0] >= w[1])
    {
        return Err("invalid_batch");
    }
    Ok(value)
}
#[cfg(any(windows, target_os = "macos"))]
pub fn reopen(job: &Job, layout: usize, folder: &Path) -> Result<Vec<usize>> {
    let path = folder.join(BATCH);
    let dest = disk(folder)?;
    if job.conflicts_with(dest)? || disk(&path)? != dest {
        return Err("same_disk");
    }
    let batch = read_batch(&path)?;
    let results = job.results()?;
    let group = results.get(layout).ok_or("invalid_selection")?;
    if batch.selection.iter().any(|&i| i >= group.candidates.len()) {
        return Err("invalid_batch");
    }
    job.confirm_source()?;
    let expected = job.batch_key(group, &batch.selection)?;
    if expected != batch.key {
        return Err("invalid_batch");
    }
    job.check()?;
    Ok(batch.selection)
}
fn save_batch(dir: &Path, dest: u32, batch: &Batch) -> Result<()> {
    let path = dir.join(BATCH);
    if path.try_exists().map_err(|_| "invalid_batch")? {
        if disk(&path)? != dest || read_batch(&path)? != *batch {
            return Err("invalid_batch");
        }
        return Ok(());
    }
    let mut out = tempfile::NamedTempFile::new_in(dir).map_err(|_| "cannot_create")?;
    serde_json::to_writer(&mut out, batch).map_err(|_| "write_failed")?;
    out.as_file_mut().sync_all().map_err(|_| "write_failed")?;
    if disk(dir)? != dest {
        return Err("unknown_disk");
    }
    out.persist_noclobber(path).map_err(|_| "cannot_commit")?;
    Ok(())
}
pub struct Workspace {
    pub folder: std::path::PathBuf,
    pub destination: u32,
    pub hash: String,
}
pub fn prepare(
    job: &Job,
    layout: usize,
    items: &[usize],
    dir: &Path,
    create: bool,
) -> Result<Workspace> {
    let layouts = job.results()?;
    let entries = &layouts.get(layout).ok_or("invalid_selection")?.candidates;
    job.confirm_source()?;
    let target = dir.canonicalize().map_err(|_| "invalid_folder")?;
    let destination = disk(dir)?;
    if !target.is_dir() || disk(&target)? != destination || job.conflicts_with(destination)? {
        return Err("same_disk");
    }
    if items.is_empty()
        || items.len() > 1000
        || items.windows(2).any(|w| w[0] >= w[1])
        || items.iter().any(|&i| i >= entries.len())
    {
        return Err("invalid_selection");
    }
    let hash = job.batch_hash(&layouts[layout], items)?;
    let key = hash[..24].to_string();
    let name = format!("DiskOtter-{key}");
    let folder = if target.file_name().is_some_and(|n| n == name.as_str()) {
        target.clone()
    } else {
        target.join(name)
    };
    if !create && !folder.join(BATCH).is_file() {
        return Err("invalid_batch");
    }

    job.confirm_source()?;
    if disk(&target)? != destination {
        return Err("unknown_disk");
    }
    match std::fs::create_dir(&folder) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        _ => return Err("cannot_create"),
    }
    if folder.is_symlink() || !folder.is_dir() || disk(&folder)? != destination {
        return Err("unknown_disk");
    }
    save_batch(
        &folder,
        destination,
        &Batch {
            version: 1,
            selection: items.to_vec(),
            key,
        },
    )?;

    let workspace = Workspace {
        folder,
        destination,
        hash,
    };
    if create {
        crate::session::save_hint(job, layout, items, &workspace)?;
    }
    Ok(workspace)
}
pub fn save(job: &Job, layout: usize, mut items: Vec<usize>, dir: &Path) -> Result<usize> {
    items.sort_unstable();
    items.dedup();
    let Workspace {
        folder,
        destination,
        ..
    } = prepare(job, layout, &items, dir, true)?;
    let target = folder.clone();
    let layouts = job.results()?;
    let entries = &layouts[layout].candidates;
    let mut required = 1u64 << 20;
    let mut pending = vec![];
    let mut verified = vec![];
    for &i in &items {
        job.check()?;
        let f = entries.get(i).ok_or("invalid_selection")?;
        let size = f.length.parse::<u64>().map_err(|_| "invalid_size")?;
        let dir = tree_folder(&folder, f.path.as_deref(), destination)?;
        let file = dir.join(safe_leaf(i, &f.name));
        let relative = file.strip_prefix(&folder).map_err(|_| "invalid_folder")?;
        let mut item_report = serde_json::json!({
            "item": i, "relative_output": relative, "bytes": f.length, "sha256": f.sha256,
            "method": f.origin, "path_known": f.path.is_some(),
            "verification": "copy_matches_selected_bytes"
        });
        if matches!(
            job.mode,
            crate::jobs::Mode::Apple
                | crate::jobs::Mode::Logical
                | crate::jobs::Mode::Research
                | crate::jobs::Mode::Anonymous
        ) {
            item_report["source_path_sha256"] = serde_json::json!(f
                .path
                .as_ref()
                .map(|path| format!("{:x}", Sha256::digest(path.as_bytes()))));
        }
        #[cfg(target_os = "macos")]
        if let Some(metadata) = job.mac_record(f.record_id) {
            item_report["source_metadata"] = metadata;
        }
        verified.push(item_report);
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
    let report = serde_json::to_vec_pretty(&serde_json::json!({
        "version":1, "original_content_verified":false, "files":verified
    }))
    .map_err(|_| "report_failed")?;
    let receipt = folder.join("DiskOtter-verified.json");
    let exists = receipt.try_exists().map_err(|_| "report_failed")?;
    if exists {
        if disk(&receipt)? != destination || !receipt.is_file() {
            return Err("unknown_disk");
        }
        let mut old = Vec::new();
        std::fs::File::open(&receipt)
            .map_err(|_| "report_failed")?
            .take(report.len() as u64 + 1)
            .read_to_end(&mut old)
            .map_err(|_| "report_failed")?;
        if old != report {
            return Err("already_exists");
        }
    } else {
        required = required
            .checked_add(report.len() as u64)
            .ok_or("invalid_size")?;
    }
    if fs2::available_space(&target).map_err(|_| "space_unknown")? < required {
        return Err("no_space");
    }
    for (i, folder) in pending {
        job.confirm_source()?;
        job.check()?;
        let entry = &entries[i];
        if disk(&folder)? != destination {
            return Err("unknown_disk");
        }
        let mut part = tempfile::NamedTempFile::new_in(&folder).map_err(|_| "cannot_create")?;
        entry
            .stream(job, |b| job.check().is_ok() && part.write_all(b).is_ok())
            .map_err(|_| "stream_failed")?;
        #[cfg(target_os = "macos")]
        if let Some(modified) = job.mac_modified(entry.record_id) {
            // Some destinations cannot represent the original date. The
            // sidecar retains the exact value regardless of filesystem precision.
            let _ = part.as_file().set_modified(modified);
        }
        part.as_file_mut().sync_all().map_err(|_| "write_failed")?;
        part.rewind().map_err(|_| "verify_failed")?;
        verify_bytes(job, &mut part, &entry.sha256)?;
        job.confirm_source()?;
        if disk(&folder)? != destination {
            return Err("unknown_disk");
        }
        #[cfg(all(test, target_os = "macos"))]
        lab::interrupt()?;
        part.persist_noclobber(folder.join(safe_leaf(i, &entry.name)))
            .map_err(|_| "cannot_commit")?;
    }
    job.confirm_source()?;
    if !exists {
        if disk(&folder)? != destination || job.conflicts_with(destination)? {
            return Err("unknown_disk");
        }
        let mut file = tempfile::NamedTempFile::new_in(&folder).map_err(|_| "report_failed")?;
        file.write_all(&report)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| "report_failed")?;
        job.confirm_source()?;
        if disk(&folder)? != destination {
            return Err("unknown_disk");
        }
        file.persist_noclobber(receipt)
            .map_err(|_| "report_failed")?;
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
        r"\\server\share\secret",
        r"\\?\GLOBALROOT\Device",
        "AUX.txt",
        "com1",
        "same/leaf",
        r"same\leaf",
        "\u{0}bad",
    ] {
        let leaf = safe_leaf(0, name);
        assert_eq!(Path::new(&leaf).components().count(), 1);
        assert!(!leaf.contains([':', '/', '\\']));
        assert_ne!(leaf, safe_leaf(1, name));
    }
}

/// A .partial is the checkpoint. Never skip over an unknown sector or use
/// a length alone as proof that a pre-existing prefix belongs to the source.
#[cfg(any(windows, target_os = "macos"))]
pub fn image(job: &Job, dir: &Path) -> Result<String> {
    use diskotter_source::{Source, MAX_WINDOW};
    use std::fs::OpenOptions;
    #[cfg(target_os = "macos")]
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    let stamp = job.imaging_id()?;
    let target = dir.canonicalize().map_err(|_| "invalid_folder")?;
    let dest = disk(dir)?;
    if job.conflicts_with(dest)? || disk(&target)? != dest {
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
    let mut opts = OpenOptions::new();
    opts.read(true).append(true).create_new(!resume);
    #[cfg(windows)]
    opts.custom_flags(0x00200000).share_mode(0);
    #[cfg(target_os = "macos")]
    opts.mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let mut file = opts.open(&part).map_err(|_| "cannot_create")?;
    #[cfg(windows)]
    diskotter_winread::regular_unique(&file)?;
    #[cfg(target_os = "macos")]
    let verify_output = |file: &std::fs::File| -> Result<()> {
        let meta = file.metadata().map_err(|_| "invalid_folder")?;
        let node = std::fs::symlink_metadata(&part).map_err(|_| "invalid_folder")?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.ino() != node.ino()
            || meta.dev() != node.dev()
            || disk(&part)? != dest
        {
            return Err("invalid_folder");
        }
        Ok(())
    };
    #[cfg(target_os = "macos")]
    {
        fs2::FileExt::try_lock_exclusive(&file).map_err(|_| "busy")?;
        verify_output(&file)?;
    }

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
    // Keep one append-only map per attempt on the destination. Previous
    // logs never instruct the resumable reader to skip a range.
    if disk(&target)? != dest {
        return Err("unknown_disk");
    }
    let mut log = std::fs::File::create_new(
        target.join(format!("{name}-{}.map.jsonl", uuid::Uuid::new_v4())),
    )
    .map_err(|_| "cannot_create")?;
    let mut record = |state: &str,
                      covered: u64,
                      failed: usize,
                      digest: Option<String>|
     -> Result<()> {
        let entry = serde_json::json!({"schema":1,"state":state,"total":len.to_string(),
            "checked_prefix":[0,covered.to_string()],"unconfirmed":[covered.to_string(),len.to_string()],
            "failed_window":if failed==0{None}else{Some((covered.to_string(),failed))},"sha256":digest});
        writeln!(log, "{entry}")
            .and_then(|_| log.sync_data())
            .map_err(|_| "write_failed")
    };
    record(if resume { "resuming" } else { "started" }, 0, 0, None)?;
    let mut offset = 0;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; MAX_WINDOW];
    let mut last = std::time::Instant::now();
    let mut written = 0;
    while offset < len {
        if job.check().is_err() {
            file.sync_data().map_err(|_| "write_failed")?;
            record("paused", offset, 0, None)?;
            return Err("cancelled");
        }
        if offset % (256 << 20) == 0 && (job.confirm_source().is_err() || disk(&target) != Ok(dest))
        {
            let _ = record("device_changed", offset, 0, None);
            return Err("device_changed");
        }
        let left = if offset < prior {
            prior - offset
        } else {
            len - offset
        };
        let n = left.min(MAX_WINDOW as u64) as usize;
        let data = match job.read(offset, n) {
            Ok(bytes) => bytes,
            Err(_) => {
                file.sync_data().map_err(|_| "write_failed")?;
                if job.check().is_err() {
                    record("paused", offset, 0, None)?;
                    return Err("cancelled");
                }
                record("read_error", offset, n, None)?;
                return Err("image_interrupted");
            }
        };
        if offset < prior {
            file.read_exact(&mut buf[..n])
                .map_err(|_| "checkpoint_mismatch")?;
            if data != buf[..n] {
                record("input_changed", offset, 0, None)?;
                return Err("checkpoint_mismatch");
            }
        } else {
            if file.write_all(&data).is_err() {
                let _ = record("write_error", offset, 0, None);
                return Err("write_failed");
            }
            written += n;
            if written >= 64 << 20 || last.elapsed().as_secs() >= 5 {
                file.sync_data().map_err(|_| "write_failed")?;
                record("checkpoint", offset + n as u64, 0, None)?;
                written = 0;
                last = std::time::Instant::now();
            }
        }
        hash.update(&data);
        offset += n as u64;
    }
    file.sync_all().map_err(|_| "write_failed")?;
    record("verifying", offset, 0, None)?;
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
        record("readback_mismatch", 0, 0, None)?;
        return Err("verify_failed");
    }
    job.confirm_source()?;
    if disk(&target)? != dest {
        return Err("unknown_disk");
    }
    #[cfg(windows)]
    {
        drop(file);
        diskotter_winread::finish_image(&part, &done)?;
    }
    #[cfg(target_os = "macos")]
    {
        verify_output(&file)?;
        diskotter_macread::finish_image(&part, &done)?;
    }
    if record("complete", len, 0, Some(format!("{digest:x}"))).is_err() {
        return Ok(format!(
            "{name}.img · SHA-256 {digest:x} · Final map update unavailable"
        ));
    }
    Ok(format!("{name}.img · SHA-256 {digest:x}"))
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) mod lab {
    use super::*;
    use crate::jobs::{Jobs, Mode};
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    thread_local! {
        pub static TARGETS: RefCell<Option<(PathBuf,PathBuf)>>=const{RefCell::new(None)};
        pub static BEFORE_COMMIT: Cell<Option<&'static str>>=const{Cell::new(None)};
    }
    pub fn interrupt() -> Result<()> {
        match BEFORE_COMMIT.take() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    #[test]
    #[ignore = "requires the generated demo image, maps only two scratch directories"]
    fn retry_matrix() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let one = root.join("a");
        let two = root.join("b");
        for t in [&one, &two] {
            std::fs::create_dir(t).unwrap()
        }
        let src = root.join("lab.img");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../qa/generated/PRIVATE_MARKER_NTFS.img");
        std::fs::copy(fixture, &src).unwrap();
        let jobs = Jobs::default();
        let scan = |mode| {
            let token = jobs.open(mode, &src).unwrap();
            let job = jobs.find(&token.id).unwrap();
            job.run(None).unwrap();
            job
        };
        let job = scan(Mode::Deleted);
        TARGETS.set(Some((one.clone(), two.clone())));
        assert_eq!(save(&job, 0, vec![0], &root), Err("same_disk"));
        let errors = [
            "cancelled",
            "no_space",
            "write_failed",
            "source_changed",
            "unknown_disk",
        ];
        for i in 0..20 {
            let mode = if i % 2 == 0 {
                Mode::Deleted
            } else {
                Mode::Formatted
            };
            let start = scan(mode);
            let dst = one.join(i.to_string());
            std::fs::create_dir(&dst).unwrap();
            let err = errors[i % 5];
            BEFORE_COMMIT.set(Some(err));
            assert_eq!(save(&start, 0, vec![0], &dst), Err(err));
            let batch = dst.read_dir().unwrap().next().unwrap().unwrap().path();
            assert!(!batch.join("DiskOtter-verified.json").exists());
            assert_eq!(batch.read_dir().unwrap().count(), 2);
            let next = scan(mode);
            assert_eq!(reopen(&next, 0, &batch), Ok(vec![0]));
            assert_eq!(save(&next, 0, vec![0], &dst), Ok(1));
            assert!(batch.join("DiskOtter-verified.json").is_file());
            assert_eq!(save(&next, 0, vec![0], &two), Ok(1));
            if i % 4 == 0 {
                let mut writer = std::fs::OpenOptions::new().append(true).open(&src).unwrap();
                writer.write_all(&[0; 512]).unwrap();
                writer.sync_all().unwrap();
                drop(writer);
                let changed = scan(mode);
                assert_eq!(reopen(&changed, 0, &batch), Err("invalid_batch"));
            }
        }
        TARGETS.set(None);
    }
}
