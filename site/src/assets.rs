use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha512};
use std::io::Read;

pub fn fonts() -> impl Iterator<Item = String> {
    [
        "AMS-Regular",
        "Caligraphic-Bold",
        "Caligraphic-Regular",
        "Fraktur-Bold",
        "Fraktur-Regular",
        "Main-Bold",
        "Main-BoldItalic",
        "Main-Italic",
        "Main-Regular",
        "Math-BoldItalic",
        "Math-Italic",
        "SansSerif-Bold",
        "SansSerif-Italic",
        "SansSerif-Regular",
        "Script-Regular",
        "Size1-Regular",
        "Size2-Regular",
        "Size3-Regular",
        "Size4-Regular",
        "Typewriter-Regular",
    ]
    .into_iter()
    .map(|style| format!("fonts/KaTeX_{style}.woff2"))
}

impl notices::Inventory {
    pub(super) fn browser(&mut self, package: &str, license: String) {
        let (name, version) = package.rsplit_once('-').unwrap();
        let (title, url) = match name {
            "photoswipe" => ("PhotoSwipe", "https://photoswipe.com/"),
            "katex" => ("KaTeX", "https://katex.org/"),
            "mermaid" => ("Mermaid", "https://mermaid.js.org/"),
            _ => panic!("Unknown browser package {package}"),
        };
        assert!(license.contains("Permission is hereby granted"));
        writeln!(self.overview, "- [{title} {version}]({url}) — MIT").unwrap();
        self.record(&format!("{package}/LICENSE"), license);
    }
}

// Registry SHA-512 integrity, then an explicit file allowlist. Never extract package paths.
pub fn prepare(root: &Path, pages: &BTreeMap<String, String>, inventory: &mut notices::Inventory) {
    for file in ["style.css", "gatepatch.svg"] {
        fs::copy(Path::new("assets").join(file), root.join(file)).unwrap();
    }
    for (pkg, digest, files) in [
        (
            "photoswipe-5.4.4",
            "WNFHoKrkZNnvFFhbHL93WDkW3ifwVOXSW3w1UuZZelSmgXpIGiZSNlZJq37rR8YejqME2rHs9EhH9ZvlvFH2NA==",
            &[
                ("dist/umd/photoswipe.umd.min.js", "photoswipe.js"),
                ("dist/photoswipe.css", "photoswipe.css"),
            ][..],
        ),
        (
            "mermaid-13.0.0",
            "0Uk8PJOpT+swi1Pl+tuja0rpeBFNpC8KXNQwFqyBvggxR3ywmM6fA4JJDSJCTjFvPHSjlly7dsuedjHZR4GGIQ==",
            &[("dist/mermaid.min.js", "mermaid.js")][..],
        ),
        (
            "katex-0.19.2",
            "4r4PIvWU9ocypqm5oshBhZlpaXLcZe0Xij7w8bdryFC0XPpa2iBt6RrojtnrcpeWMQeMKTjscLRzsMnj6LMl3g==",
            &[
                ("dist/katex.min.js", "katex.js"),
                ("dist/katex.min.css", "katex.css"),
            ][..],
        ),
    ] {
        if !pages
            .values()
            .any(|html| html.contains(&format!("src=\"{}\"", files[0].1)))
        {
            continue;
        }
        let mut files = files.to_vec();
        let font_files: Vec<_> = fonts().map(|path| (format!("dist/{path}"), path)).collect();
        if pkg.starts_with("katex-") {
            fs::create_dir(root.join("fonts")).unwrap();
            files.extend(font_files.iter().map(|(s, d)| (s.as_str(), d.as_str())))
        }
        let name = pkg.rsplit_once('-').unwrap().0;
        let url = format!("https://registry.npmjs.org/{name}/-/{pkg}.tgz");
        let response = Command::new("curl")
            .args(["-q", "-fsS", "--retry", "2", &url])
            .output()
            .expect("Install curl");
        assert!(
            response.status.success(),
            "{url}: {}",
            String::from_utf8_lossy(&response.stderr)
        );
        let bytes = response.stdout;
        assert_eq!(STANDARD.encode(Sha512::digest(&bytes)), digest, "{pkg}");
        let mut count = 0;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
        for entry in archive.entries().unwrap() {
            let mut e = entry.unwrap();
            let name = e.path().unwrap().to_string_lossy().replace('\\', "/");
            for &(src, dst) in files.iter().chain([("LICENSE", "LICENSE")].iter()) {
                if name == format!("package/{src}") {
                    assert!(e.header().entry_type().is_file() && e.size() < 30_000_000);
                    let mut data = Vec::new();
                    e.read_to_end(&mut data).unwrap();
                    if src == "LICENSE" {
                        inventory.browser(pkg, String::from_utf8(data).unwrap());
                    } else {
                        fs::write(root.join(dst), data).unwrap();
                    }
                    count += 1;
                }
            }
        }
        assert_eq!(count, files.len() + 1);
    }
}
pub fn client(root: &Path) {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "target".into());
    let status = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--lib",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--target-dir",
        ])
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success(), "Build the Wasm target with rustup");
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(target.join("wasm32-unknown-unknown/release/client.wasm"))
        .typescript(false)
        .deno(true)
        .unwrap()
        .generate(root)
        .unwrap();
}
pub fn size(root: &Path) -> u64 {
    fs::read_dir(root)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                size(&entry.path())
            } else {
                assert!(kind.is_file());
                entry.metadata().unwrap().len()
            }
        })
        .sum()
}
