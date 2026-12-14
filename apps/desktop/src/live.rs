//! Internal, Windows-only reader for an explicitly allowlisted non-system test
//! volume. It inherits the caller's rights and has no elevation or write action.
use diskotter_source::{ReadError, Source, MAX_WINDOW};
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    os::windows::{
        fs::{FileExt, MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Component, Path, Prefix},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Mutex,
};
use uuid::Uuid;
type Result<T> = std::result::Result<T, &'static str>;
const DENIED: &str = "volume_unavailable";
const NO_WINDOW: u32 = 0x08000000;
const REPARSE: u32 = 0x400;
const SECTOR: u64 = 4096;
pub const FLAG: &str = "--diskotter-volume-reader";

pub fn enabled() -> bool {
    allowed().is_ok()
}
fn allowed() -> Result<Uuid> {
    let value = std::env::var("DISKOTTER_TEST_VOLUME_ID").map_err(|_| DENIED)?;
    Uuid::parse_str(&value)
        .ok()
        .filter(|id| !id.is_nil())
        .ok_or(DENIED)
}
fn system(name: &str) -> Result<Command> {
    let root = std::env::var_os("SystemRoot").ok_or(DENIED)?;
    let mut cmd = Command::new(Path::new(&root).join("System32").join(name));
    cmd.stdin(Stdio::null()).creation_flags(NO_WINDOW);
    Ok(cmd)
}
#[derive(serde::Deserialize, PartialEq)]
struct VolumeInfo {
    path: String,
    disk: u32,
    bytes: u64,
}
fn info(letter: u8) -> Result<VolumeInfo> {
    let allow = allowed()?;
    if !letter.is_ascii_uppercase() {
        return Err(DENIED);
    }
    // The only interpolated value is one uppercase ASCII letter. Folder paths
    // never enter the script. Reject dynamic, system and virtual disks.
    let query=r#"
$ErrorActionPreference='Stop'
$drive='@'
$p=@(Get-Partition -DriveLetter $drive)
$v=@(Get-Volume -DriveLetter $drive)
if($p.Count -ne 1 -or $v.Count -ne 1){exit 2}
$d=@($p[0] | Get-Disk)
if($d.Count -ne 1 -or $d[0].IsSystem -or $d[0].IsBoot -or $p[0].IsSystem -or $p[0].IsBoot){exit 2}
if($d[0].BusType -notin @('USB','SATA','ATA','NVMe','SD','MMC','SAS')){exit 2}
if($v[0].FileSystem -ne 'NTFS' -or $v[0].HealthStatus -ne 'Healthy'){exit 2}
if($d[0].LogicalSectorSize -notin @(512,4096) -or $d[0].PhysicalSectorSize -notin @(512,4096)){exit 2}
if($p[0].AccessPaths -notcontains $v[0].Path){exit 2}
[pscustomobject]@{path=$v[0].Path;disk=$d[0].Number;bytes=$p[0].Size} | ConvertTo-Json -Compress
"#.replace("'@'",&format!("'{}'",letter as char));
    let out = system(r"WindowsPowerShell\v1.0\powershell.exe")?
        .args(["-NoProfile", "-NonInteractive", "-Command", &query])
        .output()
        .map_err(|_| DENIED)?;
    if !out.status.success() {
        return Err(DENIED);
    }
    let v: VolumeInfo = serde_json::from_slice(&out.stdout).map_err(|_| DENIED)?;
    if !v
        .path
        .eq_ignore_ascii_case(&format!("\\\\?\\Volume{{{allow}}}\\"))
        || v.bytes < SECTOR
        || v.bytes % SECTOR != 0
    {
        return Err(DENIED);
    }
    Ok(v)
}

pub fn folder(path: &Path) -> Result<(u8, String, u64)> {
    if !path.is_absolute() || !path.is_dir() {
        return Err(DENIED);
    }
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(DENIED);
    };
    let drive = match prefix.kind() {
        Prefix::Disk(c) | Prefix::VerbatimDisk(c) if c.is_ascii_alphabetic() => {
            c.to_ascii_uppercase()
        }
        _ => return Err(DENIED),
    };
    if parts.next() != Some(Component::RootDir) {
        return Err(DENIED);
    }
    let mut names = Vec::new();
    for part in parts {
        let Component::Normal(component) = part else {
            return Err(DENIED);
        };
        let name = component.to_str().ok_or(DENIED)?;
        if name.contains(':') || name.starts_with('$') {
            return Err(DENIED);
        }
        names.push(name);
    }
    if names.is_empty() {
        return Err(DENIED);
    }
    for part in path.ancestors() {
        if part
            .symlink_metadata()
            .map_err(|_| DENIED)?
            .file_attributes()
            & REPARSE
            != 0
        {
            return Err(DENIED);
        }
    }
    let out = system("fsutil.exe")?
        .args(["file", "queryfileid"])
        .arg(path)
        .output()
        .map_err(|_| DENIED)?;
    if !out.status.success() {
        return Err(DENIED);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let digits = text
        .split_whitespace()
        .find_map(|p| p.strip_prefix("0x"))
        .ok_or(DENIED)?;
    let reference = u64::from_str_radix(digits, 16).map_err(|_| DENIED)?;
    if reference >> 48 == 0 {
        return Err(DENIED);
    }
    Ok((drive, names.join("/"), reference))
}

