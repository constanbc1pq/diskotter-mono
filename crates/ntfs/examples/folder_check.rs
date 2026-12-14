//! Regression check for qa/ntfs/folder_fixture.py, using only generated data.
use diskotter_ntfs::recovery::{deleted_in, folders};
use diskotter_source::{Image, Result, Source};
use std::sync::Mutex;
struct Recorder(Image, Mutex<Vec<u64>>);
impl Source for Recorder {
    fn len(&self) -> u64 {
        self.0.len()
    }
    fn read(&self, off: u64, n: usize) -> Result<Vec<u8>> {
        for id in 40..=47 {
            let start = (400 + id) * 4096;
            if off < start + 4096 && off + n as u64 > start {
                self.1.lock().unwrap().push(id);
            }
        }
        self.0.read(off, n)
    }
}
fn main() {
    let src = Recorder(
        Image::open(std::env::args_os().nth(1).unwrap()).unwrap(),
        Mutex::default(),
    );
    let dirs = folders(&src).unwrap();
    assert!(src.1.lock().unwrap().is_empty());
    for (name, recursive, expected) in [
        ("Photos", false, vec![40, 46]),
        ("Photos", true, vec![40, 41, 42, 46]),
        ("Photos/2025", false, vec![41]),
        ("Photos/2025/旅行", true, vec![42]),
        ("Empty", true, vec![]),
        ("Photos/Reused", true, vec![]),
    ] {
        let dir = dirs.iter().find(|d| d.path == name).unwrap();
        src.1.lock().unwrap().clear();
        let found = deleted_in(&src, dir, recursive).unwrap();
        assert_eq!(
            found
                .candidates
                .iter()
                .map(|f| f.record_id)
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(*src.1.lock().unwrap(), expected);
        for file in found.candidates {
            let mut out = Vec::new();
            file.stream(&src, |b| {
                out.extend_from_slice(b);
                true
            })
            .unwrap();
            let filename = if file.record_id == 46 {
                "$R01.txt"
            } else {
                &file.name
            };
            assert_eq!(
                out,
                format!("local preview {} · {}", file.record_id, filename).as_bytes()
            );
        }
    }
    println!("Folder checks passed. Six scopes, no out-of-scope payload requests.");
}
