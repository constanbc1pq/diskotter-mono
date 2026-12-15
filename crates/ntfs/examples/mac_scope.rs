//! Run on case1.img from qa/apple_fixtures.py only. Deny every payload
//! read outside the selected stream set, including hashed preview data.
use diskotter_ntfs::recovery::apple::Catalog;
use diskotter_source::{Image, ReadError, Source};
use std::{collections::BTreeSet, sync::Mutex};
struct Audit {
    image: Image,
    allowed: Mutex<BTreeSet<u64>>,
    reads: Mutex<BTreeSet<u64>>,
}
impl Source for Audit {
    fn len(&self) -> u64 {
        self.image.len()
    }
    fn read(&self, offset: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        for block in offset / 4096..(offset + n as u64).div_ceil(4096) {
            if (80..=86).contains(&block) {
                self.reads.lock().unwrap().insert(block);
                if !self.allowed.lock().unwrap().contains(&block) {
                    return Err(ReadError::InvalidSource);
                }
            }
        }
        self.image.read(offset, n)
    }
}
fn main() {
    let source = Audit {
        image: Image::open(std::env::args_os().nth(1).expect("case1.img")).unwrap(),
        allowed: Mutex::default(),
        reads: Mutex::default(),
    };
    let c = Catalog::open(&source, &[], None, false).unwrap();
    assert!(source.reads.lock().unwrap().is_empty());
    let v = c.views.iter().find(|v| v.kind == "residual").unwrap();
    let dir = v.matching_folder("Photos", Some(3)).unwrap();
    assert_eq!(v.matching_folder("Photos", Some(6)), None);
    assert_eq!(v.matching_folder("photos", None), None);
    for recursive in [false, true] {
        let expected = if recursive {
            BTreeSet::from([82, 83, 84])
        } else {
            BTreeSet::from([82])
        };
        *source.allowed.lock().unwrap() = expected.clone();
        source.reads.lock().unwrap().clear();
        let layout = v.scan(&source, Some(dir), recursive).unwrap();
        assert_eq!(layout.candidates.len(), expected.len());
        assert_eq!(*source.reads.lock().unwrap(), expected);
    }
    println!("Scoped reads OK: directory metadata only, current level 82, descendants 82/83/84");
}
