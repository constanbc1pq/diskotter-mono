use super::*;
use crate::mac::{Binding as External, Logical};
use diskotter_ntfs::recovery::apple as parser;
use serde_json::{json, Value};

#[derive(Default)]
pub(super) struct State {
    pub(super) external: Option<Arc<External>>,
    pub(super) logical: Option<Arc<Logical>>,
    catalog: OnceLock<Arc<parser::Catalog>>,
    selected: OnceLock<usize>,
    dates: OnceLock<std::collections::HashMap<u64, (u64, u64)>>,
    metadata: OnceLock<u64>,
    pub(super) key: OnceLock<String>,
    class: OnceLock<&'static str>,
}
impl Jobs {
    pub fn revoke_mac(&self) -> Result<()> {
        let mut guard = self.0.lock().map_err(|_| "busy")?;
        if let Some(job) = guard.take() {
            job.stopped.store(true, Ordering::Release);
            if let Some(b) = &job.mac.external {
                b.close()
            }
        }
        crate::mac::clear();
        Ok(())
    }
    pub fn open_mac(
        &self,
        mode: Mode,
        external: Option<External>,
        logical: Option<Logical>,
    ) -> Result<Ticket> {
        let mut mac = State::default();
        let (image, label): (Arc<dyn Source>, String) = match (external, logical) {
            (Some(e), None) if matches!(mode, Mode::Apple | Mode::Imaging) => {
                let b = Arc::new(e);
                mac.external = Some(b.clone());
                (b.clone(), b.label())
            }
            (None, Some(l)) if mode == Mode::Logical => {
                let b = Arc::new(l);
                mac.logical = Some(b.clone());
                (b, crate::language::logical_source().into())
            }
            _ => return Err("invalid_scope"),
        };
        let job = Job {
            history: None,
            mac,
            image,
            id: uuid::Uuid::new_v4().to_string(),
            mode,
            decoder: None,
            image_stamp: None,
            path: Default::default(),
            choices: OnceLock::new(),
            scope: OnceLock::new(),
            results: Mutex::new(None),
            stopped: false.into(),
            started: false.into(),
            progress: 0.into(),
        };
        let ticket = Ticket {
            id: job.id.clone(),
            length: job.len().to_string(),
            source_label: label,
        };
        if let Some(old) = self.0.lock().map_err(|_| "busy")?.replace(Arc::new(job)) {
            old.stopped.store(true, Ordering::Release)
        }
        Ok(ticket)
    }
    pub fn mac_reselect(&self, id: &str) -> Result<String> {
        let mut guard = self.0.lock().map_err(|_| "busy")?;
        let old = guard
            .as_ref()
            .filter(|j| j.id == id)
            .ok_or("stale_handle")?;
        old.confirm_source()?;
        let catalog = old.mac.catalog.get().ok_or("invalid_scope")?.clone();
        let mac = State {
            external: old.mac.external.clone(),
            catalog: OnceLock::from(catalog),
            metadata: OnceLock::from(old.mac.metadata.get().copied().unwrap_or(0)),
            ..Default::default()
        };
        let id = uuid::Uuid::new_v4().to_string();
        let next = Job {
            history: None,
            mac,
            id: id.clone(),
            mode: old.mode,
            image: old.image.clone(),
            image_stamp: old.image_stamp,
            path: old.path.clone(),
            choices: OnceLock::new(),
            scope: OnceLock::new(),
            decoder: None,
            results: Mutex::new(None),
            stopped: false.into(),
            started: false.into(),
            progress: 0.into(),
        };
        old.stopped.store(true, Ordering::Release);
        *guard = Some(Arc::new(next));
        Ok(id)
    }
}
impl Job {
    pub fn imaging_id(&self) -> Result<String> {
        let b = self
            .mac
            .external
            .as_ref()
            .filter(|_| self.mode == Mode::Imaging)
            .ok_or("invalid_mode")?;
        if self.started.swap(true, Ordering::AcqRel) {
            return Err("already_started");
        }
        b.confirm()?;
        Ok(b.stamp[..32].to_owned())
    }
    pub(super) fn confirm_mac(&self) -> Result<()> {
        if let Some(b) = &self.mac.external {
            b.confirm()?
        }
        if let Some(b) = &self.mac.logical {
            b.confirm()?
        }
        if let Some(i) = self.mac.selected.get() {
            let c = self.mac.catalog.get().ok_or("invalid_scope")?;
            c.views[*i].verify(self).map_err(|_| "source_changed")?
        }
        Ok(())
    }
    pub fn mac_record(&self, id: u64) -> Option<Value> {
        let v = self
            .mac
            .catalog
            .get()?
            .views
            .get(*self.mac.selected.get()?)?;
        let &(created, modified) = self.mac.dates.get()?.get(&id)?;
        Some(
            json!({"format":v.format,"view":v.kind,"xid":v.xid,"record":id.to_string(),
           "created_unix_ns":(created!=0).then(||created.to_string()),"modified_unix_ns":(modified!=0).then(||modified.to_string()),
           "extended_attributes":"not_restored","resource_forks":"separate_if_available"}),
        )
    }
    pub fn mac_modified(&self, id: u64) -> Option<std::time::SystemTime> {
        let &(_, t) = self.mac.dates.get()?.get(&id)?;
        if t == 0 {
            return None;
        }
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_nanos(t))
    }
    pub fn mac_class(&self) -> Option<&'static str> {
        self.mac.class.get().copied()
    }
    pub fn mac_views(&self) -> Result<Value> {
        if !matches!(self.mode, Mode::Apple | Mode::Research) {
            return Err("invalid_mode");
        }
        self.confirm_source()?;
        let b = self.mac.external.as_deref();
        let c = parser::Catalog::open(
            self,
            b.map_or(&[], |v| v.regions.as_slice()),
            b.and_then(External::volume),
            self.mode == Mode::Research,
        )
        .map_err(|_| "mac_unsupported")?;
        self.confirm_source()?;
        let _ = self.mac.metadata.set(self.progress.load(Ordering::Relaxed));
        let pinned = b.is_some_and(External::pinned);
        let mut views = vec![];
        for (i, v) in c.views.iter().enumerate() {
            if b.is_some_and(External::startup) && !matches!(v.kind, "snapshot" | "residual") {
                continue;
            }
            let allowed = b.and_then(|b| b.scope(&c, i));
            if pinned && allowed.is_none() {
                continue;
            }
            let folders: Vec<_> = v
                .folders
                .iter()
                .enumerate()
                .filter(|(j, _)| !pinned || Some(*j) == allowed)
                .map(|(j, d)| json!({"index":j,"path":d.path}))
                .collect();
            views.push(json!({"index":i,"volume":v.volume,"name":v.name,"xid":v.xid,"format":v.format,
          "offset":v.offset,"kind":v.kind,"risks":v.risks,"folders":folders,"withheld":v.withheld,"shared":v.shared,"limited":v.limited}));
        }
        if b.is_some_and(External::startup) && views.is_empty() {
            return Err("startup_no_records");
        }
        if pinned && views.is_empty() {
            return Err("directory_changed");
        }
        let result = json!({"views":views,"pinned":pinned,"skipped":c.skipped});
        self.mac
            .catalog
            .set(Arc::new(c))
            .map_err(|_| "already_started")?;
        Ok(result)
    }
    pub fn mac_scan(
        &self,
        view: Option<usize>,
        folder: Option<usize>,
        recursive: bool,
        formatted: bool,
    ) -> Result<Value> {
        if self.started.swap(true, Ordering::AcqRel) {
            return Err("already_started");
        }
        self.confirm_source()?;
        let mut skipped = 0;
        let (found, key, class) = match self.mode {
            Mode::Logical if view.is_none() && folder.is_none() && !formatted => {
                let l = self.mac.logical.as_ref().ok_or("invalid_mode")?;
                let (entries, n) = l.entries(recursive);
                self.scope
                    .set((0, "logical".into(), recursive))
                    .map_err(|_| "invalid_scope")?;
                (
                    vec![parser::logical(self, entries, n).map_err(|_| "read_error")?],
                    l.stamp.clone(),
                    "mac_logical",
                )
            }
            Mode::Anonymous if view.is_none() && folder.is_none() && !formatted => (
                vec![parser::anonymous(self).map_err(|_| "mac_unsupported")?],
                "anonymous".into(),
                "mac_research",
            ),
            Mode::Apple | Mode::Research => {
                let c = self.mac.catalog.get().ok_or("invalid_scope")?;
                let i = view.ok_or("invalid_scope")?;
                let v = c.views.get(i).ok_or("invalid_scope")?;
                let b = self.mac.external.as_deref();
                if b.is_some_and(External::startup) && !matches!(v.kind, "snapshot" | "residual") {
                    return Err("invalid_scope");
                }
                if let Some(b) = b.filter(|b| b.pinned()) {
                    if folder.is_none() || b.scope(c, i) != folder {
                        return Err("invalid_scope");
                    }
                }
                if formatted && (folder.is_some() || v.format != "NTFS") {
                    return Err("invalid_scope");
                }
                let mut key = format!(
                    "{}:{}:{formatted}",
                    b.map(|b| b.stamp.as_str()).unwrap_or("image"),
                    v.identity()
                );
                if let Some(index) = folder {
                    let dir = v.folders.get(index).ok_or("invalid_scope")?;
                    key.push_str(&format!(":{}", dir.born));
                    self.scope
                        .set((dir.id, dir.path.clone(), recursive))
                        .map_err(|_| "invalid_scope")?;
                }
                self.mac.dates.set(v.dates()).map_err(|_| "invalid_scope")?;
                self.mac.selected.set(i).map_err(|_| "invalid_scope")?;
                skipped = c.skipped.len();
                let class = if self.mode == Mode::Research {
                    "mac_research"
                } else if formatted {
                    "mac_ntfs_formatted"
                } else {
                    match (v.format, v.kind) {
                        ("APFS", "snapshot") => "mac_apfs_snapshot",
                        ("APFS", "residual") => "mac_apfs_residual",
                        ("NTFS", _) => "mac_ntfs_deleted",
                        ("FAT32", _) => "mac_fat32",
                        ("exFAT", _) => "mac_exfat",
                        ("HFS+" | "HFSX", "deleted") => "mac_hfs_deleted",
                        _ => "mac_existing",
                    }
                };
                let list = if formatted {
                    c.scan_formatted(self, i)
                } else {
                    v.scan(self, folder, recursive).map(|l| vec![l])
                }
                .map_err(|_| "mac_unsupported")?;
                (list, key, class)
            }
            _ => return Err("invalid_mode"),
        };
        self.confirm_source()?;
        self.mac.key.set(key).map_err(|_| "invalid_scope")?;
        self.mac.class.set(class).map_err(|_| "invalid_scope")?;
        let mut result = json!({"kind":"search","layouts":found,"skipped_partitions":skipped,"export_enabled":true,"metadata_read":self.mac.metadata.get()});
        if self.mac.dates.get().is_some_and(|v| !v.is_empty()) {
            for (j, layout) in found.iter().enumerate() {
                for (i, file) in layout.candidates.iter().enumerate() {
                    if let Some(info) = self.mac_record(file.record_id) {
                        result["layouts"][j]["candidates"][i]["apple"] = info
                    }
                }
            }
        }
        *self.results.lock().map_err(|_| "busy")? = Some(Arc::new(found));
        Ok(result)
    }
}
