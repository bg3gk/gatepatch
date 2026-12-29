use client::*;
mod assets;
mod catalog;
mod markdown;
mod media;
mod notices;
use markdown::md;
use notices::FILE as CLIENT_NOTICES;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
    process::Command,
};

const DEFAULT_URL: &str = "https://bg3gk.github.io/gatepatch/";
fn build(product: &Path, root: &Path, origin: &str, mut inventory: notices::Inventory) {
    let overview = fs::read_to_string(product.join("site").join(CLIENT_NOTICES)).unwrap();
    assert!(
        !overview.trim().is_empty() && overview == inventory.overview,
        "Stale {CLIENT_NOTICES}"
    );
    fs::copy(product.join("LICENSE"), root.join("LICENSE")).unwrap();
    let items = catalog::articles(product, root);
    let mut pages = BTreeMap::new();
    let data = items.iter().map(|(f, _)| f.clone()).collect::<Vec<_>>();
    let total = data.len();
    let index = serde_json::to_string(&data)
        .unwrap()
        .replace('<', "\\u003c");

    let mut page = |path: &str, title: &str, desc: &str, body: String| {
        let home = path.is_empty();
        let base = "../".repeat(path.matches('/').count());
        let base = if home { "./" } else { &base };
        let search = r#"<div id=search hidden><div class=field><svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/></svg><input id=q type=search aria-label="Search patches" placeholder="Search by symptom, name or UID" autocomplete=off><kbd>/</kbd><button id=reset hidden>Reset</button></div>"#;
        let mut filters = String::new();
        if home && data.iter().any(|p| !p.tags.is_empty()) {
            let tags = data
                .iter()
                .flat_map(|f| f.tags.iter())
                .collect::<BTreeSet<_>>();
            filters.push_str("<nav class=filters aria-label=\"Filter by tag\"><a class=tag data-tag=\"\" href=\"?tag=\" aria-current=true>All</a>");
            for t in tags {
                write!(
                    filters,
                    "<a class=tag data-tag=\"{t}\" href=\"?tag={t}\">{}</a>",
                    label(t)
                )
                .unwrap()
            }
            filters.push_str("</nav>");
        }
        let results = format!(
            "<div id=results>{}</div>",
            if home {
                render(&data, "", "").1
            } else {
                String::new()
            }
        );
        let count = "<span id=count aria-live=polite></span>";
        let (top, main) = if home {
            (
                String::new(),
                format!(
                    "<div class=title><h1>Patch catalog</h1>{count}</div><p><a href=\"install/index.html\">Install GatePatch</a> once to get every fix in this catalog.</p>{search}{filters}</div>{results}"
                ),
            )
        } else {
            (
                format!(
                    "{search}<aside id=panel hidden><a href=\"./\" id=all>View results · {count}</a>{results}</aside></div>"
                ),
                format!("<article>{body}</article>"),
            )
        };

        let mut extra = String::new();
        if main.contains("<img ")
            || main.contains("<video")
            || main.contains("<audio")
            || main.contains("class=\"mermaid\"")
        {
            extra.push_str(r#"<link rel=stylesheet href="photoswipe.css"><script defer src="photoswipe.js"></script>"#);
        }
        if main.contains("class=\"mermaid\"") {
            extra.push_str(r#"<script defer src="mermaid.js"></script>"#)
        }
        if main.contains("class=\"equation\"") {
            extra.push_str(
                r#"<link rel=stylesheet href="katex.css"><script defer src="katex.js"></script>"#,
            )
        }
        assert!(
            !title.trim().is_empty() && !desc.trim().is_empty(),
            "Missing metadata for {path}"
        );
        let title = esc(title);
        let kind = if path.starts_with("patches/") {
            "article"
        } else {
            "website"
        };

        let desc = esc(desc);
        let active = |route: &str| {
            if path == route {
                "aria-current=page"
            } else {
                ""
            }
        };
        let catalog = active("");
        let mission = active("mission/");
        let install = active("install/");
        let html = format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><base href="{base}"><title>{title} · GatePatch</title><meta name="description" content="{desc}"><meta property="og:title" content="{title} · GatePatch"><meta property="og:description" content="{desc}"><meta property="og:type" content="{kind}"><link rel="icon" href="gatepatch.svg" type="image/svg+xml" sizes="any">{extra}<link rel=stylesheet href="style.css"><link rel="canonical" href="{origin}{path}"><meta property="og:url" content="{origin}{path}"><script type=module src="client.js"></script></head><body>
<header><div class=bar><a class=brand href="index.html" aria-label="GatePatch"><img src="gatepatch.svg" width=48 height=48 alt=""><span>GatePatch</span></a><nav><a id=patches {catalog} href="index.html">Patches <span class=total>{total}</span></a><a {mission} href="mission/index.html">Mission</a><a {install} href="install/index.html">Installation</a></nav>{top}</div></header>
<main class="{}">{main}</main>
<div role=status id=status></div><script type=application/json id=index>{index}</script></body></html>"#,
            if home { "catalog" } else { "detail" }
        );

        pages.insert(path.to_owned(), html);
    };
    page(
        "",
        "Patch catalog",
        "Search Baldur’s Gate 3 patches by symptom, name or UID.",
        String::new(),
    );
    for (f, html) in items {
        let uid = &f.uid;
        page(
            &format!("patches/{}/", f.uid),
            &f.title,
            &f.description,
            format!(
                "<div class=overview><h1>{}</h1>{}<p class=lead>{}</p><a href=\"https://github.com/bg3gk/gatepatch/tree/main/src/patches/{uid}/\">View source</a></div><div class=markdown>{html}</div>",
                esc(&f.title),
                f.meta(&[]),
                esc(&f.description)
            ),
        );
    }

    let copy = fs::read_to_string(product.join("site/mission.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let (intro, content) = copy.split_once("\n\n").unwrap();
    let (_, mission) = md(content, "site/mission.md");
    let lead = esc(intro);
    page(
        "mission/",
        "Mission",
        intro,
        format!(
            r#"<div class=overview><h1>Mission</h1><p class=lead>{lead}</p></div><div class=markdown>{mission}<p><a href="{CLIENT_NOTICES}">Third-party licenses</a></p></div>"#
        ),
    );

    let guide = fs::read_to_string(product.join("README.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let (_, install) = md(
        guide
            .split_once("\n## Install\n")
            .expect("README installation section")
            .1
            .split("\n## Build")
            .next()
            .unwrap(),
        "README.md",
    );
    page(
        "install/",
        "Installation",
        "Install GatePatch in your GateKit profile and check compatibility.",
        format!(
            r#"<div class=overview><h1 id="install">Installation</h1></div><div class=markdown>{install}</div>"#
        ),
    );
    catalog::validate(&pages);
    let mut sitemap = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">"#,
    );
    for (path, html) in &pages {
        let dir = root.join(path);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.html"), html).unwrap();
        write!(sitemap, "<url><loc>{origin}{path}</loc></url>").unwrap();
    }
    fs::write(root.join("sitemap.xml"), sitemap + "</urlset>").unwrap();
    assets::prepare(root, &pages, &mut inventory);
    fs::write(root.join(CLIENT_NOTICES), inventory.finish()).unwrap();
}

fn main() {
    assert!(
        Path::new("mission.md").is_file(),
        "Run from the site directory"
    );
    let origin = std::env::var("SITE_URL").unwrap_or_else(|_| DEFAULT_URL.into());
    let url = url::Url::parse(&origin).unwrap();
    assert!(
        matches!(url.scheme(), "https" | "http")
            && origin.ends_with('/')
            && url.as_str() == origin
            && !origin.contains(['?', '#', '&', '"', '<', '>', '@']),
        "Expected a site URL with trailing slash"
    );
    let stage = tempfile::tempdir_in(".").unwrap();
    let root = stage.path();
    assets::client(root);
    build(
        Path::new(".."),
        root,
        &origin,
        notices::collect(Path::new("."), true),
    );
    let bytes = assets::size(root);
    assert!(
        bytes <= 1_000_000_000,
        "Pages: {bytes} bytes, reduce publication below 1 GB"
    );
    let out = Path::new("public");
    if out.exists() {
        assert!(
            out.symlink_metadata().unwrap().is_dir() && out.join("sitemap.xml").is_file(),
            "Unexpected public directory"
        );
        fs::remove_dir_all(out).unwrap();
    }
    fs::rename(root, out).unwrap();
    println!("Built {origin} in site/public ({bytes} bytes)");
}
#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn order_is_stable_across_fields() {
        let mut data = Vec::new();
        for i in (0..7).rev() {
            let mut f: Patch =
                serde_yaml::from_str("uid: unrelated\ntitle: Test\ndescription: Text").unwrap();
            match i {
                0 => f.uid = "hdr_support".into(),
                1 => f.uid = "hdr_support_extra".into(),
                2 => f.uid = "demo_hdr_support".into(),
                3 => f.title = "HDR Support".into(),
                4 => f.description = "hdr_support".into(),
                5 => f.tags = vec!["hdr".into(), "support".into()],
                _ => f.body = "HDR Support".into(),
            }
            if i > 2 {
                f.uid = format!("case{i}");
            }
            data.push(f);
        }
        let (n, html) = render(&data, "HDR_SUPPORT", "");
        assert_eq!(n, 7);
        let expected = [
            "hdr_support",
            "hdr_support_extra",
            "demo_hdr_support",
            "case3",
            "case4",
            "case5",
            "case6",
        ];
        let order = expected.map(|id| html.find(&format!("patches/{id}/")).unwrap());
        assert!(order.windows(2).all(|p| p[0] < p[1]));
    }
}

#[cfg(test)]
mod tests;
