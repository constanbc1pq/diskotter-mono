//! Read-only Mac volume catalog. Select a view and a directory identity
//! before reading user streams. No path obtained from disk is ever opened.
use super::*;
use std::collections::{BTreeSet, HashMap};
use unicode_normalization::UnicodeNormalization;
mod apfs;
mod hfs;
mod partitions;

#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub start: u64,
    pub bytes: u64,
}
impl Region {
    fn abs(self, offset: u64, n: u64) -> Result<u64> {
        if offset.checked_add(n).ok_or(Bad)? > self.bytes {
            return Err(Bad);
        }
        self.start.checked_add(offset).ok_or(Bad)
    }
    fn read(self, src: &dyn Source, offset: u64, n: usize) -> Result<Vec<u8>> {
        Ok(src.read(self.abs(offset, n as u64)?, n)?)
    }
}
#[derive(Clone, Serialize, Debug)]
pub struct Directory {
    pub path: String,
    #[serde(skip)]
    pub id: u64,
    #[serde(skip)]
    pub born: u64,
}
#[derive(Serialize)]
pub struct View {
    pub format: &'static str,
    pub volume: String,
    pub uuid: String,
    pub xid: String,
    pub kind: &'static str,
    pub name: String,
    pub case_sensitive: bool,
    pub folders: Vec<Directory>,
    pub withheld: usize,
    pub limited: bool,
    pub shared: usize,
    pub offset: String,
    pub risks: BTreeMap<&'static str, usize>,
    #[serde(skip)]
    region: Region,
    #[serde(skip)]
    block: u64,
    #[serde(skip)]
    records: Vec<Item>,
    #[serde(skip)]
    parents: BTreeMap<u64, u64>,
    #[serde(skip)]
    anchors: Vec<(u64, usize, [u8; 32])>,
}
struct Item {
    id: u64,
    parent: u64,
    created: u64,
    modified: u64,
    path: String,
    parts: Vec<Run>,
    origin: &'static str,
}
#[derive(Serialize, Default)]
pub struct Catalog {
    pub views: Vec<View>,
    pub skipped: Vec<String>,
}
fn normalized(path: &str, sensitive: bool) -> String {
    let name: String = path.nfd().collect();
    if sensitive {
        name
    } else {
        name.to_lowercase()
    }
}
fn valid(s: &str) -> bool {
    !s.is_empty()
        && !matches!(s, "." | "..")
        && !s.contains(['/', '\0'])
        && !s.chars().any(char::is_control)
}
fn path_of(mut id: u64, tree: &BTreeMap<u64, (u64, String)>) -> Option<String> {
    let mut steps = vec![];
    let mut bytes = 0;
    while id != 2 {
        let (pid, name) = tree.get(&id)?;
        bytes += name.len() + 1;
        if steps.len() >= 128 || bytes > 4096 || !valid(name) {
            return None;
        }
        steps.push(name.as_str());
        id = *pid
    }
    steps.reverse();
    Some(steps.join("/"))
}
impl View {
    fn new(region: Region, format: &'static str, kind: &'static str, block: u64) -> Self {
        Self {
            region,
            format,
            kind,
            block,
            volume: format.to_owned(),
            name: String::new(),
            uuid: String::new(),
            xid: "0".into(),
            case_sensitive: true,
            folders: vec![],
            withheld: 0,
            limited: false,
            records: vec![],
            parents: BTreeMap::new(),
            anchors: vec![],
            risks: BTreeMap::new(),
            shared: 0,
            offset: region.start.to_string(),
        }
    }
    fn risk(&mut self, reason: &'static str) {
        *self.risks.entry(reason).or_default() += 1;
        self.withheld += 1
    }
    fn bind(&mut self, offset: u64, b: &[u8]) {
        self.anchors
            .push((offset, b.len(), Sha256::digest(b).into()))
    }
    pub fn verify(&self, src: &dyn Source) -> Result<()> {
        for (off, len, expected) in &self.anchors {
            let raw = self.region.read(src, *off, *len)?;
            if <[u8; 32]>::from(Sha256::digest(raw)) != *expected {
                return Err(Bad);
            }
        }
        Ok(())
    }
    pub fn identity(&self) -> String {
        let mut h = Sha256::new();
        for (offset, len, hash) in &self.anchors {
            h.update((*len as u64).to_le_bytes());
            h.update(offset.to_le_bytes());
            h.update(hash)
        }
        format!(
            "{}:{}:{}:{}:{}:{:x}",
            self.offset,
            self.format,
            self.uuid,
            self.kind,
            self.xid,
            h.finalize()
        )
    }
    /// Original object ID and dates are recorded separately from the
    /// restored file's operating-system metadata. HFS counts seconds since 1904.
    pub fn dates(&self) -> HashMap<u64, (u64, u64)> {
        let unix = |t: u64| {
            if self.format == "APFS" {
                t
            } else {
                t.saturating_sub(2_082_844_800)
                    .saturating_mul(1_000_000_000)
            }
        };
        self.records
            .iter()
            .map(|r| (r.id, (unix(r.created), unix(r.modified))))
            .collect()
    }
    pub fn matching_folder(&self, path: &str, inode: Option<u64>) -> Option<usize> {
        let key = normalized(path, self.case_sensitive);
        let mut hit = self
            .folders
            .iter()
            .enumerate()
            .filter(|(_, d)| normalized(&d.path, self.case_sensitive) == key);
        let (i, d) = hit.next()?;
        (hit.next().is_none() && inode.is_none_or(|id| id == d.id)).then_some(i)
    }
    pub fn scan(&self, src: &dyn Source, folder: Option<usize>, recursive: bool) -> Result<Layout> {
        self.verify(src)?;
        let scope = folder.map(|i| self.folders.get(i).ok_or(Bad)).transpose()?;
        if self.format == "NTFS" {
            let p = Partition::open(src, self.region.start, self.region.bytes)?;
            if self.kind == "format" {
                if scope.is_some() {
                    return Err(Bad);
                }
                return p
                    .formatted()?
                    .into_iter()
                    .find(|l| l.table_offset == self.xid)
                    .ok_or(Bad);
            }
            return if let Some(s) = scope {
                let dir = p
                    .folders()?
                    .into_iter()
                    .find(|f| f.identifies(&s.path, s.id))
                    .ok_or(Bad)?;
                p.deleted_in(&dir, recursive)
            } else {
                p.deleted()
            };
        }
        if matches!(self.format, "FAT32" | "exFAT") {
            return card::slice_scan(
                src,
                self.region.start,
                self.region.bytes,
                scope.map(|d| (d.id, d.path.as_str(), recursive)),
            );
        }
        let mut output = Layout {
            volume_offset: self.offset.clone(),
            limited: self.limited,
            table_offset: self.xid.clone(),
            cluster_bytes: self.block,
            excluded: vec![],
            candidates: vec![],
            withheld: self.withheld,
        };
        let mut remaining = MAX_HASH;
        for item in &self.records {
            if let Some(dir) = scope {
                // Resolve the complete chain in this transaction by object ID.
                let mut id = item.parent;
                if recursive {
                    for _ in 0..128 {
                        if id == dir.id || id == 2 {
                            break;
                        }
                        let Some(next) = self.parents.get(&id) else {
                            break;
                        };
                        id = *next;
                    }
                }
                if id != dir.id {
                    continue;
                }
            }
            if output.candidates.len() >= 20000 {
                output.limited = true;
                break;
            }
            let size = item
                .parts
                .iter()
                .try_fold(0u64, |n, r| n.checked_add(r.len).ok_or(Bad))?;
            if size == 0 {
                output.withheld += 1;
                continue;
            }
            if size > remaining {
                output.limited = true;
                continue;
            }
            remaining -= size;
            let mut sha = Sha256::new();
            let mut nonzero = false;
            for run in &item.parts {
                let mut pos = 0;
                while pos < run.len {
                    let n = (run.len - pos).min(MAX_WINDOW as u64) as usize;
                    let data = src.read(run.off.checked_add(pos).ok_or(Bad)?, n)?;
                    nonzero |= data.iter().any(|b| *b != 0);
                    sha.update(data);
                    pos += n as u64;
                }
            }
            if !nonzero && matches!(self.kind, "residual" | "erased" | "deleted") {
                output.withheld += 1;
                continue;
            }
            output.candidates.push(Candidate {
                profile: None,
                samples: None,
                record_id: item.id,
                name: item.path.rsplit('/').next().ok_or(Bad)?.to_owned(),
                path: Some(item.path.clone()),
                length: size.to_string(),
                sha256: format!("{:x}", sha.finalize()),
                origin: item.origin,
                data: Content::Ranges(
                    item.parts
                        .iter()
                        .map(|r| Run {
                            off: r.off,
                            len: r.len,
                        })
                        .collect(),
                ),
            });
        }
        self.verify(src)?;
        Ok(output)
    }
}
impl Catalog {
    pub fn open(
        src: &dyn Source,
        regions: &[Region],
        volume: Option<&str>,
        research: bool,
    ) -> Result<Self> {
        let mut out = Self::default();
        let slices = if research {
            if !regions.is_empty() || volume.is_some() {
                return Err(Unsupported);
            }
            partitions::research(src)?
        } else {
            let parts = if regions.is_empty() {
                partitions::discover(src)?
            } else {
                regions.to_vec()
            };
            parts.into_iter().map(|r| (r, 0)).collect()
        };
        if slices.len() > 128 {
            return Err(Limit);
        }
        for (slice, anchor) in slices {
            if slice.bytes < 2048 || slice.start.checked_add(slice.bytes).ok_or(Bad)? > src.len() {
                return Err(Bad);
            }
            let start = out.views.len();
            let header = slice.read(src, anchor, 2048)?;
            let result = if header.get(32..36) == Some(b"NXSB") {
                apfs::views(src, slice, volume, research, anchor, &mut out)
            } else if research || volume.is_some() {
                Err(Unsupported)
            } else if matches!(&header[1024..1026], b"H+" | b"HX") {
                hfs::views(src, slice, &mut out)
            } else {
                out.foreign(src, slice, &header)
            };
            match result {
                Err(Source(e)) => return Err(Source(e)),
                Err(e) => {
                    out.views.truncate(start);
                    out.skipped.push(format!("Offset {} · {e:?}", slice.start))
                }
                _ => {}
            }
            if out.views.len() > 128 {
                return Err(Limit);
            }
        }
        Ok(out)
    }
    fn foreign(&mut self, src: &dyn Source, slice: Region, b: &[u8]) -> Result<()> {
        let ntfs = &b[3..11] == b"NTFS    ";
        let mut v = View::new(
            slice,
            if ntfs {
                "NTFS"
            } else if &b[3..11] == b"EXFAT   " {
                "exFAT"
            } else {
                "FAT32"
            },
            "deleted",
            512,
        );
        v.bind(0, &b[..512]);
        if ntfs {
            let p = Partition::open(src, slice.start, slice.bytes)?;
            v.folders = p
                .folders()?
                .into_iter()
                .map(|f| Directory {
                    id: f.reference(),
                    path: f.path,
                    born: 0,
                })
                .collect();
        } else {
            v.folders = card::directory_list(src, slice.start, slice.bytes)?
                .into_iter()
                .map(|(id, path)| Directory { id, path, born: 0 })
                .collect();
        }
        self.views.push(v);
        Ok(())
    }
    pub fn scan_formatted(&self, src: &dyn Source, index: usize) -> Result<Vec<Layout>> {
        let v = self.views.get(index).ok_or(Bad)?;
        if v.format != "NTFS" {
            return Err(Unsupported);
        }
        v.verify(src)?;
        Partition::open(src, v.region.start, v.region.bytes)?.formatted()
    }
}

/// The caller maps only existing, explicitly selected plaintext files into this source.
pub fn logical(
    src: &dyn Source,
    entries: Vec<(String, u64, u64)>,
    skipped: usize,
) -> Result<Layout> {
    let mut v = View::new(
        Region {
            start: 0,
            bytes: src.len(),
        },
        "Logical",
        "copy",
        1,
    );
    v.withheld = skipped;
    for (i, (path, off, len)) in entries.into_iter().enumerate() {
        v.region.abs(off, len)?;
        if path.split('/').any(|s| !valid(s)) {
            v.risk("invalid_name");
            continue;
        }
        v.records.push(Item {
            id: i as u64,
            parent: 0,
            created: 0,
            modified: 0,
            path,
            parts: vec![Run { off, len }],
            origin: "authorized_plaintext_copy",
        })
    }
    v.scan(src, None, false)
}
pub fn anonymous(src: &dyn Source) -> Result<Layout> {
    let parts = partitions::discover(src)?;
    let [r] = parts.as_slice() else {
        return Err(Unsupported);
    };
    apfs::anonymous(src, *r)
}
