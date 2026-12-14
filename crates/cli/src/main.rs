use diskotter_source::{Image, Source};
fn main() {
    let Some(p) = std::env::args_os().nth(1) else {
        eprintln!("usage: diskotter <regular image>");
        std::process::exit(2);
    };
    match Image::open(p) {
        Ok(file) => println!("{} bytes (read only)", file.len()),
        Err(e) => {
            eprintln!("{e:?}");
            std::process::exit(1)
        }
    }
}
