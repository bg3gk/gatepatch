use super::*;
use js_sys::{Array, Function, Object, Reflect};

#[wasm_bindgen]
extern "C" {
    type PhotoSwipe;
    #[wasm_bindgen(constructor, catch)]
    fn new(options: &Object) -> Result<PhotoSwipe, JsValue>;
    #[wasm_bindgen(method)]
    fn init(this: &PhotoSwipe);
    #[wasm_bindgen(method)]
    fn on(this: &PhotoSwipe, name: &str, callback: &Function);
    #[wasm_bindgen(method,getter,js_name=currIndex)]
    fn index(this: &PhotoSwipe) -> usize;
}
fn set(obj: &Object, key: &str, value: impl Into<JsValue>) {
    Reflect::set(obj, &key.into(), &value.into()).unwrap();
}
fn slide(node: &Element) -> Option<(Object, String)> {
    let data = Object::new();
    if let Some(img) = node.dyn_ref::<HtmlImageElement>() {
        let width = if img.natural_width() > 0 {
            img.natural_width()
        } else {
            img.get_attribute("width")?.parse().ok()?
        };
        let height = if img.natural_height() > 0 {
            img.natural_height()
        } else {
            img.get_attribute("height")?.parse().ok()?
        };
        if width == 0 || height == 0 {
            return None;
        }
        let url = if img.current_src().is_empty() {
            img.src()
        } else {
            img.current_src()
        };
        set(&data, "src", url);
        set(&data, "width", width);
        set(&data, "height", height);
        set(&data, "alt", img.alt());
        return Some((data, img.alt()));
    }
    if let Some(media) = node.dyn_ref::<HtmlMediaElement>() {
        let url = media.current_src();
        if url.is_empty() {
            return None;
        }
        let tag = node.local_name();
        set(
            &data,
            "html",
            format!(
                "<div class=player><{tag} src=\"{}\" controls></{tag}></div>",
                esc(&url)
            ),
        );
        return Some((data, tag));
    }
    let svg = node.dyn_ref::<Element>()?;
    let url = format!(
        "data:image/svg+xml;charset=utf-8,{}",
        String::from(js_sys::encode_uri_component(
            &XmlSerializer::new().ok()?.serialize_to_string(svg).ok()?
        ))
    );
    let rect = svg.get_bounding_client_rect();
    set(&data, "width", rect.width() * 3.);
    set(&data, "height", rect.height() * 3.);
    set(&data, "src", url);
    Some((data, "Diagram".into()))
}
fn open(target: &Element) -> bool {
    let Ok(Some(clicked)) =
        target.closest(".markdown img,.markdown video,.markdown audio,.mermaid svg")
    else {
        return false;
    };
    if doc().query_selector(".pswp").unwrap().is_some() {
        return false;
    }
    let nodes = doc()
        .query_selector_all(".markdown img,.markdown video,.markdown audio,.mermaid svg")
        .unwrap();
    let slides = Array::new();
    let mut captions = Vec::new();
    let mut selected = None;
    for i in 0..nodes.length() {
        let item: Element = nodes.item(i).unwrap().unchecked_into();
        if let Some((slide, alt)) = slide(&item) {
            if item == clicked {
                selected = Some(slides.length());
            }
            slides.push(&slide);
            captions.push(alt);
        }
    }
    let Some(index) = selected else { return false };
    let options = Object::new();
    set(&options, "dataSource", slides);
    set(&options, "index", index);
    set(&options, "bgOpacity", 1.0);
    set(&options, "showHideAnimationType", "fade");
    set(&options, "mainClass", "gp-viewer");
    set(&options, "loop", false);
    set(&options, "wheelToZoom", true);
    let Ok(viewer) = PhotoSwipe::new(&options) else {
        return false;
    };
    let shared: PhotoSwipe = viewer.clone().unchecked_into();
    let update = Closure::<dyn FnMut()>::new(move || {
        let Some(title) = captions.get(shared.index()) else {
            return;
        };
        if let Some(toolbar) = doc().query_selector(".pswp__top-bar").unwrap() {
            let caption = toolbar
                .query_selector(".caption")
                .unwrap()
                .unwrap_or_else(|| {
                    let c = doc().create_element("div").unwrap();
                    c.set_class_name("caption");
                    c.set_attribute("aria-live", "polite").unwrap();
                    toolbar.append_child(&c).unwrap();
                    c
                });
            caption.set_text_content(Some(title));
        }
        let playing = doc()
            .query_selector_all(".player video,.player audio")
            .unwrap();
        for i in 0..playing.length() {
            let media: HtmlMediaElement = playing.item(i).unwrap().unchecked_into();
            let _ = media.pause();
        }
    });
    viewer.on("change", update.as_ref().unchecked_ref());
    viewer.on("afterInit", update.as_ref().unchecked_ref());
    // Each slide owns its loading state, including preloaded neighbors.
    let readiness = Closure::<dyn FnMut(JsValue)>::new(|event: JsValue| {
        let prop = |obj: &JsValue, name: &str| Reflect::get(obj, &name.into()).ok();
        let slide = prop(&event, "slide")
            .filter(JsValue::is_object)
            .or_else(|| prop(&prop(&event, "content")?, "slide"));
        let Some(slide) = slide else { return };
        let Some(holder) = prop(&slide, "holderElement").and_then(|e| e.dyn_into::<Element>().ok())
        else {
            return;
        };
        let Some(content) = prop(&slide, "content") else {
            return;
        };
        let Some(item) = prop(&content, "element").and_then(|e| e.dyn_into::<Element>().ok())
        else {
            return;
        };
        let spinner = holder
            .query_selector(".gp-loading")
            .unwrap()
            .unwrap_or_else(|| {
                let node = doc().create_element("div").unwrap();
                node.set_class_name("gp-loading");
                node.set_attribute("role", "status").unwrap();
                node.set_attribute("aria-label", "Loading media").unwrap();
                holder.append_child(&node).unwrap();
                node
            });
        if let Some(img) = item.dyn_ref::<HtmlImageElement>() {
            if img.complete() && img.natural_width() > 0 {
                item.class_list().add_1("gp-ready").unwrap();
                spinner.remove();
            } else if prop(&event, "isError").and_then(|v| v.as_bool()) == Some(true)
                || prop(&content, "state")
                    .and_then(|v| v.as_string())
                    .as_deref()
                    == Some("error")
            {
                spinner.remove()
            }
        } else if let Some(media) = item.query_selector("audio,video").unwrap() {
            let player: HtmlMediaElement = media.unchecked_into();
            if player.ready_state() >= 2 {
                player.class_list().add_1("gp-ready").unwrap();
                spinner.remove()
            } else {
                let ready = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
                    if let Some(t) = event.target() {
                        let e: Element = t.unchecked_into();
                        e.class_list().add_1("gp-ready").unwrap();
                    }
                    spinner.remove();
                })
                .into_js_value();
                player.set_onloadeddata(Some(ready.unchecked_ref()));
                player.set_onerror(Some(ready.unchecked_ref()));
            }
        } else {
            spinner.remove()
        }
    });
    for name in [
        "afterSetContent",
        "loadComplete",
        "contentAppendImage",
        "appendHeavyContent",
        "slideActivate",
    ] {
        viewer.on(name, readiness.as_ref().unchecked_ref())
    }
    let cleanup = Closure::once_into_js(move || drop((update, readiness)));
    viewer.on("destroy", cleanup.unchecked_ref());
    viewer.init();
    true
}
pub(super) fn install() {
    let diagrams = doc().query_selector_all(".mermaid").unwrap();
    for i in 0..diagrams.length() {
        let elem: Element = diagrams.item(i).unwrap().unchecked_into();
        elem.set_attribute("tabindex", "0").unwrap();
        elem.set_attribute("role", "button").unwrap();
        elem.set_attribute("aria-label", "Open diagram").unwrap();
    }
    on("keydown", |event| {
        let key = event.unchecked_into::<KeyboardEvent>();
        if matches!(key.key().as_str(), "Enter" | " ")
            && let Some(elem) = key.target().and_then(|v| v.dyn_into::<Element>().ok())
            && elem.class_list().contains("mermaid")
            && let Ok(Some(svg)) = elem.query_selector("svg")
            && open(&svg)
        {
            key.prevent_default()
        }
    });
    on("click", |event| {
        let Some(t) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return;
        };
        // Keyboard activation targets the link rather than its image.
        let target = if t.matches(".pair .zoom").unwrap() {
            t.query_selector("img").unwrap().unwrap_or(t)
        } else {
            t
        };
        if open(&target) {
            event.prevent_default()
        }
    });
}
