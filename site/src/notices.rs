//! Derive the dependency list and its appendix from each target graph.
use flate2::read::GzDecoder;
use scraper::{Html, Selector};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

pub const FILE: &str = "THIRD_PARTY.md";

fn run(dir: &Path, tool: &str, args: &[&str]) -> String {
    let result = Command::new(tool)
        .current_dir(dir)
        .args(args)
        .env_remove("RUSTUP_TOOLCHAIN")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{tool} {args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

#[derive(Default)]
pub struct Inventory {
    pub overview: String,
    index: String,
    texts: BTreeMap<String, usize>,
}

impl Inventory {
    pub(super) fn record(&mut self, source: &str, text: String) {
        let text = text.replace("\r\n", "\n");
        let text = text.trim_end();
        assert!(!text.is_empty(), "{source}");
        let next = self.texts.len() + 1;
        let id = self.texts.entry(text.to_owned()).or_insert(next);
        writeln!(self.index, "  {source} [{id}]").unwrap();
    }

    pub fn finish(mut self) -> String {
        let mut entries: Vec<_> = self.texts.into_iter().collect();
        entries.sort_by_key(|(_, id)| *id);
        for (text, id) in entries {
            writeln!(self.index, "\n--- [{id}] ---\n{text}").unwrap();
        }
        assert!(!self.index.contains("~~~~"));
        format!(
            "{}\n<details>\n<summary>Copyright and license texts</summary>\n\n~~~~text\n{}~~~~\n\n</details>\n",
            self.overview, self.index
        )
    }

    fn package(&mut self, lock: &str, name: &str, version: &str) {
        let archive = format!("{name}-{version}.crate");
        let home = PathBuf::from(
            env::var_os("CARGO_HOME")
                .unwrap_or_else(|| env::home_dir().unwrap().join(".cargo").into_os_string()),
        );
        let bytes = fs::read_dir(home.join("registry/cache")).unwrap()
            .filter_map(|dir| fs::read(dir.unwrap().path().join(&archive)).ok())
            .find(|data| {
                let sha = format!("{:x}", Sha256::digest(data));
                lock.contains(&format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{sha}\"\n"))
            }).unwrap_or_else(||panic!("Missing or unverified {archive}"));
        writeln!(
            self.index,
            "  {archive} SHA-256 {:x}",
            Sha256::digest(&bytes)
        )
        .unwrap();
        let mut files = BTreeMap::new();
        let mut licensed = false;
        for member in tar::Archive::new(GzDecoder::new(&bytes[..]))
            .entries()
            .unwrap()
        {
            let mut member = member.unwrap();
            if !member.header().entry_type().is_file() {
                continue;
            }
            let path = member.path().unwrap().to_str().unwrap().replace('\\', "/");
            let path = path.strip_prefix(&format!("{name}-{version}/")).unwrap();
            let base = path.rsplit('/').next().unwrap().to_ascii_uppercase();
            let license = [
                "LICENSE",
                "LICENCE",
                "COPYING",
                "UNLICENSE",
                "NOTICE",
                "COPYRIGHT",
            ]
            .iter()
            .any(|s| base.starts_with(s));
            let excerpt = matches!(
                (name, version, path),
                ("serde_json", "1.0.157", "src/lexical/mod.rs")
                    | (
                        "bumpalo",
                        "3.20.4",
                        "src/alloc.rs"
                            | "src/collections/mod.rs"
                            | "src/collections/raw_vec.rs"
                            | "src/collections/vec.rs"
                            | "src/collections/string.rs"
                            | "src/collections/str/mod.rs"
                            | "src/collections/str/lossy.rs"
                    )
            );
            if !license && !excerpt {
                continue;
            }
            let mut text = String::new();
            member.read_to_string(&mut text).unwrap();
            if excerpt {
                files.insert(
                    format!("{path} lines 1-9"),
                    text.split_inclusive('\n').take(9).collect(),
                );
            } else {
                licensed |= !path.contains('/') && base.starts_with("LICENSE");
                files.insert(path.to_owned(), text);
            }
        }
        assert!(licensed, "Missing license in {archive}");
        for (path, text) in files {
            self.record(&path, text);
        }
    }

    fn graph(&mut self, dir: &Path, web: bool) {
        let target = if web {
            "wasm32-unknown-unknown"
        } else {
            "x86_64-pc-windows-msvc"
        };
        let lock = fs::read_to_string(dir.join("Cargo.lock"))
            .unwrap()
            .replace("\r\n", "\n");
        let tree = |options: &[&str]| {
            let mut args = vec![
                "tree",
                "--locked",
                "--offline",
                "--prefix",
                "none",
                "--format",
                "{p}|{l}",
                "--no-dedupe",
            ];
            args.extend_from_slice(options);
            run(dir, "cargo", &args)
        };
        let mut graph = tree(&["--target", target, "--edges", "normal,build"]);
        writeln!(self.index,"Cargo dependencies for {target}, including build tools and procedural macros.\nSome components may be unused. Bracketed numbers refer to the texts below.").unwrap();
        if web {
            graph.push_str(&tree(&["--depth", "0", "-p", "wasm-bindgen-cli-support"]));
            self.index
                .push_str("Includes wasm-bindgen-cli-support for generated JavaScript.\n");
        }
        for line in graph.lines().collect::<BTreeSet<_>>() {
            let (package, license) = line.rsplit_once('|').unwrap();
            let mut parts = package.split_whitespace();
            let name = parts.next().unwrap();
            let version = parts.next().unwrap().strip_prefix('v').unwrap();
            if (web && name == "client") || (!web && name == "gatepatch") {
                continue;
            }
            writeln!(self.index, "\n{name} {version} — {license}").unwrap();
            let sdk = !web && matches!(name, "gatekit-capture" | "gatekit-sdk");
            let url = if sdk {
                "https://github.com/bg3gk/gatekit/tree/main/sdk".to_owned()
            } else {
                format!("https://crates.io/crates/{name}/{version}")
            };
            writeln!(self.overview, "- [{name} {version}]({url}) — {license}").unwrap();
            if sdk {
                assert_eq!(license, "MIT");
                assert_eq!(
                    fs::read_to_string(dir.join(".gatekit/LICENSE"))
                        .unwrap()
                        .replace("\r\n", "\n"),
                    fs::read_to_string(dir.join("LICENSE"))
                        .unwrap()
                        .replace("\r\n", "\n")
                );
                self.index
                    .push_str("  See the identical MIT text in LICENSE.\n");
            } else {
                self.package(&lock, name, version);
            }
        }
    }

    // The upstream inventory repeats long license texts across hundreds of crates.
    // Retain each association and render identical texts once.
    fn library(&mut self, dir: &Path) {
        let root = run(dir, "rustc", &["--print", "sysroot"]);
        let docs = Path::new(root.trim()).join("share/doc/rust");
        let html = fs::read_to_string(docs.join("COPYRIGHT-library.html")).unwrap();
        let version = run(dir, "rustc", &["--version"]);
        let release = version.split_whitespace().nth(1).unwrap();
        writeln!(
            self.overview,
            "- [Rust standard library {release}](https://doc.rust-lang.org/{release}/std/) — MIT OR Apache-2.0 with component exceptions"
        )
        .unwrap();
        writeln!(self.index,"\n{} — share/doc/rust/COPYRIGHT-library.html\nFull toolchain inventory across platforms. SHA-256 {:x}",version.trim(),Sha256::digest(html.as_bytes())).unwrap();
        for file in [
            "Apache-2.0",
            "MIT",
            "LLVM-exception",
            "Unicode-3.0",
            "BSD-2-Clause",
        ] {
            let path = format!("licenses/{file}.txt");
            self.record(&path, fs::read_to_string(docs.join(&path)).unwrap());
        }
        let doc = Html::parse_document(&html);
        let mut label = None;
        let mut count = 0;
        for el in doc.select(&Selector::parse("h1,h2,h3,p,summary,pre").unwrap()) {
            let text = el.text().collect::<String>();
            match el.value().name() {
                "summary" => label = Some(text),
                "pre" => {
                    self.record(&label.take().unwrap(), text);
                    count += 1;
                }
                _ => {
                    let line = text.trim();
                    if !line.is_empty()
                        && !matches!(
                            line,
                            "Notices:"
                                | "Table of Contents"
                                | "Short version for non-lawyers"
                                | "Longer version"
                        )
                    {
                        writeln!(self.index, "{line}").unwrap();
                    }
                }
            }
        }
        assert!(count > 0 && count == html.matches("<details>").count());
    }
}

pub fn collect(dir: &Path, web: bool) -> Inventory {
    let product = if web {
        "GatePatch catalog"
    } else {
        "GatePatch"
    };
    let mut inventory = Inventory {
        overview: format!("# {product} dependencies\n\n"),
        ..Default::default()
    };
    inventory.graph(dir, web);
    inventory.library(dir);
    inventory
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_texts_keep_both_references() {
        let mut inventory = Inventory::default();
        inventory.record("a", "Permission is hereby granted\r\n".into());
        inventory.record("b", "Permission is hereby granted".into());
        let document = inventory.finish();
        assert!(document.contains("a [1]\n  b [1]"));
        assert_eq!(document.matches("Permission is hereby granted").count(), 1);
    }
}
