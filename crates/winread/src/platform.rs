use super::*;
use std::{
    fs::{File, OpenOptions},
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
        process::CommandExt,
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr,
};
use windows_sys::Win32::{
    Storage::FileSystem::*,
    System::{Ioctl::*, SystemInformation::GetSystemDirectoryW, IO::DeviceIoControl},
};

pub(crate) fn system() -> Result<PathBuf> {
    let mut name = [0u16; 1024];
    // SAFETY: writable UTF-16 buffer with capacity in characters.
    let n = unsafe { GetSystemDirectoryW(name.as_mut_ptr(), name.len() as u32) } as usize;
    if n == 0 || n >= name.len() {
        return Err(DENIED);
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&name[..n])))
}

pub fn inventory() -> Result<Vec<Disk>> {
    let system = system()?;
    let root = system.parent().ok_or(DENIED)?;
    let ps = system.join(r"WindowsPowerShell\v1.0");
    let script = include_str!("inventory.ps1");
    #[cfg(test)]
    let script = script
        .replace(
            "Get-Disk | Sort-Object Number",
            "Get-DiskImage -ImagePath $env:DISKOTTER_CI_SCRATCH | Get-Disk | Sort-Object Number",
        )
        .replace(
            "'USB','SATA','ATA','NVMe','SD','MMC','SAS'",
            "'File Backed Virtual'",
        )
        .replace("if (!$id) { continue }", "if (!$id) { $id='scratch' }");
    let output = std::process::Command::new(ps.join("powershell.exe"))
        .creation_flags(0x08000000)
        .current_dir(&system)
        .env("SystemRoot", root)
        .env("windir", root)
        .env("PSModulePath", ps.join("Modules"))
        .env(
            "PATH",
            std::env::join_paths([system.as_path(), root, ps.as_path()]).map_err(|_| DENIED)?,
        )
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ])
        .output()
        .map_err(|_| DENIED)?;
    if !output.status.success() || output.stdout.len() > 1024 * 1024 {
        return Err(DENIED);
    }
    let mut rows: Vec<Disk> = serde_json::from_slice(&output.stdout).map_err(|_| DENIED)?;
    if let Ok(allowed) = std::env::var("DISKOTTER_TEST_VOLUME_ID") {
        for d in &mut rows {
            d.partitions.retain(|p| {
                p.guid.eq_ignore_ascii_case(&allowed)
                    || p.guid
                        .get(11..47)
                        .is_some_and(|id| id.eq_ignore_ascii_case(&allowed))
            });
        }
    }
    rows.retain(|d| d.validate().is_ok());
    Ok(rows)
}

