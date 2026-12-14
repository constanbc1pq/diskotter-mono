use diskotter_source::{Image, Memory, ReadError, Source, WithGaps};
use std::fs;

fn common(source: &impl Source) {
    assert_eq!(source.len(), 5);
    assert_eq!(source.read(0, 5).unwrap(), [0, 1, 0, 3, 4]);
    assert!(source.read(5, 0).unwrap().is_empty());
    assert!(matches!(source.read(6, 0), Err(ReadError::Bounds)));
    assert!(matches!(source.read(u64::MAX, 1), Err(ReadError::Bounds)));
    assert!(matches!(source.read(4, 2), Err(ReadError::Bounds)));
}

#[test]
fn checked_memory_ranges() {
    common(&Memory::new(vec![0, 1, 0, 3, 4]));
    assert!(Memory::new(vec![]).read(0, 0).unwrap().is_empty());
}

#[test]
fn missing_is_not_zero() {
    let s = WithGaps::new(Memory::new(vec![0; 16]), vec![7..9, 2..4, 3..6]).unwrap();
    assert_eq!(s.read(0, 2).unwrap(), [0, 0]);
    assert_eq!(s.read(6, 1).unwrap(), [0]);
    assert!(matches!(
        s.read(0, 12),
        Err(ReadError::Gap { offset: 2, len: 4 })
    ));
    assert!(matches!(
        s.read(8, 3),
        Err(ReadError::Gap { offset: 8, len: 1 })
    ));
    assert_eq!(s.read(4, 0).unwrap(), Vec::<u8>::new());
}

#[test]
fn image_short_read_and_read_only() {
    use std::io::Write;
    let file = std::env::temp_dir().join(format!("otter-test-{}.img", std::process::id()));
    let mut w = fs::File::create_new(&file).unwrap();
    w.write_all(&[0, 1, 0, 3, 4]).unwrap();
    let source = Image::open(&file).unwrap();
    common(&source);
    assert_eq!(fs::read(&file).unwrap(), [0, 1, 0, 3, 4]);
    w.set_len(2).unwrap();
    assert!(matches!(
        source.read(0, 4),
        Err(ReadError::Short { actual: 2, .. })
    ));
    drop((w, source));
    fs::remove_file(file).unwrap();
}

#[test]
fn reject_non_files() {
    assert!(Image::open(".").is_err());
    #[cfg(unix)]
    assert!(Image::open("/dev/null").is_err());
}
