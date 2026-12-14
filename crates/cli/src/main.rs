use diskotter_source::{Image, Source};
use std::{env, process::exit};
fn main() {
    let mut args = env::args_os().skip(1);
    let action = args.next().unwrap_or_default();
    let Some(path) = args.next().filter(|_| {
        args.next().is_none() && (action == "inspect" || action == "packets" || action == "survey")
    }) else {
        eprintln!("usage: diskotter <inspect|packets|survey> <regular file>");
        exit(2);
    };
    let image = Image::open(path).unwrap_or_else(|_| {
        eprintln!("cannot open regular input");
        exit(1)
    });
    if action == "survey" {
        let mut task = diskotter_source::scan::Scan::new(&image, 1 << 20).unwrap_or_else(|_| {
            eprintln!("image exceeds budget");
            exit(1)
        });
        while task.advance(&image).unwrap_or_else(|_| {
            eprintln!("read failed");
            exit(1)
        }) {}
        println!("{}", serde_json::to_string(&task).unwrap());
        return;
    }
    let mut result = diskotter_inspect::inspect(image.len(), |o, n| image.read(o, n).ok());
    if action == "packets" {
        result.packets.sort_unstable();
        println!("{}", serde_json::to_string(&result.packets).unwrap());
    } else {
        println!("{}", serde_json::to_string(&result.report).unwrap());
    }
}
