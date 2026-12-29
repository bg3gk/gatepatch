use super::*;
use scraper::{ElementRef, Html, Selector};

fn select<'a>(tree: &'a Html, query: &str) -> Vec<ElementRef<'a>> {
    tree.select(&Selector::parse(query).unwrap()).collect()
}

fn checked(dir: &Path, name: &str, directory: bool) -> std::path::PathBuf {
    let entry = fs::read_dir(dir)
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.file_name() == name)
        .unwrap_or_else(|| panic!("Missing or miscapitalized {}/{name}", dir.display()));
    let kind = entry.file_type().unwrap();
    assert!(
        if directory {
            kind.is_dir()
        } else {
            kind.is_file()
        },
        "Expected regular path: {}",
        entry.path().display()
    );
    entry.path()
}

pub fn articles(product: &Path, root: &Path) -> Vec<(Patch, String)> {
    let dir = checked(&checked(product, "src", true), "patches", true);
    let modules = fs::read_to_string(checked(&dir, "mod.rs", false)).unwrap();
    let mut ids = BTreeSet::new();
    for item in syn::parse_file(&modules).unwrap().items {
        if let syn::Item::Mod(m) = item {
            assert!(
                m.content.is_none() && m.attrs.iter().all(|a| a.path().is_ident("doc")),
                "Use unconditional file modules in patches/mod.rs"
            );
            assert!(
                ids.insert(m.ident.to_string()),
                "Duplicate patch module {}",
                m.ident
            );
        }
    }
    for entry in fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            name == "mod.rs" || ids.contains(&name),
            "Unregistered patch {name}"
        );
    }
    ids.into_iter()
        .map(|uid| {
            let folder = checked(&dir, &uid, true);
            checked(&folder, "mod.rs", false);
            let source = format!("src/patches/{uid}/README.md");
            let file = fs::read_to_string(checked(&folder, "README.md", false))
                .unwrap()
                .replace("\r\n", "\n");
            let (header, body) = file
                .strip_prefix("---\n")
                .and_then(|s| s.split_once("\n---\n"))
                .unwrap_or_else(|| panic!("{source}: missing YAML front matter"));
            let fields: serde_yaml::Value = serde_yaml::from_str(header).unwrap();
            assert!(
                fields.get("body").is_none(),
                "{source}: body belongs below front matter"
            );
            let mut patch: Patch =
                serde_yaml::from_str(header).unwrap_or_else(|e| panic!("{source}: {e}"));
            assert_eq!(uid, patch.uid, "{source}: mismatched UID");
            assert!(
                !patch.title.trim().is_empty()
                    && !patch.description.trim().is_empty()
                    && uid
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    && patch.tags.iter().all(|t| !t.is_empty()
                        && t.bytes().all(|b| b.is_ascii_lowercase()
                            || b.is_ascii_digit()
                            || b"_-".contains(&b)))
                    && patch.tags.iter().collect::<BTreeSet<_>>().len() == patch.tags.len(),
                "{source}: invalid metadata"
            );
            let body = body
                .trim()
                .strip_prefix(&format!("# {}\n", patch.title))
                .unwrap_or(body);
            // GitHub readers may need a link to Pages when inline AVIF is unavailable.
            let body = body.trim();
            let body = body
                .split_once('\n')
                .filter(|(line, _)| {
                    line.starts_with('[')
                        && line.ends_with(&format!("]({DEFAULT_URL}patches/{uid}/)"))
                })
                .map_or(body, |(_, rest)| rest);
            let (plain, html) = md(body, &source);
            assert!(!plain.is_empty(), "{source}: missing article");
            patch.body = plain;
            let html = stage(&folder, root, &uid, html);
            (patch, html)
        })
        .collect()
}

