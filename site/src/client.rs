#[path = "gallery.rs"]
mod gallery;
use super::*;
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{window, *};
fn win() -> Window {
    window().unwrap()
}
fn doc() -> Document {
    win().document().unwrap()
}
fn el(id: &str) -> HtmlElement {
    doc().get_element_by_id(id).unwrap().unchecked_into()
}
fn input() -> HtmlInputElement {
    el("q").unchecked_into()
}
fn on(name: &str, f: impl FnMut(Event) + 'static) {
    let cb = Closure::<dyn FnMut(Event)>::new(f);
    doc()
        .add_event_listener_with_callback(name, cb.as_ref().unchecked_ref())
        .unwrap();
    cb.forget();
}
struct App {
    data: Vec<Patch>,
    home: bool,
    tag: RefCell<String>,
}
impl App {
    fn refresh(&self) {
        let q = input().value();
        let tag = self.tag.borrow();
        let (n, rows) = render(&self.data, &q, &tag);
        el("results").set_inner_html(&rows);
        el("count").set_inner_text(&format!("{n} {}", if n == 1 { "patch" } else { "patches" }));
        let params = UrlSearchParams::new().unwrap();
        if !q.is_empty() {
            params.set("q", &q)
        }
        if !tag.is_empty() {
            params.set("tag", &tag)
        }
        let suffix = if q.is_empty() && tag.is_empty() {
            String::new()
        } else {
            format!("?{}", String::from(params.to_string()))
        };
        el("reset").set_hidden(suffix.is_empty());
        if self.home {
            let path = win().location().pathname().unwrap() + &suffix;
            let _ =
                win()
                    .history()
                    .unwrap()
                    .replace_state_with_url(&JsValue::NULL, "", Some(&path));
            if let Ok(Some(store)) = win().session_storage() {
                let _ = store.set_item(&win().location().pathname().unwrap(), &path);
            }
            let buttons = doc().query_selector_all("nav.filters a").unwrap();
            for i in 0..buttons.length() {
                let a: Element = buttons.item(i).unwrap().unchecked_into();
                a.set_attribute(
                    "aria-current",
                    if a.get_attribute("data-tag").unwrap() == *tag {
                        "true"
                    } else {
                        "false"
                    },
                )
                .unwrap();
            }
        } else {
            el("all")
                .set_attribute("href", &format!("./{suffix}"))
                .unwrap();
            let tags = doc().query_selector_all("#results .tag").unwrap();
            for i in 0..tags.length() {
                let a: HtmlAnchorElement = tags.item(i).unwrap().unchecked_into();
                let p = UrlSearchParams::new_with_str(&a.search()).unwrap();
                p.set("q", &q);
                a.set_search(&String::from(p.to_string()));
            }
            el("panel").set_hidden(q.is_empty());
        }
    }
}
#[wasm_bindgen(start)]
pub fn start() {
    gallery::install();
    typeset();
    let home = doc().get_element_by_id("panel").is_none();
    let params = UrlSearchParams::new_with_str(&win().location().search().unwrap()).unwrap();
    let Ok(data) = serde_json::from_str(&el("index").text_content().unwrap()) else {
        return;
    };
    let app = Rc::new(App {
        data,
        home,
        tag: RefCell::new(params.get("tag").unwrap_or_default()),
    });
    // Static links must open the file itself on disk. Keep directory URLs on Pages.
    let links = doc()
        .query_selector_all(r#"a[href*="index.html"]:not([href*=":"])"#)
        .unwrap();
    for i in 0..links.length() {
        let a: HtmlAnchorElement = links.item(i).unwrap().unchecked_into();
        if let Some(path) = a.pathname().strip_suffix("/index.html") {
            a.set_pathname(&format!("{path}/"));
        }
    }
    if let Ok(Some(meta)) = doc().query_selector("article .meta[data-uid]")
        && let Some(uid) = meta.get_attribute("data-uid")
        && let Some(patch) = app.data.iter().find(|p| p.uid == uid)
    {
        meta.set_outer_html(&patch.meta(&[]));
    }
    if home {
        input().set_value(&params.get("q").unwrap_or_default());
    } else if let Ok(Some(s)) = win().session_storage() {
        let a: HtmlAnchorElement = el("patches").unchecked_into();
        if let Ok(Some(url)) = s.get_item(&a.pathname())
            && url.starts_with(&format!("{}?", a.pathname()))
        {
            a.set_href(&url)
        }
    }
    let a = app.clone();
    on("input", move |event| {
        if event.target().is_some_and(|t| t == input().into()) {
            a.refresh();
        }
    });
    let a = app.clone();
    on("click", move |e| {
        let Some(t) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return;
        };
        if let Ok(Some(b)) = t.closest(".copy") {
            let id = b.get_attribute("data-id").unwrap();
            wasm_bindgen_futures::spawn_local(async move {
                let ok = wasm_bindgen_futures::JsFuture::from(
                    win().navigator().clipboard().write_text(&id),
                )
                .await
                .is_ok();
                let status = el("status");
                status.set_inner_text(if ok {
                    "UID copied"
                } else {
                    "Copy unavailable. Select the UID manually."
                });
                let cb = Closure::once_into_js(move || status.set_inner_text(""));
                let _ = win().set_timeout_with_callback_and_timeout_and_arguments_0(
                    cb.unchecked_ref(),
                    1900,
                );
            });
            return;
        }
        if t.id() == "reset" {
            input().set_value("");
            a.tag.borrow_mut().clear();
            a.refresh();
            let _ = input().focus();
            return;
        }
        if a.home {
            if let Ok(Some(b)) = t.closest(".tag") {
                let tag = b
                    .get_attribute("href")
                    .unwrap()
                    .trim_start_matches("?tag=")
                    .to_owned();
                e.prevent_default();
                let same = *a.tag.borrow() == tag;
                *a.tag.borrow_mut() = if same { String::new() } else { tag };
                a.refresh();
                win().scroll_to_with_x_and_y(0., 0.);
            }
        } else if t.closest("#search").unwrap().is_none() {
            el("panel").set_hidden(true)
        }
    });
    on("focusin", move |e| {
        if !home
            && e.target().unwrap().unchecked_into::<Element>().id() == "q"
            && !input().value().is_empty()
        {
            el("panel").set_hidden(false)
        }
    });
    let a = app.clone();
    on("keydown", move |e| {
        let k = e.unchecked_into::<KeyboardEvent>();
        if k.alt_key() || k.ctrl_key() || k.meta_key() || k.is_composing() {
            return;
        }
        let target = k.target().unwrap().unchecked_into::<Element>();
        if doc().query_selector(".pswp").unwrap().is_some() {
            return;
        }
        let typing = target.id() == "q";
        let key = k.key();
        if key == "/"
            && !typing
            && target
                .closest("input,textarea,[contenteditable]")
                .unwrap()
                .is_none()
        {
            k.prevent_default();
            let _ = input().focus();
            return;
        }
        if key == "Escape" {
            if !home {
                el("panel").set_hidden(true);
                let _ = input().blur();
            } else if typing || target.class_list().contains("hit") {
                k.prevent_default();
                input().set_value("");
                a.refresh();
                let _ = input().focus();
            }
            return;
        }
        if (!typing && !target.class_list().contains("hit")) || (!home && el("panel").hidden()) {
            return;
        }
        let hits = doc().query_selector_all(".hit").unwrap();
        if hits.length() == 0 {
            return;
        }
        let current =
            (0..hits.length()).find(|i| hits.item(*i).unwrap().is_same_node(Some(&target)));
        let next = match key.as_str() {
            "Enter" if typing => {
                hits.item(0)
                    .unwrap()
                    .unchecked_into::<HtmlElement>()
                    .click();
                return;
            }
            "ArrowDown" => current.map_or(0, |i| (i + 1) % hits.length()),
            "ArrowUp" if !typing => {
                if current == Some(0) {
                    let _ = input().focus();
                    return;
                }
                current.unwrap() - 1
            }
            _ => return,
        };
        k.prevent_default();
        let _ = hits
            .item(next)
            .unwrap()
            .unchecked_into::<HtmlElement>()
            .focus();
    });
    app.refresh();
    el("search").set_hidden(false);
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace=katex,js_name=render,catch)]
    fn render_math(tex: &str, node: &Element, options: &js_sys::Object) -> Result<(), JsValue>;
}
fn typeset() {
    let nodes = doc().query_selector_all(".equation").unwrap();
    for i in 0..nodes.length() {
        let node: Element = nodes.item(i).unwrap().unchecked_into();
        let opts = js_sys::Object::new();
        for (key, value) in [
            ("displayMode", node.local_name() == "div"),
            ("throwOnError", false),
            ("trust", false),
        ] {
            js_sys::Reflect::set(&opts, &key.into(), &value.into()).unwrap();
        }
        let tex = node.text_content().unwrap_or_default();
        if render_math(&tex, &node, &opts).is_err() {
            node.set_text_content(Some(&tex))
        }
    }
}
