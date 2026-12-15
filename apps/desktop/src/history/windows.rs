use super::*;
use diskotter_winread as win;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

pub type Mount = ();
pub fn startup() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default())
        .parent()
        .unwrap_or(Path::new(""))
        .to_owned()
}
pub fn disk(path: &Path) -> Result<u32> {
    win::check_destination(path)
}
pub fn trash(home: PathBuf) -> Result<PathBuf> {
    let root = home.ancestors().last().ok_or("invalid_folder")?;
    Ok(root.join("$Recycle.Bin").join(win::user_sid()?))
}
pub fn ordinary(m: &fs::Metadata) -> bool {
    // Reparse points, offline data and recall-on-access cloud placeholders.
    m.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0
}
pub fn directory(path: &Path) -> Result<Identity> {
    let f = OpenOptions::new()
        .access_mode(0)
        .share_mode(7)
        .custom_flags(0x02000000 | 0x00200000)
        .open(path)
        .map_err(denied)?;
    if !f.metadata().map_err(denied)?.is_dir() {
        return Err("invalid_folder");
    }
    let (dev, id) = win::file_identity(&f)?;
    Ok(Identity(dev, id))
}
pub fn file(path: &Path) -> Result<(File, Identity)> {
    if !ordinary(&fs::symlink_metadata(path).map_err(denied)?) {
        return Err("history_denied");
    }
    let f = OpenOptions::new()
        .read(true)
        .share_mode(7)
        .custom_flags(0x00200000)
        .open(path)
        .map_err(denied)?;
    let (dev, id) = win::file_identity(&f)?;
    Ok((f, Identity(dev, id)))
}
pub fn trash_name(path: &Path, m: &fs::Metadata) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?.strip_prefix("$R")?;
    let info = path.with_file_name(format!("$I{name}"));
    let meta = info.symlink_metadata().ok()?;
    if !ordinary(&meta) || !meta.is_file() || meta.len() > 65564 {
        return None;
    }
    let mut data = Vec::new();
    file(&info)
        .ok()?
        .0
        .take(65565)
        .read_to_end(&mut data)
        .ok()?;
    let size = if m.is_dir() {
        u64::from_le_bytes(data.get(8..16)?.try_into().ok()?)
    } else {
        m.len()
    };
    recovery::recycle_path(&data, size).ok().map(PathBuf::from)
}
pub fn versions(path: &Path) -> Result<Vec<(String, String)>> {
    let (drive, _, _) = win::folder(path)?;
    Ok(win::previous_versions(drive)?
        .into_iter()
        .map(|(n, date)| (n.to_string(), date))
        .collect())
}
pub fn version(live: &Path, token: &str) -> Result<(PathBuf, Option<Mount>)> {
    if !versions(live)?.iter().any(|(id, _)| id == token) {
        return Err("history_missing");
    }
    let (_, rel, file_id) = win::folder(live)?;
    let n: u32 = token.parse().map_err(|_| "history_missing")?;
    let mut p = PathBuf::from(format!(
        r"\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopy{n}\"
    ));
    for part in Path::new(&rel).components() {
        let Component::Normal(part) = part else {
            return Err("invalid_scope");
        };
        p.push(part);
        directory(&p)?;
    }
    if directory(&p)?.1 != file_id {
        return Err("directory_changed");
    }
    Ok((p, None))
}