fn local(path: &Path) -> Result<char> {
    if !path.is_absolute() {
        return Err(DENIED);
    }
    let Some(Component::Prefix(p)) = path.components().next() else {
        return Err(DENIED);
    };
    let letter = match p.kind() {
        Prefix::Disk(x) | Prefix::VerbatimDisk(x) if x.is_ascii_alphabetic() => {
            x.to_ascii_uppercase() as char
        }
        _ => return Err(DENIED),
    };
    for part in path.ancestors() {
        let m = part.symlink_metadata().map_err(|_| DENIED)?;
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("reparse_point");
        }
    }
    Ok(letter)
}
pub fn folder(path: &Path) -> Result<(char, String, u64)> {
    let letter = local(path)?;
    let mut names = Vec::new();
    for part in path.components().skip(2) {
        let Component::Normal(name) = part else {
            return Err(DENIED);
        };
        names.push(name.to_str().ok_or(DENIED)?);
    }
    let dir = OpenOptions::new()
        .access_mode(0)
        .share_mode(7)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| DENIED)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: dir remains open and info is writable.
    if unsafe { GetFileInformationByHandle(dir.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
            != FILE_ATTRIBUTE_DIRECTORY
    {
        return Err(DENIED);
    }
    let id = (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64;
    if id == 0 {
        return Err(DENIED);
    }
    Ok((letter, names.join("/"), id))
}

// Only the three fixed-size, query-only IOCTLs below are permitted.
fn query<T: Default>(handle: &File, code: u32) -> Result<T> {
    let mut result = T::default();
    let mut written = 0;
    let size = size_of::<T>() as u32;
    // SAFETY: the call is synchronous, the output is a live POD struct
    // matching the IOCTL and no input or OVERLAPPED pointer is supplied.
    if unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            code,
            ptr::null(),
            0,
            (&mut result as *mut T).cast(),
            size,
            &mut written,
            ptr::null_mut(),
        )
    } == 0
        || written < size
    {
        return Err(DENIED);
    }
    Ok(result)
}
fn extent(name: &str) -> Result<DISK_EXTENT> {
    let handle = OpenOptions::new()
        .access_mode(0)
        .share_mode(3)
        .open(name)
        .map_err(|_| DENIED)?;
    let info: VOLUME_DISK_EXTENTS = query(&handle, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS)?;
    if info.NumberOfDiskExtents != 1 {
        return Err(DENIED);
    }
    Ok(info.Extents[0])
}
pub fn disk_number(path: &Path) -> Result<u32> {
    let letter = local(path)?;
    let handle = OpenOptions::new()
        .access_mode(0)
        .share_mode(3)
        .open(format!(r"\\.\{letter}:"))
        .map_err(|_| DENIED)?;
    let info: VOLUME_DISK_EXTENTS = query(&handle, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS)?;
    if info.NumberOfDiskExtents != 1 {
        return Err(DENIED);
    }
    let props: STORAGE_DEVICE_NUMBER = query(&handle, IOCTL_STORAGE_GET_DEVICE_NUMBER)?;
    if props.DeviceNumber != info.Extents[0].DiskNumber {
        return Err(DENIED);
    }
    Ok(props.DeviceNumber)
}
// Reads of mounted NTFS volumes go through the volume handle so an unlocked
// BitLocker volume is seen through the OS storage stack. Never fall back to
// the physical boot device. Offsets in the parser stay disk-relative.
pub(crate) fn device(d: &Disk) -> Result<(File, u64)> {
    d.validate()?;
    if !d.whole() && d.partitions.len() == 1 {
        let p = &d.partitions[0];
        if !p.fs.eq_ignore_ascii_case("NTFS") || (d.startup && p.letter.is_empty()) {
            return Err(DENIED);
        }
        let file = OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(p.guid.trim_end_matches('\\'))
            .map_err(|_| DENIED)?;
        let extents: VOLUME_DISK_EXTENTS = query(&file, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS)?;
        let e = extents.Extents[0];
        let id: STORAGE_DEVICE_NUMBER = query(&file, IOCTL_STORAGE_GET_DEVICE_NUMBER)?;
        if extents.NumberOfDiskExtents != 1
            || e.DiskNumber != d.number
            || id.DeviceNumber != d.number
            || e.StartingOffset as u64 != p.start
            || e.ExtentLength as u64 != p.bytes
        {
            return Err(CHANGED);
        }
        return Ok((file, p.start));
    }
    if d.startup {
        return Err(DENIED);
    }
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(format!(r"\\.\PhysicalDrive{}", d.number))
        .map_err(|_| DENIED)?;
    let len: GET_LENGTH_INFORMATION = query(&handle, IOCTL_DISK_GET_LENGTH_INFO)?;
    let id: STORAGE_DEVICE_NUMBER = query(&handle, IOCTL_STORAGE_GET_DEVICE_NUMBER)?;
    if len.Length as u64 != d.bytes || id.DeviceNumber != d.number {
        return Err(CHANGED);
    }
    for part in &d.partitions {
        let e = extent(part.guid.trim_end_matches('\\'))?;
        if e.DiskNumber != d.number
            || e.StartingOffset as u64 != part.start
            || e.ExtentLength as u64 != part.bytes
        {
            return Err(CHANGED);
        }
    }
    Ok((handle, 0))
}

