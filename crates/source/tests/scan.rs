use diskotter_source::{
    scan::{Mark, Scan},
    Image, Memory, ReadError, Result, Source,
};
use std::fs;

struct Fault(u64);
impl Source for Fault {
    fn len(&self) -> u64 {
        11 * 4096
    }
    fn read(&self, off: u64, n: usize) -> Result<Vec<u8>> {
        if off == self.0 * 4096 {
            if self.0.is_multiple_of(2) {
                return Err(ReadError::Short {
                    expected: n,
                    actual: n - 1,
                });
            }
            return Err(ReadError::Gap {
                offset: off,
                len: 512,
            });
        }
        Ok(vec![0; n])
    }
}
#[test]
fn ten_failures_are_unknown_and_originals_stay_readable() {
    for i in 0..10 {
        let input = Fault(i);
        let mut task = Scan::new(&input, 4096).unwrap();
        while task.advance(&input).unwrap() {}
        assert_eq!(task.blocks().len(), 11);
        for (index, entry) in task.blocks().iter().enumerate() {
            assert_eq!(matches!(entry, Mark::Unknown), index as u64 == i)
        }
    }
}

#[test]
fn ten_resume_points_and_reject_changes() {
    let data = vec![1; 11 * 4096 + 17];
    let src = Memory::new(data.clone());
    let mut full = Scan::new(&src, 4096).unwrap();
    while full.advance(&src).unwrap() {}
    for i in 1..=10 {
        let mut part = Scan::new(&src, 4096).unwrap();
        for _ in 0..i {
            assert!(part.advance(&src).unwrap())
        }
        let bytes = serde_json::to_vec(&part).unwrap();
        let mut resumed = Scan::resume(&src, &bytes).unwrap();
        while resumed.advance(&src).unwrap() {}
        assert_eq!(resumed, full);
        let mut changed = data.clone();
        changed[i * 4096 - 1] = 2;
        assert!(Scan::resume(&Memory::new(changed), &bytes).is_err());
    }
}
#[test]
fn sparse_addressing_and_bounds() {
    let path = std::env::temp_dir().join(format!("otter-sparse-{}.img", std::process::id()));
    let f = fs::File::create_new(&path).unwrap();
    // Windows set_len can allocate actual space, keep the large sparse case on Unix.
    let len = if cfg!(unix) { 8u64 << 30 } else { 4 << 20 };
    f.set_len(len).unwrap();
    let src = Image::open(&path).unwrap();
    assert_eq!(src.read(len - 4096, 4096).unwrap(), vec![0; 4096]);
    assert!(Scan::new(&src, 0).is_err());
    assert!(Scan::resume(&src, b"{}").is_err());
    drop((f, src));
    fs::remove_file(path).unwrap();
}
