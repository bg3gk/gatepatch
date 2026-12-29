#[path = "../notices.rs"]
mod notices;

use std::{env, fs, path::Path};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let web = match args.first().map(String::as_str) {
        Some("client") => true,
        Some("mod") => false,
        _ => panic!("Expected client or mod, optionally followed by --write"),
    };
    let write = args.len() == 2 && args[1] == "--write";
    assert!(args.len() == 1 || write);
    let site = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = if web { site } else { site.parent().unwrap() };
    let inventory = notices::collect(dir, web);
    let contents = if web {
        inventory.overview
    } else {
        inventory.finish()
    };
    let path = dir.join(notices::FILE);
    if write {
        fs::write(&path, contents).unwrap();
    } else {
        assert!(
            fs::read_to_string(&path).unwrap() == contents,
            "Stale {}",
            path.display()
        );
    }
    println!(
        "{} {}",
        if write { "Updated" } else { "Verified" },
        path.display()
    );
}