/// Refuse virtual disks, storage pools and layered drives whose backing media
/// could be on the source disk. This is also checked for image inputs.
#[allow(non_upper_case_globals)]
pub fn check_destination(path: &Path) -> Result<u32> {
    let n = disk_number(path)?;
    let handle = OpenOptions::new()
        .access_mode(0)
        .share_mode(3)
        .open(format!(r"\\.\PhysicalDrive{n}"))
        .map_err(|_| DENIED)?;
    let input = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut out = [0u8; 4096];
    let mut written = 0;
    // SAFETY: fixed property query, output capacity passed in bytes. Extract
    // the bus field by offset to avoid casting a possibly unaligned buffer.
    if unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&input as *const STORAGE_PROPERTY_QUERY).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            out.as_mut_ptr().cast(),
            out.len() as u32,
            &mut written,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(DENIED);
    }
    let offset = std::mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType);
    if (written as usize) < offset + 4 {
        return Err(DENIED);
    }
    let bus = i32::from_le_bytes(out[offset..offset + 4].try_into().unwrap());
    if !matches!(
        bus,
        BusTypeUsb | BusTypeSata | BusTypeAta | BusTypeSd | BusTypeMmc | BusTypeSas | BusTypeNvme
    ) {
        return Err(DENIED);
    }
    Ok(n)
}
pub fn regular_unique(file: &File) -> Result<()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: synchronous query of a live handle.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
    {
        return Err(DENIED);
    }
    Ok(())
}
pub fn finish_image(from: &Path, to: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let from: Vec<_> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<_> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: terminated paths; MoveFileW never replaces an existing file.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err("cannot_commit");
    }
    Ok(())
}

/// Query existing snapshots for one drive without creating a restore point.
/// Only the OS-supplied shadow device number crosses this boundary.
pub fn previous_versions(letter: char) -> Result<Vec<(u32, String)>> {
    if !letter.is_ascii_uppercase() {
        return Err(DENIED);
    }
    let system = system()?;
    let ps = system.join(r"WindowsPowerShell\v1.0");
    let script = r#"
$ErrorActionPreference='Stop'
$vol=Get-Volume -DriveLetter $env:OTTER_LETTER
if (!$vol.Path) {throw 'volume unavailable'}
Get-CimInstance -ClassName Win32_ShadowCopy | Where-Object { $_.VolumeName -eq $vol.Path } |
  Sort-Object InstallDate -Descending | Select-Object -First 64 | ForEach-Object {
  if ($_.DeviceObject -match 'HarddiskVolumeShadowCopy([0-9]+)$') {
    $matches[1] + '|' + $_.InstallDate.ToString('yyyy-MM-dd HH:mm:ss')
  }
}
"#;
    let result = std::process::Command::new(ps.join("powershell.exe"))
        .creation_flags(0x08000000)
        .current_dir(&system)
        .env("OTTER_LETTER", letter.to_string())
        .env("PSModulePath", ps.join("Modules"))
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])
        .output()
        .map_err(|_| DENIED)?;
    if !result.status.success() || result.stdout.len() > 8192 {
        return Err(DENIED);
    }
    Ok(String::from_utf8_lossy(&result.stdout)
        .lines()
        .filter_map(|l| {
            let (n, label) = l.split_once('|')?;
            Some((n.parse().ok()?, label.to_owned()))
        })
        .collect())
}

pub fn user_sid() -> Result<String> {
    let system = system()?;
    let output = std::process::Command::new(system.join("whoami.exe"))
        .creation_flags(0x08000000)
        .current_dir(system)
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .map_err(|_| DENIED)?;
    let text = String::from_utf8_lossy(&output.stdout);
    let sid = text
        .trim()
        .rsplit(',')
        .next()
        .ok_or(DENIED)?
        .trim_matches('"');
    if !output.status.success()
        || !sid.starts_with("S-1-")
        || !sid[2..].bytes().all(|c| c.is_ascii_digit() || c == b'-')
    {
        return Err(DENIED);
    }
    Ok(sid.into())
}

/// Compare the volume and file index on the open handle, including VSS files.
pub fn file_identity(f: &File) -> Result<(u64, u64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the caller retains the handle for this synchronous query.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes
            & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE | 0x440000)
            != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 && info.nNumberOfLinks != 1)
    {
        return Err(DENIED);
    }
    Ok((
        info.dwVolumeSerialNumber as u64,
        ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
    ))
}
