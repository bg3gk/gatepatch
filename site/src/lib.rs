use serde::{Deserialize, Serialize};
use std::fmt::Write;
#[cfg(target_arch = "wasm32")]
mod client;
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub uid: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub body: String,
}
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
pub fn label(s: &str) -> &str {
    match s {
        "render" => "Rendering",
        "ui" => "Interface",
        "photomode" => "Photo Mode",
        "saves" => "Saves",
        _ => s,
    }
}
fn words(s: &str) -> Vec<&str> {
    s.split([' ', '-', '_', '\t'])
        .filter(|s| !s.is_empty())
        .collect()
}
fn mark(s: &str, w: &[&str]) -> String {
    let lower = s.to_ascii_lowercase();
    let mut out = String::new();
    let mut pos = 0;
    while pos < s.len() {
        let Some((i, n)) = w
            .iter()
            .filter_map(|x| lower[pos..].find(x).map(|i| (i, x.len())))
            .min_by_key(|&(i, n)| (i, std::cmp::Reverse(n)))
        else {
            break;
        };
        let start = pos + i;
        out += &esc(&s[pos..start]);
        pos = start + n;
        write!(out, "<mark>{}</mark>", esc(&s[start..pos])).unwrap();
    }
    out + &esc(&s[pos..])
}
impl Patch {
    pub fn meta(&self, w: &[&str]) -> String {
        let uid = &self.uid;
        if !cfg!(target_arch = "wasm32") {
            let mut html = format!(r#"<div class=meta data-uid="{uid}"><code>{uid}</code>"#);
            for tag in &self.tags {
                write!(html, "<span class=tag>{}</span>", esc(label(tag))).unwrap();
            }
            return html + "</div>";
        }
        let tags = self
            .tags
            .iter()
            .map(|t| {
                let name = label(t);
                let display = if w
                    .iter()
                    .any(|word| t.contains(word) && !name.to_ascii_lowercase().contains(word))
                {
                    format!("<mark>{}</mark>", esc(name))
                } else {
                    mark(name, w)
                };
                format!("<a class=tag href=\"?tag={t}\">{display}</a>")
            })
            .collect::<String>();
        format!(
            r#"<div class=meta><button class=copy data-id="{uid}" aria-label="Copy UID {uid}" title="Copy UID"><code>{}</code><svg aria-hidden="true" width="15" height="15" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="6" y="6" width="10" height="10" rx="2"/><path d="M3 12H2V2H12V4"/></svg></button>{tags}</div>"#,
            mark(uid, w)
        )
    }
    fn rank(&self, q: &str, w: &[&str]) -> Option<(u8, usize, Option<usize>)> {
        let tags = self
            .tags
            .iter()
            .map(|t| format!("{t} {}", label(t)))
            .collect::<Vec<_>>()
            .join(" ");
        let fields = [&self.uid, &self.title, &self.description, &tags, &self.body]
            .map(|s| s.to_ascii_lowercase());
        let mut worst = 0;
        let mut total = 0;
        let mut hit = None;
        for x in w {
            let i = fields.iter().position(|s| s.contains(x))?;
            if i == 4 && hit.is_none() {
                hit = fields[i].find(x)
            }
            worst = worst.max(i as u8 + 2);
            total += i;
        }
        Some((
            if q.is_empty() || self.uid == q {
                0
            } else if self.uid.starts_with(&w.join("_")) {
                1
            } else {
                worst
            },
            total,
            hit,
        ))
    }
}
pub fn render(data: &[Patch], query: &str, tag: &str) -> (usize, String) {
    let q = query.trim().to_ascii_lowercase();
    let w = words(&q);
    let mut rows = data
        .iter()
        .filter(|f| tag.is_empty() || f.tags.iter().any(|t| t == tag))
        .filter_map(|f| f.rank(&q, &w).map(|r| (r, f)))
        .collect::<Vec<_>>();
    rows.sort_by_key(|((a, b, _), _)| (*a, *b));
    let mut html = String::new();
    for ((_, _, offset), f) in &rows {
        let mut snippet = String::new();
        if let Some(i) = offset {
            let start = f.body[..*i]
                .rmatch_indices(' ')
                .nth(9)
                .map_or(0, |(i, _)| i + 1);
            let end = f.body[*i..]
                .match_indices(' ')
                .nth(15)
                .map_or(f.body.len(), |(j, _)| i + j);
            let sentence_start = f.body[..*i].rfind(". ").map_or(0, |j| j + 2);
            let sentence_end = f.body[*i..].find(". ").map_or(f.body.len(), |j| i + j + 1);
            let start = start.max(sentence_start);
            let end = end.min(sentence_end);
            snippet = format!(
                "<blockquote>{}{}{}</blockquote>",
                if start > sentence_start { "… " } else { "" },
                mark(&f.body[start..end], &w),
                if end < sentence_end { " …" } else { "" }
            );
        }
        let file = if cfg!(target_arch = "wasm32") {
            ""
        } else {
            "index.html"
        };
        write!(html,r#"<section><h2><a class=hit href="patches/{}/{file}">{}</a></h2><p>{}</p>{snippet}{}</section>"#,f.uid,mark(&f.title,&w),mark(&f.description,&w),f.meta(&w)).unwrap();
    }
    if rows.is_empty() {
        html="<section><h2>No matching patches</h2><p>Try fewer words or <a href=\"./\">clear search and filters</a>.</p></section>".into()
    }
    (rows.len(), html)
}
