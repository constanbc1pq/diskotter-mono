use diskotter_source::{
    scan::{Mark, Scan},
    Image, Source, MAX_WINDOW,
};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
type Result<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Copy, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Video,
    Card,
    Deleted,
    Formatted,
}

#[derive(Serialize)]
pub struct Ticket {
    pub id: String,
    pub length: String,
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Video {
        report: Box<diskotter_inspect::Report>,
    },
    Survey {
        covered: String,
        unknown_blocks: usize,
        signature: &'static str,
    },
}
pub struct Job {
    id: String,
    mode: Mode,
    image: Image,
    stopped: AtomicBool,
    started: AtomicBool,
    progress: AtomicU64,
}
#[derive(Default)]
pub struct Jobs(Mutex<Option<Arc<Job>>>);
impl Jobs {
    pub fn open(&self, mode: Mode, path: &Path) -> Result<Ticket> {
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
            id: id.clone(),
            image,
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
        })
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
        *jobs = None;
        Ok(())
    }
}
impl Job {
    pub fn progress(&self) -> String {
        self.progress.load(Ordering::Relaxed).to_string()
    }
    fn check(&self) -> Result<()> {
        if self.stopped.load(Ordering::Acquire) {
            Err("cancelled")
        } else {
            Ok(())
        }
    }
    pub fn run(&self) -> Result<Outcome> {
        self.check()?;
        if self.started.swap(true, Ordering::AcqRel) {
            return Err("already_started");
        }
        let image = &self.image;
        let outcome = if self.mode == Mode::Video {
            let a = diskotter_inspect::inspect(image.len(), |o, n| {
                self.check().ok()?;
                let b = image.read(o, n).ok()?;
                self.progress.fetch_add(b.len() as u64, Ordering::Relaxed);
                Some(b)
            });
            Outcome::Video {
                report: Box::new(a.report),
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
        assert!(matches!(active.run(), Err("cancelled")));
        assert!(jobs.find(&a.id).is_err());
        let b = jobs.open(Mode::Deleted, &p).unwrap();
        f.set_len(0).unwrap();
        assert!(matches!(jobs.find(&b.id).unwrap().run(), Err("read_error")));
        f.set_len(4096).unwrap();
        let c = jobs.open(Mode::Formatted, &p).unwrap();
        assert!(jobs.close(&b.id).is_err());
        let task = jobs.find(&c.id).unwrap();
        assert!(matches!(task.run(), Ok(Outcome::Survey { .. })));
        assert!(matches!(task.run(), Err("already_started")));
        assert_eq!(task.progress(), "4096");
        jobs.close(&c.id).unwrap();
        drop((f, active, task));
        std::fs::remove_file(p).unwrap();
    }
}
