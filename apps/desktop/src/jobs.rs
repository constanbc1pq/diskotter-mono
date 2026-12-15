use diskotter_ntfs::recovery::{self, Layout};
use diskotter_source::{
    scan::{Mark, Scan},
    Image, Source, MAX_WINDOW,
};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
};
type Result<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Apple,
    Research,
    Anonymous,
    Logical,
    Video,
    Imaging,
    Fragments,
    Card,
    Deleted,
    Folder,
    Formatted,
}

#[derive(Serialize)]
pub struct Ticket {
    pub id: String,
    pub length: String,
    pub source_label: String,
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Search {
        layouts: serde_json::Value,
        skipped_partitions: usize,
        export_enabled: bool,
    },
    Video {
        report: Box<diskotter_inspect::Report>,
        decode: Option<diskotter_inspect::decode::Decode>,
    },
    Survey {
        covered: String,
        unknown_blocks: usize,
        signature: &'static str,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    index: usize,
    recursive: bool,
}
#[cfg(windows)]
use crate::live::Binding;
#[cfg(target_os = "macos")]
mod apple;
pub struct Job {
    history: Option<Arc<crate::history::History>>,
    #[cfg(target_os = "macos")]
    mac: apple::State,
    #[cfg(windows)]
    binding: Option<Binding>,
    id: String,
    pub(crate) mode: Mode,
    image: Arc<dyn Source>,
    decoder: Option<std::fs::File>,
    image_stamp: Option<std::time::SystemTime>,
    choices: OnceLock<Arc<Vec<recovery::Folder>>>,
    pub(crate) scope: OnceLock<(u64, String, bool)>,
    pub(crate) path: std::path::PathBuf,
    results: Mutex<Option<Arc<Vec<Layout>>>>,
    stopped: AtomicBool,
    started: AtomicBool,
    progress: AtomicU64,
}
#[derive(Default, Clone)]
pub struct Jobs(Arc<Mutex<Option<Arc<Job>>>>);
impl Jobs {
    pub fn open_history(&self, h: crate::history::History) -> Result<Ticket> {
        let id = uuid::Uuid::new_v4().to_string();
        let h = Arc::new(h);
        let job = Job {
            history: Some(h.clone()),
            image: h,
            mode: Mode::Logical,
            id: id.clone(),
            #[cfg(windows)]
            binding: None,
            #[cfg(target_os = "macos")]
            mac: Default::default(),
            image_stamp: None,
            path: Default::default(),
            decoder: None,
            scope: OnceLock::new(),
            choices: OnceLock::new(),
            results: Mutex::new(None),
            stopped: false.into(),
            started: false.into(),
            progress: 0.into(),
        };
        if let Some(old) = self.0.lock().map_err(|_| "busy")?.replace(Arc::new(job)) {
            old.stopped.store(true, Ordering::Release);
        }
        Ok(Ticket {
            id,
            length: "0".into(),
            source_label: String::new(),
        })
    }
    pub fn open(&self, mode: Mode, path: &Path) -> Result<Ticket> {
        if matches!(mode, Mode::Imaging | Mode::Logical)
            || (!cfg!(target_os = "macos")
                && matches!(mode, Mode::Apple | Mode::Research | Mode::Anonymous))
        {
            return Err("invalid_mode");
        }
        let image = Image::open(path).map_err(|_| "regular_file_required")?;
        let len = image.len();
        if mode != Mode::Video {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "raw" | "img" | "dd") || len < 512 || len % 512 != 0 {
                return Err("raw_image_required");
            }
            Scan::new(&image, MAX_WINDOW as u32).map_err(|_| "image_too_large")?;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let job = Arc::new(Job {
            history: None,
            id: id.clone(),
            image_stamp: path.metadata().and_then(|m| m.modified()).ok(),
            decoder: if mode == Mode::Video && std::env::var_os("DISKOTTER_FFMPEG").is_some() {
                image.decoder_input().ok()
            } else {
                None
            },
            image: Arc::new(image),
            #[cfg(windows)]
            binding: None,
            #[cfg(target_os = "macos")]
            mac: Default::default(),
            scope: OnceLock::new(),
            choices: OnceLock::new(),
            path: path.canonicalize().map_err(|_| "read_error")?,
            results: Mutex::new(None),
            mode,
            stopped: false.into(),
            started: false.into(),
            progress: 0.into(),
        });
        if let Some(old) = self.0.lock().map_err(|_| "busy")?.replace(job) {
            old.stopped.store(true, Ordering::Release);
        }
        Ok(Ticket {
            id,
            length: len.to_string(),
            source_label: if mode == Mode::Video {
                "Video copy"
            } else {
                "Disk image"
            }
            .into(),
        })
    }
    #[cfg(windows)]
    pub fn open_local(&self, path: std::path::PathBuf) -> Result<Ticket> {
        let binding = Binding::directory(&path)?;
        self.open_live(Mode::Folder, binding, path)
    }
    #[cfg(windows)]
    pub fn open_disk(&self, id: &str, mode: Mode) -> Result<Ticket> {
        if !matches!(mode, Mode::Deleted | Mode::Formatted | Mode::Imaging) {
            return Err("invalid_mode");
        }
        self.open_live(mode, Binding::selected(id)?, Default::default())
    }
    #[cfg(windows)]
    fn open_live(&self, mode: Mode, binding: Binding, path: std::path::PathBuf) -> Result<Ticket> {
        if binding.disk.whole() != (mode == Mode::Imaging) {
            return Err("invalid_mode");
        }
        if binding.disk.startup
            && (!matches!(mode, Mode::Deleted | Mode::Folder) || binding.disk.partitions.len() != 1)
        {
            return Err("live_volume_only");
        }
        let source = crate::live::Reader::open(binding.disk.clone())?;
        binding.confirm(&path)?;
        let ticket = Ticket {
            id: uuid::Uuid::new_v4().to_string(),
            length: source.len().to_string(),
            source_label: binding.label(),
        };
        let next = Job {
            history: None,
            id: ticket.id.clone(),
            mode,
            decoder: None,
            image_stamp: None,
            image: Arc::new(source),
            path,
            binding: Some(binding),
            results: Mutex::new(None),
            #[cfg(target_os = "macos")]
            mac: Default::default(),
            scope: OnceLock::new(),
            choices: OnceLock::new(),
            stopped: false.into(),
            started: false.into(),
            progress: 0.into(),
        };
        if let Some(old) = self.0.lock().map_err(|_| "busy")?.replace(Arc::new(next)) {
            old.stopped.store(true, Ordering::Release);
        }
        Ok(ticket)
    }
    // Reuse the same open input, revoke the old selection and every result handle.
    pub fn change_folder(&self, id: &str) -> Result<Ticket> {
        let mut guard = self.0.lock().map_err(|_| "busy")?;
        let prev = guard
            .as_ref()
            .filter(|j| j.id == id && j.mode == Mode::Folder)
            .ok_or("stale_handle")?;
        let choices = prev.choices.get().ok_or("no_directories")?.clone();
        let ticket = Ticket {
            id: uuid::Uuid::new_v4().to_string(),
            length: prev.len().to_string(),
            #[cfg(windows)]
            source_label: prev
                .binding
                .as_ref()
                .map(Binding::label)
                .unwrap_or_else(|| "Disk image".into()),
            #[cfg(not(windows))]
            source_label: "Disk image".into(),
        };
        let next = Job {
            history: None,
            id: ticket.id.clone(),
            mode: prev.mode,
            decoder: None,
            image_stamp: prev.image_stamp,
            image: prev.image.clone(),
            #[cfg(windows)]
            binding: prev.binding.clone(),
            path: prev.path.clone(),
            results: Mutex::new(None),
            #[cfg(target_os = "macos")]
            mac: Default::default(),
            scope: OnceLock::new(),
            choices: OnceLock::from(choices),
            stopped: false.into(),
            started: false.into(),
            progress: 0.into(),
        };
        prev.stopped.store(true, Ordering::Release);
        *guard = Some(Arc::new(next));
        Ok(ticket)
    }
    pub fn find(&self, id: &str) -> Result<Arc<Job>> {
        self.0
            .lock()
            .map_err(|_| "busy")?
            .as_ref()
            .filter(|job| job.id == id)
            .cloned()
            .ok_or("stale_handle")
    }
    pub fn close(&self, id: &str) -> Result<()> {
        let mut jobs = self.0.lock().map_err(|_| "busy")?;
        let job = jobs
            .as_ref()
            .filter(|job| job.id == id)
            .ok_or("stale_handle")?;
        job.stopped.store(true, Ordering::Release);
        let closing = jobs.take();
        drop(jobs);
        #[cfg(target_os = "macos")]
        if let Some(b) = closing.as_ref().and_then(|j| j.mac.external.as_ref()) {
            b.close()
        }
        drop(closing);
        Ok(())
    }
}
impl Job {
    pub(crate) fn confirm_source(&self) -> Result<()> {
        self.check()?;
        if let Some(h) = &self.history {
            h.confirm()?;
        }
        if let Some(stamp) = self.image_stamp {
            let meta = self.path.metadata().map_err(|_| "source_changed")?;
            if !meta.is_file() || meta.len() != self.len() || meta.modified().ok() != Some(stamp) {
                return Err("source_changed");
            }
        }
        #[cfg(windows)]
        if let Some(binding) = &self.binding {
            binding.confirm(&self.path)?;
        }
        #[cfg(target_os = "macos")]
        self.confirm_mac()?;
        self.check()
    }
    pub(crate) fn batch_key(&self, layout: &Layout, items: &[usize]) -> Result<String> {
        Ok(self.batch_hash(layout, items)?[..24].to_owned())
    }
    pub(crate) fn batch_hash(&self, layout: &Layout, items: &[usize]) -> Result<String> {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"DiskOtter/verified-output/v1");
        if let Some(h) = &self.history {
            h.confirm()?;
            hash.update(h.stamp());
        }
        hash.update(self.len().to_le_bytes());
        #[cfg(target_os = "macos")]
        if let Some(key) = self.mac.key.get() {
            self.confirm_source()?;
            hash.update(key);
        }
        if self.scope.get().is_some() || self.mode == Mode::Folder {
            let (reference, path, recursive) = self.scope.get().ok_or("invalid_scope")?;
            hash.update(b"folder/v1");
            hash.update(reference.to_le_bytes());
            hash.update([u8::from(*recursive)]);
            hash.update((path.len() as u64).to_le_bytes());
            hash.update(path.as_bytes());
        }
        if let Some(stamp) = self.image_stamp {
            let now = self.path.metadata().map_err(|_| "source_changed")?;
            if now.len() != self.len() || now.modified().ok() != Some(stamp) {
                return Err("source_changed");
            }
            hash.update(
                stamp
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
                    .to_le_bytes(),
            );
        }
        #[cfg(windows)]
        if let Some(b) = &self.binding {
            let p = b
                .disk
                .partitions
                .iter()
                .find(|p| p.start.to_string() == layout.volume_offset)
                .ok_or("device_changed")?;
            recovery::Partition::open(self, p.start, p.bytes)
                .and_then(|v| v.verify_selected(layout, items))
                .map_err(|_| "source_changed")?;
            hash.update(b.disk.fingerprint());
        }
        hash.update(serde_json::to_vec(&(layout, items)).map_err(|_| "report_failed")?);
        Ok(format!("{:x}", hash.finalize()))
    }
    pub(crate) fn conflicts_with(&self, disk: u32) -> Result<bool> {
        Ok(self.source_disk()? == disk
            || self
                .history
                .as_ref()
                .is_some_and(|h| h.original_disk == disk))
    }
    pub(crate) fn source_disk(&self) -> Result<u32> {
        if let Some(h) = &self.history {
            return Ok(h.disk);
        }
        #[cfg(windows)]
        if let Some(b) = &self.binding {
            return Ok(b.disk.number);
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(b) = &self.mac.external {
                return Ok(b.number());
            }
            if let Some(b) = &self.mac.logical {
                return Ok(b.number);
            }
        }
        crate::export::disk(&self.path).map_err(|_| "unknown_source_disk")
    }
    #[cfg(windows)]
    pub fn imaging_id(&self) -> Result<String> {
        let b = self
            .binding
            .as_ref()
            .filter(|b| b.disk.whole() && self.mode == Mode::Imaging)
            .ok_or("invalid_mode")?;
        if self.started.swap(true, Ordering::AcqRel) {
            return Err("already_started");
        }
        Ok(b.disk.fingerprint()[..16]
            .iter()
            .map(|n| format!("{n:02x}"))
            .collect())
    }
    pub fn input_type(&self) -> &'static str {
        if self.history.is_some() {
            return "history";
        }
        #[cfg(windows)]
        if self.binding.is_some() {
            return "physical";
        }
        #[cfg(target_os = "macos")]
        {
            if self.mac.external.is_some() {
                return "physical";
            }
            if self.mac.logical.is_some() {
                return "logical";
            }
        }
        "image"
    }
    pub fn progress(&self) -> String {
        self.progress.load(Ordering::Relaxed).to_string()
    }
    pub(crate) fn check(&self) -> Result<()> {
        if self.stopped.load(Ordering::Acquire) {
            Err("cancelled")
        } else {
            Ok(())
        }
    }
    pub fn results(&self) -> Result<Arc<Vec<Layout>>> {
        self.check()?;
        self.results
            .lock()
            .map_err(|_| "busy")?
            .clone()
            .ok_or("no_results")
    }
    pub fn list_folders(&self) -> Result<Vec<String>> {
        self.check()?;
        if self.mode != Mode::Folder || self.started.load(Ordering::Acquire) {
            return Err("invalid_mode");
        }
        if self.choices.get().is_none() {
            #[cfg(windows)]
            let list = if let Some(b) = &self.binding {
                let (_, rel, id) = b.scope.as_ref().ok_or("invalid_scope")?;
                let p = &b.disk.partitions[0];
                let only = recovery::Partition::open(self, p.start, p.bytes)
                    .and_then(|v| v.folder_by_reference(rel, *id))
                    .map_err(|_| "ntfs_unavailable")?
                    .ok_or("directory_changed")?;
                vec![only]
            } else {
                recovery::folders(self).map_err(|_| "ntfs_unavailable")?
            };
            #[cfg(not(windows))]
            let list = recovery::folders(self).map_err(|_| "ntfs_unavailable")?;
            self.choices.set(Arc::new(list)).map_err(|_| "busy")?;
        }
        self.check()?;
        Ok(self
            .choices
            .get()
            .ok_or("no_directories")?
            .iter()
            .map(|f| f.path.clone())
            .collect())
    }
    fn search(&self, scope: Option<(&recovery::Folder, bool)>) -> Result<(Vec<Layout>, usize)> {
        #[cfg(windows)]
        if let Some(binding) = &self.binding {
            let mut found = vec![];
            let mut skipped = 0;
            let mut success = false;
            for p in binding
                .disk
                .partitions
                .iter()
                .filter(|p| p.fs.eq_ignore_ascii_case("NTFS"))
            {
                self.check()?;
                let result = recovery::Partition::open(self, p.start, p.bytes).and_then(|v| {
                    if let Some((dir, recursive)) = scope {
                        v.deleted_in(dir, recursive).map(|l| vec![l])
                    } else if self.mode == Mode::Deleted {
                        v.deleted().map(|l| vec![l])
                    } else {
                        v.formatted()
                    }
                });
                match result {
                    Ok(items) => {
                        found.extend(items);
                        success = true;
                    }
                    Err(diskotter_ntfs::Error::Source(_)) => return Err("device_changed"),
                    Err(_) => skipped += 1,
                }
            }
            if !success {
                return Err("ntfs_unavailable");
            }
            return Ok((found, skipped));
        }
        let found = if let Some((dir, recursive)) = scope {
            recovery::deleted_in(self, dir, recursive).map(|l| vec![l])
        } else if self.mode == Mode::Deleted {
            recovery::deleted(self).map(|l| vec![l])
        } else {
            recovery::formatted(self)
        }
        .map_err(|_| "ntfs_unavailable")?;
        Ok((found, 0))
    }
    pub fn run(&self, scope: Option<Selection>) -> Result<Outcome> {
        if let Some(h) = &self.history {
            if scope.is_some() || self.started.swap(true, Ordering::AcqRel) {
                return Err("invalid_scope");
            }
            self.scope
                .set((0, "history".into(), h.recursive))
                .map_err(|_| "invalid_scope")?;
            let layout = h.scan(self, || self.check())?;
            self.confirm_source()?;
            let layouts = serde_json::json!([&layout]);
            *self.results.lock().map_err(|_| "busy")? = Some(Arc::new(vec![layout]));
            return Ok(Outcome::Search {
                layouts,
                skipped_partitions: 0,
                export_enabled: true,
            });
        }
        if matches!(
            self.mode,
            Mode::Apple | Mode::Research | Mode::Anonymous | Mode::Logical | Mode::Imaging
        ) || scope.is_some() != (self.mode == Mode::Folder)
        {
            return Err("invalid_scope");
        }
        self.check()?;
        if self.started.swap(true, Ordering::AcqRel) {
            return Err("already_started");
        }
        let image = self.image.as_ref();
        let outcome = if self.mode == Mode::Video {
            let a = diskotter_inspect::inspect(image.len(), |o, n| {
                self.check().ok()?;
                let b = image.read(o, n).ok()?;
                self.progress.fetch_add(b.len() as u64, Ordering::Relaxed);
                Some(b)
            });
            Outcome::Video {
                decode: self
                    .decoder
                    .as_ref()
                    .and_then(|f| f.try_clone().ok())
                    .map(|f| {
                        diskotter_inspect::decode::verify(f, &a.report, || self.check().is_ok())
                    }),
                report: Box::new(a.report),
            }
        } else if self.mode == Mode::Fragments {
            let found = recovery::video_fragments(self, || self.check().is_ok())
                .map_err(|_| "read_error")?;
            let layouts = serde_json::to_value(&found).map_err(|_| "report_failed")?;
            *self.results.lock().map_err(|_| "busy")? = Some(Arc::new(found));
            Outcome::Search {
                layouts,
                skipped_partitions: 0,
                export_enabled: cfg!(any(windows, target_os = "macos")),
            }
        } else if matches!(self.mode, Mode::Deleted | Mode::Folder | Mode::Formatted) {
            let selection = if let Some(choice) = scope {
                let dir = self
                    .choices
                    .get()
                    .and_then(|i| i.get(choice.index))
                    .ok_or("invalid_scope")?;
                self.confirm_source()?;
                self.scope
                    .set((dir.reference(), dir.path.clone(), choice.recursive))
                    .map_err(|_| "invalid_scope")?;
                Some((dir, choice.recursive))
            } else {
                None
            };
            let (found, skipped_partitions) = self.search(selection)?;
            self.confirm_source()?;
            let layouts = serde_json::to_value(&found).map_err(|_| "report_failed")?;
            *self.results.lock().map_err(|_| "busy")? = Some(Arc::new(found));
            Outcome::Search {
                layouts,
                skipped_partitions,
                export_enabled: cfg!(any(windows, target_os = "macos")),
            }
        } else {
            let b = image.read(0, 512).map_err(|_| "read_error")?;
            let signature = match &b[3..11] {
                b"NTFS    " => "NTFS",
                b"EXFAT   " => "exFAT",
                _ if &b[82..90] == b"FAT32   " => "FAT32",
                _ if &b[510..] == b"\x55\xaa" => "Boot sector",
                _ => "Unknown",
            };
            if let Ok(found) = recovery::card::layouts(self) {
                self.check()?;
                let layouts = serde_json::to_value(&found).map_err(|_| "report_failed")?;
                *self.results.lock().map_err(|_| "busy")? = Some(Arc::new(found));
                return Ok(Outcome::Search {
                    layouts,
                    skipped_partitions: 0,
                    export_enabled: cfg!(any(windows, target_os = "macos")),
                });
            }
            let mut scan = Scan::new(image, MAX_WINDOW as u32).map_err(|_| "image_too_large")?;
            loop {
                self.check()?;
                if !scan.advance(image).map_err(|_| "read_error")? {
                    break;
                }
                self.progress.store(scan.covered(), Ordering::Relaxed);
                if scan.blocks().last() == Some(&Mark::Unknown) {
                    return Err("incomplete_image");
                }
            }
            Outcome::Survey {
                covered: scan.covered().to_string(),
                unknown_blocks: 0,
                signature,
            }
        };
        self.check()?;
        Ok(outcome)
    }
}

