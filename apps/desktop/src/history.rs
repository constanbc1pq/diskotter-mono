//! Read only on-disk history selected in the native UI. Never substitute the
//! current folder for a missing version. Renderer receives opaque choice IDs.
use crate::jobs::{Jobs, Ticket};
use diskotter_ntfs::recovery::{self, Layout};
use diskotter_source::{ReadError, Source, MAX_WINDOW};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::SystemTime,
};
use tauri::{Manager, State};
type Result<T> = std::result::Result<T, &'static str>;
#[cfg(target_os = "macos")]
mod apple;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "macos")]
use apple as platform;
#[cfg(target_os = "macos")]
pub use apple::{is_startup, relative, startup};
#[cfg(windows)]
use windows as platform;

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Desktop,
    Documents,
    Downloads,
    Home,
    Folder,
    Trash,
    Startup,
}

pub async fn location(app: &tauri::AppHandle, place: Place) -> Result<Option<PathBuf>> {
    let path = app.path();
    Ok(Some(
        match place {
            Place::Desktop => path.desktop_dir(),
            Place::Documents => path.document_dir(),
            Place::Downloads => path.download_dir(),
            Place::Home => path.home_dir(),
            Place::Startup => return Ok(Some(platform::startup())),
            Place::Trash => {
                return Ok(Some(platform::trash(
                    path.home_dir().map_err(|_| "invalid_folder")?,
                )?))
            }
            Place::Folder => {
                return Ok(rfd::AsyncFileDialog::new()
                    .set_title(crate::language::local_folder())
                    .pick_folder()
                    .await
                    .map(|v| v.path().to_owned()))
            }
        }
        .map_err(|_| "invalid_folder")?,
    ))
}

#[derive(Clone, PartialEq, Eq)]
struct Identity(u64, u64);
struct Choice {
    id: String,
    live: PathBuf,
    identity: Identity,
    kind: Kind,
    disk: u32,
}
enum Kind {
    #[cfg(target_os = "macos")]
    Deep,
    Trash,
    Snapshot(String),
    Compare,
}
static OPTIONS: Mutex<Vec<Choice>> = Mutex::new(Vec::new());
fn denied(err: std::io::Error) -> &'static str {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => "history_denied",
        std::io::ErrorKind::NotFound => "history_missing",
        _ => "history_unavailable",
    }
}
pub fn prepare(live: PathBuf, bin: bool) -> Result<Value> {
    let identity = platform::directory(&live)?;
    #[cfg(target_os = "macos")]
    let startup = !bin && platform::is_startup(&live);
    #[cfg(target_os = "macos")]
    let (disk, deep_blocked) = crate::mac::history_source(&live, startup)?;
    #[cfg(windows)]
    let (disk, deep_blocked) = (platform::disk(&live)?, None::<&str>);
    let mut options = Vec::new();
    let mut list = Vec::new();
    let mut add = |kind: Kind, code: &str, label: &str| {
        let id = uuid::Uuid::new_v4().to_string();
        list.push(json!({"id":id,"kind":code,"label":label}));
        options.push(Choice {
            id,
            live: live.clone(),
            identity: identity.clone(),
            kind,
            disk,
        });
    };
    let mut unavailable = false;
    if bin {
        add(Kind::Trash, "trash", "");
    } else {
        match platform::versions(&live) {
            Ok(rows) => {
                for (token, date) in rows {
                    add(Kind::Snapshot(token), "snapshot", &date);
                }
            }
            Err(_) => unavailable = true,
        }
        #[cfg(target_os = "macos")]
        if startup && deep_blocked.is_none() {
            add(Kind::Deep, "deep", "")
        }
        add(Kind::Compare, "compare", "");
    }
    *OPTIONS.lock().map_err(|_| "busy")? = options;
    Ok(
        json!({"history":true,"location":live,"versions":list,"unavailable":unavailable,"deepBlocked":deep_blocked}),
    )
}
#[tauri::command]
pub async fn history_locations(app: tauri::AppHandle, place: Place) -> Result<Value> {
    if crate::smoke() {
        return Err("invalid_mode");
    }
    let Some(path) = location(&app, place).await? else {
        return Ok(Value::Null);
    };
    tauri::async_runtime::spawn_blocking(move || prepare(path, place == Place::Trash))
        .await
        .map_err(|_| "worker_failed")?
}
#[tauri::command]
pub async fn history_open(
    key: String,
    recursive: bool,
    jobs: State<'_, Jobs>,
) -> Result<Option<Ticket>> {
    if crate::smoke() {
        return Err("invalid_mode");
    }
    // Cancelling the folder picker must leave the original location usable,
    // especially when a backup is the only available comparison source.
    let compare = {
        let choices = OPTIONS.lock().map_err(|_| "busy")?;
        let choice = choices.iter().find(|c| c.id == key).ok_or("stale_handle")?;
        matches!(choice.kind, Kind::Compare)
    };
    let path = if compare {
        let Some(p) = rfd::AsyncFileDialog::new()
            .set_title(crate::language::earlier_folder())
            .pick_folder()
            .await
        else {
            return Ok(None);
        };
        Some(p.path().to_owned())
    } else {
        None
    };
    let choice = {
        let mut choices = OPTIONS.lock().map_err(|_| "busy")?;
        let i = choices
            .iter()
            .position(|x| x.id == key)
            .ok_or("stale_handle")?;
        choices.remove(i)
    };
    #[cfg(target_os = "macos")]
    if matches!(choice.kind, Kind::Deep) {
        let msg = format!("{}\n{}", choice.live.display(), crate::language::deep());
        if !crate::mac::consent(crate::language::access(), &msg).await {
            return Ok(None);
        }
    }
    #[cfg(target_os = "macos")]
    if let Kind::Snapshot(name) = &choice.kind {
        let msg = format!(
            "{}\n{}\n{}",
            choice.live.display(),
            name,
            crate::language::mount()
        );
        if !crate::mac::consent(crate::language::access(), &msg).await {
            return Ok(None);
        }
    }
    let jobs = jobs.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if platform::directory(&choice.live)? != choice.identity
            || platform::disk(&choice.live)? != choice.disk
        {
            return Err("directory_changed");
        }
        #[cfg(target_os = "macos")]
        if matches!(choice.kind, Kind::Deep) {
            let b = crate::mac::open_startup(&choice.live, choice.disk)?;
            return jobs
                .open_mac(crate::jobs::Mode::Apple, Some(b), None)
                .map(Some);
        }
        let source = History::open(choice, path, recursive)?;
        jobs.open_history(source).map(Some)
    })
    .await
    .map_err(|_| "worker_failed")?
}

