//! One on-demand broker, one independently confirmed device and one local peer.
//! Protocol: 40-byte inventory selection, 1-byte acknowledgement, then pairs
//! of (absolute offset u64, length u32). The broker has no write operation.
use super::*;
use diskotter_source::{ReadError, Source};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{FileExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
    sync::Mutex,
    time::{Duration, Instant},
};
#[cfg(not(test))]
use windows_sys::Win32::UI::{Shell::*, WindowsAndMessaging::*};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{Pipes::*, Threading::*},
};
fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}
fn path(id: uuid::Uuid) -> String {
    format!(r"\\.\pipe\DiskOtter-{id}")
}

fn launch(id: uuid::Uuid) -> Result<File> {
    let name = wide(path(id));
    // SAFETY: NUL-terminated name, default ACL, sole instance. The returned
    // handle is immediately transferred to File on success.
    let raw = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT,
            1,
            4096,
            65536,
            0,
            null(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(DENIED);
    }
    let pipe = unsafe { File::from_raw_handle(raw) };
    let process = spawn_broker(id)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        // SAFETY: these are live process and synchronous server handles.
        if unsafe { ConnectNamedPipe(raw, null_mut()) } != 0
            || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED
        {
            break;
        }
        if Instant::now() > deadline
            || unsafe { WaitForSingleObject(process.as_raw_handle(), 25) } != WAIT_TIMEOUT
        {
            return Err(DENIED);
        }
    }
    let mut peer = 0;
    // SAFETY: writable PID output and valid mode pointer on the connected pipe.
    if unsafe { GetNamedPipeClientProcessId(raw, &mut peer) } == 0
        || peer == 0
        || peer != unsafe { GetProcessId(process.as_raw_handle()) }
        || unsafe { SetNamedPipeHandleState(raw, &PIPE_WAIT, null(), null()) } == 0
    {
        return Err(DENIED);
    }
    Ok(pipe)
}
pub struct Reader {
    disk: Disk,
    pipe: Mutex<File>,
}
impl Reader {
    pub fn open(disk: Disk) -> Result<Self> {
        disk.validate()?;
        let mut pipe = launch(uuid::Uuid::new_v4())?;
        let partition = if disk.whole() {
            u32::MAX
        } else if disk.partitions.len() == 1 {
            disk.partitions[0].number
        } else {
            0
        };
        let mut req = [0; 40];
        req[..4].copy_from_slice(&disk.number.to_le_bytes());
        req[4..8].copy_from_slice(&partition.to_le_bytes());
        req[8..].copy_from_slice(&disk.fingerprint());
        pipe.write_all(&req).map_err(|_| DENIED)?;
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let mut available = 0;
            // SAFETY: only the pending count is requested from the owned pipe.
            if unsafe {
                PeekNamedPipe(
                    pipe.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            } == 0
            {
                return Err(CHANGED);
            }
            if available > 0 {
                break;
            }
            if Instant::now() >= deadline {
                return Err("permission_cancelled");
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let mut ok = [0];
        pipe.read_exact(&mut ok).map_err(|_| CHANGED)?;
        if ok[0] == 2 {
            return Err("permission_cancelled");
        }
        if ok[0] != 1 {
            return Err(DENIED);
        }
        Ok(Self {
            disk,
            pipe: Mutex::new(pipe),
        })
    }
}
impl Source for Reader {
    fn len(&self) -> u64 {
        self.disk.bytes
    }
    fn read(&self, offset: u64, size: usize) -> diskotter_source::Result<Vec<u8>> {
        self.disk
            .aligned(offset, size)
            .map_err(|_| ReadError::Bounds)?;
        let mut pipe = self.pipe.lock().map_err(|_| ReadError::InvalidSource)?;
        let mut req = [0; 12];
        req[..8].copy_from_slice(&offset.to_le_bytes());
        req[8..].copy_from_slice(&(size as u32).to_le_bytes());
        pipe.write_all(&req)?;
        let mut bytes = vec![0; size];
        pipe.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}
fn peer(pipe: &File) -> Result<()> {
    let mut pid = 0;
    // SAFETY: live pipe and initialized PID storage, process used only to
    // query the executable name. Never impersonate the caller.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(DENIED);
    }
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return Err(DENIED);
    }
    let proc = unsafe { OwnedHandle::from_raw_handle(h) };
    let mut buf = vec![0u16; 32768];
    let mut n = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(proc.as_raw_handle(), 0, buf.as_mut_ptr(), &mut n) } == 0
    {
        return Err(DENIED);
    }
    let exe = std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize]));
    if exe.canonicalize().map_err(|_| DENIED)?
        != std::env::current_exe()
            .and_then(|p| p.canonicalize())
            .map_err(|_| DENIED)?
    {
        return Err(DENIED);
    }
    Ok(())
}
#[cfg(not(test))]
fn approve(d: &Disk) -> bool {
    let parts = d
        .partitions
        .iter()
        .map(|p| {
            format!(
                "#{}  {}  {}  ({} MiB)",
                p.number,
                if p.letter.is_empty() {
                    "–".to_string()
                } else {
                    format!("{}:", p.letter)
                },
                p.fs,
                p.bytes >> 20
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let model: String = d
        .model
        .chars()
        .filter(|c| !c.is_control() && c.is_ascii())
        .take(80)
        .collect();
    let parts = if d.whole() {
        format!("ENTIRE DISK IMAGE / 整盘成像（包含所有分区和未分配空间）\n{parts}")
    } else {
        parts
    };
    let parts = if d.startup {
        format!("{parts}\nLive volume on the system disk. Windows may still write to it. Save copies elsewhere.\n系统盘上的在线卷。Windows 仍会写入，请另盘保存。")
    } else {
        parts
    };
    let title = wide("DiskOtter · Read-only access / 只读授权");
    let msg=wide(format!("PhysicalDrive{}  ·  {}  {}  ({} MiB)\n\n{}\n\nAllow read-only access to this source for this job?\n仅授权本次只读访问以上来源？请确认盘号及盘符。",d.number,model,d.bus,d.bytes>>20,parts));
    // SAFETY: both strings are terminated for the life of this modal dialog.
    unsafe {
        MessageBoxW(
            null_mut(),
            msg.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        ) == IDYES
    }
}

pub fn serve() -> Result<()> {
    let mut args = std::env::args_os().skip(2);
    let id = args
        .next()
        .and_then(|s| s.to_str()?.parse().ok())
        .ok_or(DENIED)?;
    if args.next().is_some() {
        return Err(DENIED);
    }
    serve_session(id)
}
fn serve_session(id: uuid::Uuid) -> Result<()> {
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(path(id))
        .map_err(|_| DENIED)?;
    peer(&pipe)?;
    let mut req = [0u8; 40];
    pipe.read_exact(&mut req).map_err(|_| DENIED)?;
    let number = u32::from_le_bytes(req[..4].try_into().unwrap());
    let part = u32::from_le_bytes(req[4..8].try_into().unwrap());
    let lookup = || -> Result<Disk> {
        let d = inventory()?
            .into_iter()
            .find(|d| d.number == number)
            .ok_or(CHANGED)?;
        let d = match part {
            u32::MAX => d.imaging()?,
            0 if d.startup => return Err(DENIED),
            0 => d.ntfs()?,
            n => d.select(Some(n))?,
        };
        if req[8..] != d.fingerprint() {
            return Err(CHANGED);
        }
        Ok(d)
    };
    let d = lookup()?;
    #[cfg(test)]
    if d.bus != "File Backed Virtual"
        || d.bytes > 130 << 20
        || std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
    {
        return Err(DENIED);
    }
    #[cfg(not(test))]
    if !approve(&d) {
        let _ = pipe.write_all(&[2]);
        return Err(DENIED);
    }
    let Ok((handle, origin)) = platform::device(&d) else {
        let _ = pipe.write_all(&[3]);
        return Err(DENIED);
    };
    lookup()?;
    pipe.write_all(&[1]).map_err(|_| DENIED)?;
    let mut buf = vec![0u8; diskotter_source::MAX_WINDOW + 12288];
    let padding = buf.as_ptr().align_offset(4096);
    let mut request = [0; 12];
    while pipe.read_exact(&mut request).is_ok() {
        let offset = u64::from_le_bytes(request[..8].try_into().unwrap());
        let size = u32::from_le_bytes(request[8..].try_into().unwrap()) as usize;
        let (base, len, skip) = d.aligned(offset, size)?;
        let data = &mut buf[padding..padding + len];
        if handle
            .seek_read(data, base.checked_sub(origin).ok_or(DENIED)?)
            .map_err(|_| CHANGED)?
            != len
        {
            return Err(CHANGED);
        }
        pipe.write_all(&data[skip..skip + size])
            .map_err(|_| DENIED)?;
    }
    Ok(())
}

#[cfg(not(test))]
fn spawn_broker(id: uuid::Uuid) -> Result<OwnedHandle> {
    let verb = wide("runas");
    let exe = wide(std::env::current_exe().map_err(|_| DENIED)?);
    let args = wide(format!("{FLAG} {id}"));
    let cwd = wide(platform::system()?);
    let mut shell = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: exe.as_ptr(),
        lpParameters: args.as_ptr(),
        lpDirectory: cwd.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: all strings and the request live through the synchronous call.
    if unsafe { ShellExecuteExW(&mut shell) } == 0 || shell.hProcess.is_null() {
        return Err("permission_cancelled");
    }
    let process = unsafe { OwnedHandle::from_raw_handle(shell.hProcess) };
    Ok(process)
}
#[cfg(test)]
fn spawn_broker(id: uuid::Uuid) -> Result<OwnedHandle> {
    if std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted") {
        return Err(DENIED);
    }
    let child = std::process::Command::new(std::env::current_exe().map_err(|_| DENIED)?)
        .env("DISKOTTER_VHD_PIPE", id.to_string())
        .args([
            "--exact",
            "transport::vhd_child",
            "--ignored",
            "--nocapture",
        ])
        .spawn()
        .map_err(|_| DENIED)?;
    Ok(OwnedHandle::from(child))
}
#[cfg(test)]
#[test]
#[ignore = "only the ephemeral read-only CI volume"]
fn vhd_child() {
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").unwrap(),
        "github-hosted"
    );
    let id = std::env::var("DISKOTTER_VHD_PIPE")
        .unwrap()
        .parse()
        .unwrap();
    serve_session(id).unwrap()
}
