use diskotter_source::{Image, Source, MAX_WINDOW};
use std::time::Instant;
fn main() {
    let path = std::env::temp_dir().join(format!("diskotter-bench-{}.img", std::process::id()));
    let mut out = std::fs::File::create_new(&path).unwrap();
    let bytes = vec![0xa5; MAX_WINDOW];
    for _ in 0..64 {
        std::io::Write::write_all(&mut out, &bytes).unwrap()
    }
    drop(out);
    let src = Image::open(&path).unwrap();
    for (n, loops) in [(0, 10000), (MAX_WINDOW, 64)] {
        let start = Instant::now();
        for i in 0..loops {
            let data = src.read((i * n) as u64, n).unwrap();
            std::hint::black_box(data);
        }
        println!("{loops} reads x {n} bytes: {:?}", start.elapsed());
    }
    drop(src);
    std::fs::remove_file(path).unwrap()
}