struct Entry {
    relative: String,
    path: PathBuf,
    id: Identity,
    modified: SystemTime,
    len: u64,
    offset: u64,
    origin: &'static str,
}
struct Index {
    files: Vec<Entry>,
    len: u64,
    skipped: usize,
    limited: bool,
}
pub struct History {
    root: PathBuf,
    anchor: Identity,
    live: PathBuf,
    live_id: Identity,
    pub disk: u32,
    pub original_disk: u32,
    pub recursive: bool,
    bin: bool,
    method: &'static str,
    version: String,
    index: OnceLock<Index>,
    _mount: Option<platform::Mount>,
}
impl History {
    fn open(c: Choice, previous: Option<PathBuf>, recursive: bool) -> Result<Self> {
        let bin = matches!(c.kind, Kind::Trash);
        let (root, method, disk, version, mount) = match c.kind {
            #[cfg(target_os = "macos")]
            Kind::Deep => return Err("invalid_mode"),
            Kind::Trash => (c.live.clone(), "local_trash", c.disk, "trash".into(), None),
            Kind::Compare => {
                let path = previous.ok_or("invalid_scope")?;
                if path.starts_with(&c.live) || c.live.starts_with(&path) {
                    return Err("history_overlap");
                }
                let disk = platform::disk(&path).map_err(|_| "unknown_backup_disk")?;
                (path, "backup_missing", disk, "compare".into(), None)
            }
            Kind::Snapshot(v) => {
                let (path, mount) = platform::version(&c.live, &v)?;
                (path, "snapshot_missing", c.disk, v, mount)
            }
        };
        let anchor = platform::directory(&root)?;
        if method == "backup_missing" && anchor == c.identity {
            return Err("history_overlap");
        }
        Ok(Self {
            root,
            anchor,
            live: c.live,
            live_id: c.identity,
            disk,
            original_disk: c.disk,
            recursive,
            bin,
            method,
            version,
            index: OnceLock::new(),
            _mount: mount,
        })
    }
    pub fn confirm(&self) -> Result<()> {
        if platform::directory(&self.live)? != self.live_id
            || platform::directory(&self.root)? != self.anchor
        {
            return Err("source_changed");
        }
        Ok(())
    }
    pub fn stamp(&self) -> String {
        format!(
            "{}:{}:{:?}:{}:{}:{}",
            self.method, self.version, self.live, self.live_id.1, self.anchor.1, self.disk
        )
    }
    // A missing path is evidence only if every existing ancestor was
    // accessible and was not a redirect. Do not read current file contents.
    fn classify(
        &self,
        relative: &Path,
        size: u64,
        modified: SystemTime,
    ) -> Result<Option<&'static str>> {
        if self.bin {
            return Ok(Some(self.method));
        }
        let mut live = self.live.clone();
        let mut parts = relative.components().peekable();
        while let Some(Component::Normal(part)) = parts.next() {
            live.push(part);
            let m = match fs::symlink_metadata(&live) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(self.method)),
                Err(e) => return Err(denied(e)),
            };
            if !platform::ordinary(&m) {
                return Err("history_denied");
            }
            if parts.peek().is_some() {
                if !m.is_dir() || platform::directory(&live)?.0 != self.live_id.0 {
                    return Err("directory_changed");
                }
            } else if !m.is_file() || m.len() != size || m.modified().ok() != Some(modified) {
                return Ok(Some("earlier_version"));
            }
        }
        Ok(None)
    }
    fn collect(&self, check: impl Fn() -> Result<()>) -> Result<Index> {
        self.confirm()?;
        let mut index = Index {
            files: vec![],
            len: 0,
            skipped: 0,
            limited: false,
        };
        let mut todo = vec![(self.root.clone(), PathBuf::new())];
        let mut budget = 250_000usize;
        'outer: while let Some((dir, prefix)) = todo.pop() {
            check()?;
            if !platform::directory(&dir).is_ok_and(|v| v.0 == self.anchor.0) {
                index.skipped += 1;
                continue;
            }
            let entries = match fs::read_dir(&dir) {
                Ok(v) => v,
                Err(e) if dir == self.root => return Err(denied(e)),
                Err(_) => {
                    index.skipped += 1;
                    continue;
                }
            };
            let first_child = todo.len();
            for e in entries {
                check()?;
                if budget == 0 || index.files.len() >= 20000 {
                    index.limited = true;
                    break 'outer;
                }
                budget -= 1;
                let Ok(e) = e else {
                    index.skipped += 1;
                    continue;
                };
                let path = e.path();
                let name = e.file_name();
                if name == ".DS_Store"
                    || name == "desktop.ini"
                    || path.extension().is_some_and(|x| x == "icloud")
                {
                    continue;
                }
                let Ok(m) = fs::symlink_metadata(&path) else {
                    index.skipped += 1;
                    continue;
                };
                if !platform::ordinary(&m) {
                    index.skipped += 1;
                    continue;
                }
                let relative = if self.bin && dir == self.root {
                    let Some(p) = platform::trash_name(&path, &m) else {
                        index.skipped += 1;
                        continue;
                    };
                    p
                } else {
                    prefix.join(name)
                };
                if relative
                    .components()
                    .any(|p| !matches!(p, Component::Normal(_)))
                    || relative.components().count() > 128
                {
                    index.skipped += 1;
                    continue;
                }
                if m.is_dir() {
                    if self.recursive {
                        todo.push((path, relative))
                    }
                    continue;
                }
                if !m.is_file() || m.len() == 0 || m.len() > 8 << 30 {
                    index.skipped += 1;
                    continue;
                }
                let Ok(modified) = m.modified() else {
                    index.skipped += 1;
                    continue;
                };
                let origin = match self.classify(&relative, m.len(), modified) {
                    Ok(Some(reason)) => reason,
                    Ok(None) => continue,
                    Err(_) => {
                        index.skipped += 1;
                        continue;
                    }
                };
                let Some(rel) = relative.to_str() else {
                    index.skipped += 1;
                    continue;
                };
                if rel.len() > 4096 || rel.chars().any(char::is_control) {
                    index.skipped += 1;
                    continue;
                }
                let Ok((_, id)) = platform::file(&path) else {
                    index.skipped += 1;
                    continue;
                };
                if id.0 != self.anchor.0 {
                    index.skipped += 1;
                    continue;
                }
                index.files.push(Entry {
                    relative: rel.replace(std::path::MAIN_SEPARATOR, "/"),
                    path,
                    id,
                    modified,
                    len: m.len(),
                    offset: 0,
                    origin,
                });
            }
            // Search user folders before large system and app trees on whole-volume searches.
            todo[first_child..].sort_by_key(|(p, _)| {
                match p.file_name().and_then(|n| n.to_str()) {
                    Some("Users" | "Desktop" | "Documents" | "Downloads" | "Pictures") => 2,
                    Some(
                        "Library" | "System" | "Applications" | "private" | "Windows"
                        | "Program Files",
                    ) => 0,
                    _ => 1,
                }
            });
        }
        // Prioritize disappeared files over modified ones for the hash budget.
        index.files.sort_by(|a, b| {
            (a.origin == "earlier_version", &a.relative)
                .cmp(&(b.origin == "earlier_version", &b.relative))
        });
        for f in &mut index.files {
            f.offset = index.len;
            index.len += f.len
        }
        Ok(index)
    }
    pub fn scan(&self, src: &dyn Source, check: impl Fn() -> Result<()>) -> Result<Layout> {
        let idx = self.collect(check)?;
        self.index.set(idx).map_err(|_| "already_started")?;
        let idx = self.index.get().ok_or("busy")?;
        let entries = idx
            .files
            .iter()
            .map(|f| (f.relative.clone(), f.offset, f.len))
            .collect();
        let mut layout =
            recovery::apple::logical(src, entries, idx.skipped).map_err(|_| "history_read")?;
        layout.limited |= idx.limited;
        for candidate in &mut layout.candidates {
            candidate.origin = idx.files[candidate.record_id as usize].origin
        }
        Ok(layout)
    }
}
impl Source for History {
    fn len(&self) -> u64 {
        self.index.get().map(|v| v.len).unwrap_or(0)
    }
    fn read(&self, off: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        let bad = ReadError::InvalidSource;
        let idx = self.index.get().ok_or(ReadError::Bounds)?;
        let pos = idx
            .files
            .partition_point(|f| f.offset <= off)
            .checked_sub(1)
            .ok_or(ReadError::Bounds)?;
        let item = &idx.files[pos];
        let at = off - item.offset;
        if n > MAX_WINDOW || at > item.len || n as u64 > item.len - at {
            return Err(ReadError::Bounds);
        }
        let (mut input, id) = platform::file(&item.path).map_err(|_| bad)?;
        let same =
            |m: fs::Metadata| m.len() == item.len && m.modified().ok() == Some(item.modified);
        if id != item.id || !same(input.metadata()?) {
            return Err(ReadError::InvalidSource);
        }
        input.seek(SeekFrom::Start(at))?;
        let mut bytes = vec![0; n];
        input.read_exact(&mut bytes)?;
        if !same(input.metadata()?) {
            return Err(ReadError::InvalidSource);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Two ordinary generated directories. No snapshot mounts or real devices.
    #[test]
    fn local_history_excludes_unchanged_and_checks_depth_and_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let live = base.join("Today");
        let past = base.join("Before");
        fs::create_dir(&live).unwrap();
        fs::create_dir_all(past.join("Trip")).unwrap();
        fs::write(past.join("lost.txt"), b"lost contents").unwrap();
        fs::write(past.join("Trip/photo.jpg"), b"older data").unwrap();
        for dir in [&live, &past] {
            let f = File::create(dir.join("untouched")).unwrap();
            (&f).write_all(b"same").unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1234567890))
                .unwrap();
        }
        use std::io::Write;
        fs::write(past.join("edited.txt"), b"old").unwrap();
        fs::write(live.join("edited.txt"), b"new version").unwrap();
        #[cfg(target_os = "macos")]
        std::os::unix::fs::symlink(&live, past.join("redirect")).unwrap();
        for recursive in [false, true] {
            let h = History {
                root: past.clone(),
                anchor: platform::directory(&past).unwrap(),
                live: live.clone(),
                live_id: platform::directory(&live).unwrap(),
                disk: 11,
                original_disk: 12,
                recursive,
                bin: false,
                method: "snapshot_missing",
                version: "example".into(),
                index: OnceLock::new(),
                _mount: None,
            };
            let jobs = Jobs::default();
            let t = jobs.open_history(h).unwrap();
            let job = jobs.find(&t.id).unwrap();
            job.run(None).unwrap();
            let data = job.results().unwrap();
            let c = &data[0].candidates;
            assert_eq!(c.len(), if recursive { 3 } else { 2 });
            assert!(c
                .iter()
                .any(|v| v.name == "edited.txt" && v.origin == "earlier_version"));
            assert_eq!(
                c.iter()
                    .any(|v| v.path.as_deref() == Some("Trip/photo.jpg")),
                recursive
            );
            assert!(
                job.conflicts_with(11).unwrap()
                    && job.conflicts_with(12).unwrap()
                    && !job.conflicts_with(13).unwrap()
            );
            let lost = c.iter().find(|c| c.name == "lost.txt").unwrap();
            assert_eq!(lost.origin, "snapshot_missing");
            assert_eq!(lost.preview(&*job).unwrap(), b"lost contents");
            if recursive {
                fs::write(past.join("lost.txt"), b"replacement").unwrap();
                assert!(lost.preview(&*job).is_err());
            }
            jobs.close(&t.id).unwrap();
        }
    }
}
