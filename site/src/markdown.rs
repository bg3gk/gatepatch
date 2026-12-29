use super::*;
use comrak::{
    Arena, Options, format_html_with_plugins,
    nodes::{NodeHtmlBlock, NodeValue},
    options::Plugins,
    parse_document,
    plugins::syntect::SyntectAdapter,
};
use scraper::Html;
use std::sync::LazyLock;
static SYNTAX: LazyLock<SyntectAdapter> = LazyLock::new(|| SyntectAdapter::new(None));

fn formula(expr: &str, display: bool) -> String {
    let tex = esc(expr.trim());
    if display {
        format!(r#"<div class="equation">{tex}</div>"#)
    } else {
        format!(r#"<span class="equation">{tex}</span>"#)
    }
}
fn resolve(source: &str, value: &str, link: bool) -> String {
    if link
        && ["https://", "http://", "mailto:"]
            .iter()
            .any(|scheme| value.starts_with(scheme))
    {
        url::Url::parse(value).expect("Invalid external link");
        return value.into();
    }
    let (path, fragment) = value.split_once('#').unwrap_or((value, ""));
    let mut parts: Vec<_> = source.split('/').collect();
    if !path.is_empty() {
        parts.pop();
        for part in path.split('/') {
            match part {
                "." => (),
                ".." => {
                    parts
                        .pop()
                        .unwrap_or_else(|| panic!("{source}: outside repository: {value}"));
                }
                _ => {
                    assert!(
                        !part.is_empty()
                            && part
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                        "{source}: invalid path {value}"
                    );
                    parts.push(part)
                }
            }
        }
    }
    (match parts.as_slice() {
        ["README.md"] if link => "install/index.html".to_owned(),
        ["site", "mission.md"] if link => "mission/index.html".to_owned(),
        ["src", "patches", uid, "README.md"] if link => format!("patches/{uid}/index.html"),
        ["src", "patches", uid, "media", file]
            if source == format!("src/patches/{uid}/README.md") && fragment.is_empty() =>
        {
            format!("patches/{uid}/media/{file}")
        }
        _ => panic!("{source}: unknown local resource {value}"),
    }) + &if fragment.is_empty() {
        String::new()
    } else {
        format!("#{fragment}")
    }
}
pub fn md(text: &str, source: &str) -> (String, String) {
    let mut opts = Options::default();
    let ext = &mut opts.extension;
    ext.strikethrough = true;
    ext.table = true;
    ext.autolink = true;
    ext.tasklist = true;
    ext.footnotes = true;
    ext.alerts = true;
    ext.shortcodes = true;
    ext.header_id_prefix = Some("".into());
    ext.header_id_prefix_in_href = true;
    ext.math_dollars = true;
    ext.math_code = true;
    ext.math_dollars_block = true;
    opts.render.r#unsafe = true;
    opts.render.tasklist_classes = true;
    let arena = Arena::new();
    let root = parse_document(&arena, text, &opts);
    for node in root.descendants() {
        let mut data = node.data_mut();
        let v = match &data.value {
            NodeValue::MathBlock(m) => {
                NodeValue::HtmlBlock(NodeHtmlBlock::new(formula(&m.literal, true)))
            }
            NodeValue::Math(m) => NodeValue::HtmlInline(formula(&m.literal, m.display_math)),
            NodeValue::CodeBlock(c) if c.info == "math" => {
                NodeValue::HtmlBlock(NodeHtmlBlock::new(formula(&c.literal, true)))
            }
            NodeValue::CodeBlock(c) if c.info == "mermaid" => NodeValue::HtmlBlock(
                NodeHtmlBlock::new(format!("<pre class=\"mermaid\">{}</pre>", esc(&c.literal))),
            ),
            _ => continue,
        };
        data.value = v;
    }
    let mut plugins = Plugins::default();
    plugins.render.codefence_syntax_highlighter = Some(&*SYNTAX);
    let mut rendered = String::new();
    format_html_with_plugins(root, &opts, &mut rendered, &plugins).unwrap();
    let source = source.to_owned();
    let html = ammonia::Builder::default()
        .add_tags([
            "details", "summary", "kbd", "input", "sub", "sup", "video", "audio", "source",
            "picture", "section",
        ])
        .add_generic_attributes([
            "class",
            "id",
            "aria-label",
            "aria-hidden",
            "role",
            "align",
            "title",
        ])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .add_tag_attributes("details", ["open"])
        .add_tag_attributes("video", ["src", "controls", "preload", "poster"])
        .add_tag_attributes("audio", ["src", "controls", "preload"])
        .add_tag_attributes("source", ["src", "type", "srcset", "media"])
        .add_tag_attributes("img", ["width", "height", "loading", "srcset"])
        .link_rel(None)
        .attribute_filter(move |_, key, value| {
            Some(match key {
                "href" | "src" | "poster" => resolve(&source, value, key == "href").into(),
                "srcset" => value
                    .split(',')
                    .map(|candidate| {
                        let mut words = candidate.split_ascii_whitespace();
                        let mut url = resolve(&source, words.next().expect("Empty srcset"), false);
                        if let Some(scale) = words.next() {
                            assert!(
                                scale
                                    .strip_suffix(['w', 'x'])
                                    .and_then(|s| s.parse::<f32>().ok())
                                    .is_some_and(|n| n > 0.)
                                    && words.next().is_none(),
                                "Invalid srcset {candidate}"
                            );
                            url.push(' ');
                            url.push_str(scale);
                        }
                        url
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
                    .into(),
                _ => value.into(),
            })
        })
        .clean(&rendered)
        .to_string();
    let tree = Html::parse_fragment(&html);
    let visible = tree
        .root_element()
        .text()
        .flat_map(|s| s.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ");
    (
        visible,
        html.replace("<pre class=\"mermaid\">", "<pre class=\"mermaid\">---\nconfig:\n  theme: dark\n  themeVariables:\n    darkMode: true\n    background: '#1b1e21'\n---\n"),
    )
}

#[cfg(test)]
mod tests {

    fn md(text: &str) -> (String, String) {
        super::md(text, "src/patches/sample/README.md")
    }
    #[test]
    fn diagram_theme_stays_out_of_search() {
        let (text, html) = md("```mermaid\nflowchart LR\nA[Open camera] --> B[Save]\n```");
        assert!(html.contains("themeVariables"));
        assert!(text.contains("Open camera"));
        assert!(!text.contains("themeVariables"));
    }

    #[test]
    fn github_article() {
        let (_, html) = md(r#"## Sample

> [!WARNING]
> Keep this.

- [x] **Done**
    - ~~Removed~~

<details><summary>More</summary>

| Action | Key |
| --- | --- |
| Try | <kbd>Enter</kbd> |

</details>

Inline $x$ and a note.[^a]

$$
a+b
$$

```math
x^2
```

```mermaid
flowchart LR
A --> B
```

```rust
fn main() {}
```

[^a]: Extra detail.

<script>alert(1)</script>
"#);
        for tag in [
            "<table>",
            "<del>",
            "<details>",
            "<summary>",
            "<kbd>",
            "checkbox",
            "markdown-alert-warning",
            "footnote",
            "class=\"mermaid\"",
            "language-rust",
            "syntax-highlighting",
        ] {
            assert!(html.contains(tag), "{tag} missing from {html}");
        }
        assert_eq!(html.matches("class=\"equation\"").count(), 3);
        assert!(!html.contains("<script"));
    }
}