// No commands or paths are accepted over the pipe. The child opens one volume
// by its validated GUID, never by a drive letter or PhysicalDrive number.
pub fn serve() -> std::result::Result<(), ()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut selector = [0; 1];
    input.read_exact(&mut selector).map_err(|_| ())?;
    let v = info(selector[0]).map_err(|_| ())?;
    let device = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(v.path.trim_end_matches('\\'))
        .map_err(|_| ())?;
    if info(selector[0]).map_err(|_| ())? != v {
        return Err(());
    }
    output
        .write_all(&v.bytes.to_le_bytes())
        .and_then(|_| output.write_all(&v.disk.to_le_bytes()))
        .and_then(|_| output.flush())
        .map_err(|_| ())?;
    let mut area = vec![0u8; MAX_WINDOW + 8192];
    let shift = (4096 - (area.as_ptr() as usize % 4096)) % 4096;
    let mut packet = [0u8; 12];
    while input.read_exact(&mut packet).is_ok() {
        let pos = u64::from_le_bytes(packet[..8].try_into().unwrap());
        let count = u32::from_le_bytes(packet[8..].try_into().unwrap()) as usize;
        let last = pos.checked_add(count as u64).ok_or(())?;
        if count == 0 || count > MAX_WINDOW || last > v.bytes {
            return Err(());
        }
        let start = pos / SECTOR * SECTOR;
        let pad = (pos - start) as usize;
        let aligned = (pad + count).div_ceil(4096) * 4096;
        let window = &mut area[shift..shift + aligned];
        if device.seek_read(window, start).map_err(|_| ())? != aligned {
            return Err(());
        }
        output
            .write_all(&window[pad..pad + count])
            .and_then(|_| output.flush())
            .map_err(|_| ())?;
    }
    Ok(())
}
struct Pipe {
    child: Child,
    tx: ChildStdin,
    rx: ChildStdout,
}
impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub struct Reader {
    pipe: Mutex<Pipe>,
    bytes: u64,
    pub disk: u32,
}
impl Reader {
    pub fn open(letter: u8) -> Result<Self> {
        allowed()?;
        let mut child = Command::new(std::env::current_exe().map_err(|_| DENIED)?)
            .arg(FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()
            .map_err(|_| DENIED)?;
        let mut pipe = Pipe {
            tx: child.stdin.take().ok_or(DENIED)?,
            rx: child.stdout.take().ok_or(DENIED)?,
            child,
        };
        pipe.tx.write_all(&[letter]).map_err(|_| DENIED)?;
        let mut response = [0u8; 12];
        pipe.rx.read_exact(&mut response).map_err(|_| DENIED)?;
        let bytes = u64::from_le_bytes(response[..8].try_into().unwrap());
        let disk = u32::from_le_bytes(response[8..].try_into().unwrap());
        let reader = Self {
            bytes,
            disk,
            pipe: Mutex::new(pipe),
        };
        let header = reader.read(0, 512).map_err(|_| DENIED)?;
        if &header[3..11] != b"NTFS    " {
            return Err(DENIED);
        }
        Ok(reader)
    }
}
impl Source for Reader {
    fn len(&self) -> u64 {
        self.bytes
    }
    fn read(&self, o: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        if n > MAX_WINDOW || o.checked_add(n as u64).is_none_or(|x| x > self.bytes) {
            return Err(ReadError::Bounds);
        }
        if n == 0 {
            return Ok(vec![]);
        }
        let mut pipe = self.pipe.lock().map_err(|_| ReadError::InvalidSource)?;
        let mut data = vec![0; n];
        pipe.tx.write_all(&o.to_le_bytes())?;
        pipe.tx.write_all(&(n as u32).to_le_bytes())?;
        pipe.rx.read_exact(&mut data)?;
        Ok(data)
    }
}
pub fn confirm(path: &Path, reference: u64, disk: u32) -> Result<()> {
    let (letter, _, current) = folder(path)?;
    if reference != current || info(letter)?.disk != disk {
        return Err(DENIED);
    }
    Ok(())
}