fn stage(folder: &Path, root: &Path, uid: &str, html: String) -> String {
    let tree = Html::parse_fragment(&html);
    let mut html = tree.root_element().inner_html();
    let mut files = BTreeMap::new();
    for e in select(&tree, "[src],[poster],[href],[srcset]") {
        let candidates = e
            .attr("srcset")
            .into_iter()
            .flat_map(|list| list.split(','))
            .map(|item| item.split_ascii_whitespace().next().unwrap());
        for path in ["src", "poster", "href"]
            .iter()
            .filter_map(|key| e.attr(key))
            .chain(candidates)
        {
            if let Some(file) = path.strip_prefix(&format!("patches/{uid}/media/")) {
                let poster = e.attr("poster") == Some(path);
                let ext = file.rsplit('.').next().unwrap();
                assert!(
                    match (poster, e.value().name()) {
                        (true, _) => ext == "avif",
                        (_, "img") => matches!(ext, "svg" | "avif"),
                        (_, "video") => ext == "webm",
                        (_, "audio") => ext == "opus",
                        (_, "source") if e.attr("srcset").is_some() =>
                            matches!(ext, "svg" | "avif"),
                        (_, "source") => matches!(ext, "webm" | "opus"),
                        _ => true,
                    },
                    "{path}: wrong media type"
                );
                *files.entry(file).or_insert(false) |= poster;
            }
        }
    }
    for e in select(&tree, "video,audio") {
        assert!(
            e.attr("controls").is_some()
                && matches!(e.attr("preload"), Some("none" | "metadata"))
                && e.attr("aria-label").is_some_and(|s| !s.trim().is_empty())
                && (e.attr("src").is_some()
                    || e.select(&Selector::parse("source[src]").unwrap())
                        .next()
                        .is_some())
                && (e.value().name() == "audio" || e.attr("poster").is_some()),
            "{uid}: supply controls, preload=none or metadata, aria-label, source and video poster"
        );
    }
    let mut dimensions = BTreeMap::new();
    if fs::read_dir(folder).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case("media")
    }) || !files.is_empty()
    {
        let dir = checked(folder, "media", true);
        let mut total = 0;
        for file in fs::read_dir(&dir).unwrap() {
            let name = file.unwrap().file_name().into_string().unwrap();
            assert!(
                files.contains_key(name.as_str()),
                "{uid}: unused export {name}"
            );
        }
        for (file, poster) in files {
            let path = checked(&dir, file, false);
            let dest = format!("patches/{uid}/media/{file}");
            if let Some(size) = media::check(&path, poster) {
                dimensions.insert(dest.clone(), size);
            }
            let out = root.join(dest);
            fs::create_dir_all(out.parent().unwrap()).unwrap();
            total += fs::copy(path, out).unwrap();
        }
        media::total(folder, total);
    }
    // Only two linked stills in a single data row constitute a comparison.
    for (i, table) in select(&tree, "table").into_iter().enumerate() {
        let cells = |q| {
            table
                .select(&Selector::parse(q).unwrap())
                .collect::<Vec<_>>()
        };
        let labels = cells("thead th");
        let photos = cells("tbody td > a:only-child > img:only-child");
        if labels.len() != 2
            || photos.len() != 2
            || cells("tbody tr").len() != 1
            || cells("tbody td").len() != 2
            || cells("tbody td")
                .iter()
                .any(|td| td.text().any(|t| !t.trim().is_empty()))
            || photos.iter().any(|img| {
                img.attr("src").is_none_or(|p| {
                    !p.ends_with(".avif")
                        || ElementRef::wrap(img.parent().unwrap())
                            .unwrap()
                            .attr("href")
                            != Some(p)
                })
            })
        {
            continue;
        }
        let mut pair = String::from("<div class=pair role=group aria-label=\"Compare images\">");
        for (j, img) in photos.iter().enumerate() {
            let path = img.attr("src").unwrap();
            let (w, h) = dimensions[path];
            let label = esc(&labels[j].text().collect::<String>());
            let alt = esc(img.attr("alt").unwrap_or(""));
            let checked = if j == 0 { "checked" } else { "" };
            write!(pair,r#"<input type=radio name="pair-{i}" id="pair-{i}-{j}" {checked}><label for="pair-{i}-{j}">{label}</label><a class="zoom" href="{path}" title="View in gallery"><img loading=lazy width={w} height={h} src="{path}" alt="{alt}"></a>"#).unwrap();
        }
        let original = table.html();
        assert!(
            html.contains(&original),
            "{uid}: comparison table serialization"
        );
        html = html.replacen(&original, &(pair + "</div>"), 1);
    }
    html
}

pub fn validate(pages: &BTreeMap<String, String>) {
    let mut anchors = BTreeMap::from([(CLIENT_NOTICES.to_owned(), BTreeSet::new())]);
    let mut links = Vec::new();
    for (path, html) in pages {
        let doc = Html::parse_document(html);
        let mut ids = BTreeSet::new();
        for node in select(&doc, "[id]") {
            let id = node.attr("id").unwrap();
            assert!(ids.insert(id.to_owned()), "{path}: duplicate id {id}");
        }
        anchors.insert(format!("{path}index.html"), ids);
        for node in select(&doc, "a[href]") {
            let href = node.attr("href").unwrap();
            if !(["http://", "https://", "mailto:"]
                .iter()
                .any(|s| href.starts_with(s))
                || href.starts_with('?')
                || href == "./"
                || href.starts_with(&format!("{path}media/")))
            {
                links.push((path, href.to_owned()));
            }
        }
    }
    for (path, href) in links {
        let (target, fragment) = href.split_once('#').unwrap_or((&href, ""));
        assert!(
            anchors
                .get(target)
                .is_some_and(|ids| fragment.is_empty() || ids.contains(fragment)),
            "{path}: broken link {href}"
        );
    }
}
