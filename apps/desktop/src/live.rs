//! The renderer receives opaque, single-use choices. A raw path, disk number
//! or partition offset supplied by the renderer is never a valid input.
use diskotter_winread::{disk_number, folder, inventory, Disk, Result, CHANGED, DENIED};
pub use diskotter_winread::{serve, Reader, FLAG};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, OnceLock},
};
#[derive(Serialize)]
pub struct Choice {
    id: String,
    label: String,
    startup: bool,
}
static CHOICES: OnceLock<Mutex<HashMap<String, Disk>>> = OnceLock::new();
fn choices() -> &'static Mutex<HashMap<String, Disk>> {
    CHOICES.get_or_init(Default::default)
}

fn allowed(d: &Disk) -> bool {
    let c = crate::session::settings();
    !c.disabled_buses
        .iter()
        .any(|v| v.eq_ignore_ascii_case(&d.bus))
        && !c
            .disabled_models
            .iter()
            .any(|v| v.eq_ignore_ascii_case(d.model.trim()))
}
pub fn list(imaging: bool) -> Result<Vec<Choice>> {
    let mut cache = HashMap::new();
    let mut rows = Vec::new();
    let mut push = |disk: Disk, label: String| {
        let id = uuid::Uuid::new_v4().to_string();
        let startup = disk.startup;
        cache.insert(id.clone(), disk);
        rows.push(Choice { id, label, startup });
    };
    for d in inventory()?.into_iter().filter(allowed) {
        let ntfs = d
            .partitions
            .iter()
            .filter(|p| p.fs.eq_ignore_ascii_case("NTFS"))
            .count();
        let name = format!(
            "Disk {} · {} · {} · {:.1} GiB",
            d.number,
            d.model,
            d.bus,
            d.bytes as f64 / 1073741824.0
        );
        if imaging {
            if let Ok(full) = d.imaging() {
                push(full, format!("{name} · Full disk image"))
            }
            continue;
        }
        if ntfs > 0 && !d.startup {
            push(d.ntfs()?, format!("{name} · All {ntfs} NTFS partitions"));
        }
        for p in d
            .partitions
            .iter()
            .filter(|p| p.fs.eq_ignore_ascii_case("NTFS"))
        {
            let letter = if p.letter.is_empty() {
                String::new()
            } else {
                format!("{}: · ", p.letter)
            };
            push(
                d.select(Some(p.number))?,
                format!(
                    "{}Disk {} / Partition {} · {letter}{} · {:.1} GiB",
                    if d.startup { "System disk · " } else { "" },
                    d.number,
                    p.number,
                    p.fs,
                    p.bytes as f64 / 1073741824.0
                ),
            );
        }
    }
    *choices().lock().map_err(|_| "busy")? = cache;
    Ok(rows)
}
#[derive(Clone)]
pub struct Binding {
    pub disk: Disk,
    pub scope: Option<(char, String, u64)>,
}
impl Binding {
    pub fn label(&self) -> String {
        let number = self.disk.number;
        if self.disk.whole() {
            return format!("Disk {number} · Full device");
        }
        let parts = self
            .disk
            .partitions
            .iter()
            .map(|p| {
                let letter = if p.letter.is_empty() {
                    String::new()
                } else {
                    format!(" ({}:)", p.letter)
                };
                format!("Partition {}{letter}", p.number)
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("Disk {number} · {parts}")
    }
    pub fn selected(id: &str) -> Result<Self> {
        let mut cache = choices().lock().map_err(|_| "busy")?;
        let disk = cache.remove(id).ok_or(CHANGED)?;
        cache.clear();
        Ok(Self { disk, scope: None })
    }
    pub fn directory(path: &Path) -> Result<Self> {
        let scope = folder(path)?;
        if scope.1.is_empty() {
            return Err("select_subfolder");
        }
        let number = disk_number(path)?;
        let d = inventory()?
            .into_iter()
            .find(|d| d.number == number)
            .ok_or(DENIED)?;
        if !allowed(&d) {
            return Err("device_disabled");
        }
        let p = d
            .partitions
            .iter()
            .find(|p| p.letter == scope.0.to_string() && p.fs.eq_ignore_ascii_case("NTFS"))
            .ok_or(DENIED)?;
        Ok(Self {
            disk: d.select(Some(p.number))?,
            scope: Some(scope),
        })
    }
    pub fn confirm(&self, path: &Path) -> Result<()> {
        let d = &self.disk;
        if let Some(scope) = &self.scope {
            if &folder(path)? != scope || disk_number(path)? != d.number {
                return Err("directory_changed");
            }
        }
        let now = inventory()?
            .into_iter()
            .find(|m| m.number == d.number)
            .ok_or(CHANGED)?;
        let now = if d.whole() {
            now.imaging()?
        } else {
            now.ntfs()?
                .select((d.partitions.len() == 1).then_some(d.partitions[0].number))?
        };
        if !allowed(&now) || &now != d {
            return Err(CHANGED);
        }
        Ok(())
    }
}
