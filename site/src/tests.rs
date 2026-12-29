use super::*;
use std::panic::catch_unwind;

const ARTICLE: &str = "---\nuid: sample\ntitle: A sample\ndescription: Quick guide\ntags: [ui]\n---\n\n## Details\n\nSearchable words.";

fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("src/patches");
    fs::create_dir_all(dir.join("sample")).unwrap();
    fs::write(dir.join("mod.rs"), "pub(crate) mod sample;").unwrap();
    fs::write(dir.join("sample/mod.rs"), "").unwrap();
    fs::write(dir.join("sample/README.md"), ARTICLE).unwrap();
    tmp
}

#[test]
fn catalog_ships_and_links_the_client_notices() {
    let tmp = fixture();
    let product = tmp.path();
    let site = product.join("site");
    let out = product.join("public");
    fs::create_dir(&site).unwrap();
    fs::create_dir(&out).unwrap();
    fs::write(site.join("mission.md"), "Mission\n\nDetails").unwrap();
    fs::write(product.join("README.md"), "# Sample\n\n## Install\n\nSteps").unwrap();
    fs::write(product.join("LICENSE"), "Project MIT").unwrap();
    let generate = || {
        let mut inventory = notices::Inventory::default();
        inventory.overview.push_str("# Sample dependencies\n");
        build(product, &out, DEFAULT_URL, inventory);
    };
    let source = site.join(CLIENT_NOTICES);
    fs::write(&source, "  \n").unwrap();
    assert!(catch_unwind(generate).is_err());
    fs::write(&source, "Stale").unwrap();
    assert!(catch_unwind(generate).is_err());
    fs::write(&source, "# Sample dependencies\n").unwrap();
    generate();
    let notices = fs::read_to_string(out.join(CLIENT_NOTICES)).unwrap();
    assert!(notices.starts_with(&fs::read_to_string(source).unwrap()));
    assert!(!notices.contains("PhotoSwipe"));
    assert!(!out.join("photoswipe.js").exists());
    assert_eq!(
        fs::read_to_string(out.join("LICENSE")).unwrap(),
        "Project MIT"
    );
    for (route, base) in [
        ("", "./"),
        ("install", "../"),
        ("mission", "../"),
        ("patches/sample", "../../"),
    ] {
        let html = fs::read_to_string(out.join(route).join("index.html")).unwrap();
        assert!(html.contains(&format!(r#"<base href="{base}">"#)));
        assert_eq!(
            html.matches(r#"href="THIRD_PARTY.md""#).count(),
            usize::from(route == "mission")
        );
        let doc = scraper::Html::parse_document(&html);
        let has = |css| {
            doc.select(&scraper::Selector::parse(css).unwrap())
                .next()
                .is_some()
        };
        assert!(has("#search[hidden] #q"));
        assert!(!has("button.copy"));
        if route.is_empty() {
            assert!(has("#search[hidden] .filters"));
            assert!(has(
                r#".catalog > #results .hit[href="patches/sample/index.html"]"#
            ));
        }
    }
}

#[test]
fn browser_notice_includes_one_link_and_license() {
    let mut inventory = notices::Inventory::default();
    let license = "Copyright Example\nPermission is hereby granted";
    inventory.browser("photoswipe-5.4.4", license.into());
    let document = inventory.finish();
    assert!(document.starts_with("- [PhotoSwipe 5.4.4](https://photoswipe.com/) — MIT"));
    assert_eq!(document.matches("https://photoswipe.com/").count(), 1);
    assert!(document.contains("photoswipe-5.4.4/LICENSE [1]"));
    assert_eq!(document.matches(license).count(), 1);
}

#[test]
fn registration_and_metadata_must_agree() {
    let tmp = fixture();
    let dir = tmp.path().join("src/patches");
    let load = || catalog::articles(tmp.path(), tmp.path());
    let (patch, html) = load().pop().unwrap();
    assert!(!html.contains("<img"));
    let index = [patch];
    for q in ["sample", "guide", "interface", "searchable"] {
        assert_eq!(render(&index, q, "ui").0, 1);
    }
    assert_eq!(render(&index, "words", "render").0, 0);
    assert!(render(&index, "words", "").1.contains("<mark>words</mark>"));
    for bad in [
        "",
        "mod absent;",
        "mod sample; mod sample;",
        "#[path=\"elsewhere.rs\"] mod sample;",
    ] {
        fs::write(dir.join("mod.rs"), bad).unwrap();
        assert!(catch_unwind(load).is_err(), "{bad}");
    }
    fs::write(dir.join("mod.rs"), "mod sample;").unwrap();
    for bad in [
        "uid: other",
        "title: ''",
        "version: 1",
        "fixed_in: test",
        "tags: [ui, ui]",
        "body: hidden",
    ] {
        fs::write(
            dir.join("sample/README.md"),
            ARTICLE.replace("tags: [ui]", bad),
        )
        .unwrap();
        assert!(catch_unwind(load).is_err(), "{bad}");
    }
    fs::remove_file(dir.join("sample/README.md")).unwrap();
    assert!(catch_unwind(load).is_err());
}

#[test]
fn source_relative_routes_and_anchors() {
    let source = "src/patches/sample/README.md";
    let (_, page) = md(
        "## Details\n\n[Same](#details) [Other](../second/README.md#heading) [Install](../../../README.md#install)",
        source,
    );
    let mut pages = BTreeMap::from([
        ("patches/sample/".into(), page),
        (
            "patches/second/".into(),
            "<h2 id=heading>Heading</h2>".into(),
        ),
        ("install/".into(), "<h1 id=install>Installation</h1>".into()),
    ]);
    catalog::validate(&pages);
    pages.insert("patches/second/".into(), "<p>Missing title</p>".into());
    assert!(catch_unwind(|| catalog::validate(&pages)).is_err());
    for bad in [
        "[Escape](../../../../README.md)",
        "[Rust](mod.rs)",
        "![Image](../second/media/image.avif)",
        "[Case](../../../readme.md)",
        "![Escape](media/%2e%2e/secret)",
    ] {
        assert!(catch_unwind(|| md(bad, source)).is_err(), "{bad}");
    }
}

#[test]
fn every_media_reference_is_checked() {
    let tmp = fixture();
    let folder = tmp.path().join("src/patches/sample");
    fs::create_dir(folder.join("media")).unwrap();
    fs::write(
        folder.join("media/icon.svg"),
        "<svg xmlns='http://www.w3.org/2000/svg'/>",
    )
    .unwrap();
    let load = || catalog::articles(tmp.path(), tmp.path());
    for bad in [
        "unused",
        "![Case](media/Icon.svg)",
        r#"<img src="media/icon.svg" srcset="media/icon.svg 1x, media/missing.avif 2x">"#,
        r#"<video controls preload="none" aria-label="Sample" poster="media/missing.avif" src="media/test.webm"></video>"#,
        "[Source](media/../mod.rs)",
    ] {
        fs::write(folder.join("README.md"), format!("{ARTICLE}\n\n{bad}")).unwrap();
        assert!(catch_unwind(load).is_err(), "{bad}");
    }
    fs::write(
        folder.join("README.md"),
        format!("{ARTICLE}\n\n![Icon](media/icon.svg)\n\n| A | B |\n|---|---|\n| Yes | No |"),
    )
    .unwrap();
    let (_, html) = load().pop().unwrap();
    assert!(html.contains("<table>") && !html.contains("class=pair"));
    assert!(tmp.path().join("patches/sample/media/icon.svg").is_file());
}
