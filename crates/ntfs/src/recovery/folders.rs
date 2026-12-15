//! Select an NTFS directory before reading or hashing candidate data.
use super::*;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Folder {
    pub path: String,
    #[serde(skip)]
    reference: u64,
}

impl Folder {
    /// Stable record plus sequence for a local selection fingerprint.
    pub fn reference(&self) -> u64 {
        self.reference
    }
    /// Validate the exact same NTFS record, sequence and relative path as the OS picker.
    pub fn identifies(&self, path: &str, reference: u64) -> bool {
        self.reference == reference && self.path == path
    }
}

#[derive(Clone, Copy)]
pub(super) struct Scope<'a> {
    pub folder: &'a Folder,
    pub recursive: bool,
}

// Keep this work separate from the list produced by the normal all-deleted search.
// A verified path requires every ancestor to have the expected record sequence.
fn folder(all: &Records, id: u64) -> Option<Folder> {
    let item = all.get(&id)?;
    if !item.dir || item.deleted || item.base != 0 || item.reparse || item.seq == 0 {
        return None;
    }
    let relative = path(all, id).ok()?;
    if relative.is_empty()
        || relative.len() > 4096
        || relative
            .split('/')
            .any(|p| p.starts_with('$') || p.contains(':') || p.chars().any(char::is_control))
    {
        return None;
    }
    Some(Folder {
        path: relative,
        reference: id | (item.seq << 48),
    })
}

// A native picker supplies the full file reference. Do not materialize
// an 8 MiB directory list just to identify one entry on a large C: volume.
pub(super) fn selected(all: &Records, path: &str, reference: u64) -> Option<Folder> {
    let selected = folder(all, reference & MASK).filter(|f| f.identifies(path, reference))?;
    // Verify uniqueness only along this path, including for recycled path hints.
    let mut counts = HashMap::new();
    let mut ancestor = path;
    loop {
        counts.insert(ancestor.to_lowercase(), 0usize);
        match ancestor.rsplit_once('/') {
            Some((parent, _)) => ancestor = parent,
            None => break,
        }
    }
    for &id in all.keys().filter(|&&id| id >= 16) {
        if let Some(d) = folder(all, id) {
            if let Some(count) = counts.get_mut(&d.path.to_lowercase()) {
                *count += 1;
            }
        }
    }
    unique(&counts, path).then_some(selected)
}

pub(super) fn available(all: &Records) -> Result<Vec<Folder>> {
    let mut list = vec![];
    let mut names = HashMap::new();
    let mut budget = 8usize << 20;
    for &id in all.keys().filter(|&&id| id >= 16) {
        if let Some(dir) = folder(all, id) {
            budget = budget.checked_sub(dir.path.len()).ok_or(Limit)?;
            *names.entry(dir.path.to_lowercase()).or_insert(0usize) += 1;
            list.push(dir);
        }
    }
    // An ambiguous directory or ancestor never expands the requested search.
    list.retain(|d| unique(&names, &d.path));
    list.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(list)
}
fn unique(names: &HashMap<String, usize>, s: &str) -> bool {
    let mut p = s;
    loop {
        if names.get(&p.to_lowercase()) != Some(&1) {
            return false;
        }
        match p.rsplit_once('/') {
            Some((parent, _)) => p = parent,
            None => return true,
        }
    }
}
pub fn folders(source: &dyn Source) -> Result<Vec<Folder>> {
    let v = Volume::locate(source)?;
    available(&records(v)?)
}

impl Scope<'_> {
    // The caller already checked the complete chain with path(). Compare real
    // parent references as well, so sibling names and recreated directories differ.
    pub(super) fn contains(&self, all: &Records, parent: u64, full: &str, recycled: bool) -> bool {
        let Some((dir, _)) = full.rsplit_once('/') else {
            return false;
        };
        let target = &self.folder.path;
        let exact = dir == target;
        if !(exact
            || self.recursive
                && dir
                    .strip_prefix(target)
                    .is_some_and(|tail| tail.starts_with('/')))
        {
            return false;
        }
        // A paired $I path describes its original location. Its physical parent
        // now names the recycle directory and cannot be followed as ancestry.
        if recycled {
            return true;
        }
        let mut link = parent;
        for _ in 0..128 {
            if link == self.folder.reference {
                return true;
            }
            if !self.recursive || link & MASK == 5 {
                return false;
            }
            let Some(node) = all.get(&(link & MASK)) else {
                return false;
            };
            if node.seq != link >> 48 || !node.dir || node.deleted || node.reparse {
                return false;
            }
            let Some((next, _)) = &node.name else {
                return false;
            };
            link = *next;
        }
        false
    }
}

/// The caller passes a directory returned by folders() on the same job.
/// Re-resolve the directory immediately before scanning to reject stale choices.
pub fn deleted_in(source: &dyn Source, dir: &Folder, recursive: bool) -> Result<Layout> {
    in_volume(Volume::locate(source)?, dir, recursive)
}
pub(super) fn in_volume(v: Volume, dir: &Folder, recursive: bool) -> Result<Layout> {
    let all = records(v)?;
    if selected(&all, &dir.path, dir.reference()).is_none() {
        return Err(Bad);
    }
    let used = Occupied::new(v, &all)?;
    let mut budget = MAX_HASH;
    build(
        v,
        &all,
        &used,
        false,
        &mut budget,
        Some(Scope {
            folder: dir,
            recursive,
        }),
    )
}