impl Source for Job {
    fn len(&self) -> u64 {
        self.image.len()
    }
    fn read(&self, offset: u64, size: usize) -> diskotter_source::Result<Vec<u8>> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(diskotter_source::ReadError::InvalidSource);
        }
        let b = self.image.read(offset, size)?;
        self.progress.fetch_add(b.len() as u64, Ordering::Relaxed);
        Ok(b)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deny_paths_stale_handles_and_reopen_after_failure() {
        let p = std::env::temp_dir().join(format!("diskotter-{}.img", uuid::Uuid::new_v4()));
        let f = std::fs::File::create_new(&p).unwrap();
        let jobs = Jobs::default();
        assert!(jobs.open(Mode::Card, p.parent().unwrap()).is_err());
        assert!(jobs.open(Mode::Card, &p).is_err());
        f.set_len(4096).unwrap();
        let a = jobs.open(Mode::Card, &p).unwrap();
        assert!(jobs.find(p.to_str().unwrap()).is_err());
        assert!(jobs.find("../private.img").is_err());
        let active = jobs.find(&a.id).unwrap();
        jobs.close(&a.id).unwrap();
        assert!(matches!(active.run(None), Err("cancelled")));
        assert!(jobs.find(&a.id).is_err());
        let b = jobs.open(Mode::Card, &p).unwrap();
        f.set_len(0).unwrap();
        assert!(matches!(
            jobs.find(&b.id).unwrap().run(None),
            Err("read_error")
        ));
        f.set_len(4096).unwrap();
        let c = jobs.open(Mode::Card, &p).unwrap();
        assert!(jobs.close(&b.id).is_err());
        let task = jobs.find(&c.id).unwrap();
        assert!(matches!(task.run(None), Ok(Outcome::Survey { .. })));
        assert!(matches!(task.run(None), Err("already_started")));
        assert_eq!(task.progress(), "4096");
        jobs.close(&c.id).unwrap();
        drop((f, active, task));
        std::fs::remove_file(p).unwrap();
    }
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "requires the disposable Windows CI disk"]
fn vhd_export() {
    use crate::export::save;
    use sha2::{Digest, Sha256};
    let input = std::path::PathBuf::from(std::env::var_os("DISKOTTER_CI_READONLY").unwrap());
    let jobs = Jobs::default();
    let mut other_key = None;
    for (mode, folder, recursive, expected) in [
        (Mode::Deleted, "", false, 1),
        (Mode::Formatted, "", false, 1),
        (Mode::Folder, "Photos", false, 2),
        (Mode::Folder, "Photos", true, 4),
        (Mode::Folder, "Photos/2025", false, 1),
        (Mode::Folder, "Photos/2025", true, 2),
        (Mode::Folder, "Photos/2025/旅行", false, 1),
        (Mode::Folder, "Photos-old", true, 2),
        (Mode::Folder, "Other", false, 1),
        (Mode::Folder, "Other", true, 1),
    ] {
        let output = tempfile::tempdir().unwrap();
        let path = input.join(if mode == Mode::Folder {
            "FOLDER.img"
        } else {
            "PRIVATE_MARKER_NTFS.img"
        });
        let before = Sha256::digest(std::fs::read(&path).unwrap());
        let t = jobs.open(mode, &path).unwrap();
        let job = jobs.find(&t.id).unwrap();
        let scope = if mode == Mode::Folder {
            let folders = job.list_folders().unwrap();
            Some(Selection {
                index: folders.iter().position(|f| f == folder).unwrap(),
                recursive,
            })
        } else {
            None
        };
        job.run(scope).unwrap();
        let results = job.results().unwrap();
        let n = results[0].candidates.len();
        assert_eq!(n, expected, "{folder}");
        for entry in &results[0].candidates {
            assert!(entry.preview(&*job).unwrap().starts_with(b"local preview"));
            if !folder.is_empty() {
                let relative = entry
                    .path
                    .as_ref()
                    .unwrap()
                    .strip_prefix(&format!("{folder}/"))
                    .unwrap();
                assert!(recursive || !relative.contains('/'));
            }
        }
        // Identical results must not authorize reloading a different scope.
        if folder == "Other" {
            let key = job.batch_key(&results[0], &[0]).unwrap();
            if recursive {
                assert_ne!(other_key.as_ref(), Some(&key));
            }
            other_key = Some(key);
        }
        let selection: Vec<_> = (0..n).collect();
        assert_eq!(save(&job, 0, selection.clone(), &input), Err("same_disk"));
        assert_eq!(save(&job, 0, selection.clone(), output.path()), Ok(n));
        assert_eq!(save(&job, 0, selection.clone(), output.path()), Ok(n));
        assert_eq!(output.path().read_dir().unwrap().count(), 1);
        let prior = output
            .path()
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(
            crate::export::reopen(&job, 0, &prior),
            Ok(selection.clone())
        );
        jobs.close(&t.id).unwrap();
        assert_eq!(save(&job, 0, selection, output.path()), Err("cancelled"));
        assert_eq!(before, Sha256::digest(std::fs::read(&path).unwrap()));
    }

    // Ten distinct selections over one generated image include identical
    // basenames in different directories, missing parents and recycle pairs.
    let path = input.join("FOLDER.img");
    let before = Sha256::digest(std::fs::read(&path).unwrap());
    for mask in 1usize..=10 {
        let dest = tempfile::tempdir().unwrap();
        let t = jobs.open(Mode::Deleted, &path).unwrap();
        let job = jobs.find(&t.id).unwrap();
        job.run(None).unwrap();
        let list = job.results().unwrap();
        let files = &list[0].candidates;
        let items: Vec<_> = (0..files.len())
            .filter(|i| mask == 10 || mask & (1usize << *i) != 0)
            .collect();
        assert!(!items.is_empty());
        assert_eq!(save(&job, 0, items.clone(), &input), Err("same_disk"));
        assert_eq!(save(&job, 0, items.clone(), dest.path()), Ok(items.len()));
        let batch = dest
            .path()
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        jobs.close(&t.id).unwrap();
        assert_eq!(save(&job, 0, items.clone(), dest.path()), Err("cancelled"));
        let again = jobs.open(Mode::Deleted, &path).unwrap();
        let next = jobs.find(&again.id).unwrap();
        next.run(None).unwrap();
        assert_eq!(crate::export::reopen(&next, 0, &batch), Ok(items.clone()));
        assert_eq!(save(&next, 0, items.clone(), dest.path()), Ok(items.len()));
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(batch.join("DiskOtter-verified.json")).unwrap())
                .unwrap();
        assert_eq!(report["files"].as_array().unwrap().len(), items.len());
        assert_eq!(report["original_content_verified"], false);
        if mask == 10 {
            let mut queue = vec![batch.clone()];
            let mut copies = vec![];
            while let Some(dir) = queue.pop() {
                for file in dir.read_dir().unwrap() {
                    let path = file.unwrap().path();
                    if path.is_dir() {
                        queue.push(path)
                    } else if path.extension().is_some_and(|ext| ext == "txt") {
                        copies.push(path)
                    }
                }
            }
            assert_eq!(copies.len(), items.len());
            assert!(
                copies
                    .iter()
                    .filter(|p| p.to_string_lossy().ends_with("notes.txt"))
                    .count()
                    >= 2
            );
            std::fs::write(&copies[0], b"do not replace").unwrap();
            assert_eq!(save(&next, 0, items, dest.path()), Err("already_exists"));
            assert_eq!(std::fs::read(&copies[0]).unwrap(), b"do not replace");
        }
        jobs.close(&again.id).unwrap();
    }
    assert_eq!(before, Sha256::digest(std::fs::read(&path).unwrap()));
}
