//! Finds cards by what is typed, and opens the one the address names.
//!
//! The address always says what is shown, so that it can be shared:
//! `?q=words&place=zurich#ch/zh/zurich/opernhaus`.
use crate::catalogue::{self, Card, Detail};
use crate::draw::Stage;
use crate::link;
use crate::orbit::Orbit;
use js_sys::Uint8Array;
use map_package::{glb, rules::MAX_TRIANGLES};
use std::cell::{Cell, RefCell};
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{
    AddEventListenerOptions, Document, Element, Event, EventTarget, HtmlCanvasElement, HtmlDialogElement, HtmlElement,
    HtmlInputElement, HtmlSelectElement, MouseEvent, PointerEvent, Response, UrlSearchParams, WheelEvent, Window,
};
use web_sys::{Blob, ImageBitmap};

struct Viewer {
    stage: Stage,
    orbit: Option<Orbit>,
    /// The address of the model that is shown or on its way.
    model: String,
    fingers: Vec<(i32, [f32; 2])>,
    /// It turns by itself until someone takes it.
    idle: bool,
    then: f64,
}

thread_local! {
    static INDEX: RefCell<Option<Vec<Card>>> = const { RefCell::new(None) };
    static FETCHING: Cell<bool> = const { Cell::new(false) };
    static LIST_URL: RefCell<String> = const { RefCell::new(String::new()) };
    static SELECTED: Cell<Option<usize>> = const { Cell::new(None) };
    static VIEWER: RefCell<Option<Viewer>> = const { RefCell::new(None) };
    static TICK: Closure<dyn FnMut(f64)> = Closure::new(tick);
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

fn window() -> Window {
    web_sys::window().expect("a window")
}

fn document() -> Document {
    window().document().expect("a document")
}

fn find<E: JsCast>(id: &str) -> E {
    let found = document().get_element_by_id(id).and_then(|e| e.dyn_into().ok());
    found.unwrap_or_else(|| panic!("objects.html has no #{id}"))
}

fn on<E: JsCast + 'static>(target: &EventTarget, kind: &str, mut act: impl FnMut(E) + 'static) {
    let listener = Closure::<dyn FnMut(Event)>::new(move |e: Event| act(e.unchecked_into()));
    let options = AddEventListenerOptions::new();
    options.set_passive(false);
    let function = listener.as_ref().unchecked_ref();
    target
        .add_event_listener_with_callback_and_add_event_listener_options(kind, function, &options)
        .expect("a listener");
    // As long as the page.
    listener.forget();
}

/// Starts the page in objects.html.
#[wasm_bindgen]
pub fn start() {
    // The static HTML corresponds to the path without any filters.
    LIST_URL.set(window().location().pathname().unwrap_or_default());
    for (id, kind) in [("find", "input"), ("place", "change")] {
        on(&find::<EventTarget>(id), kind, |_: Event| {
            // A new search always starts on the first page.
            replace(&format!("./{}", query()));
            refresh();
        });
    }
    for id in ["pages", "more-pages"] {
        on(&find::<EventTarget>(id), "click", turn_page);
    }
    let dialog: HtmlDialogElement = find("viewer");
    on(&dialog, "close", |_: Event| {
        SELECTED.set(None);
        reset_model();
        let path = window().location().pathname().unwrap_or_default();
        replace(&format!("{path}{}", query()));
    });
    let outside = dialog.clone();
    on(&dialog, "click", move |e: MouseEvent| {
        if e.target().is_some_and(|t| t.dyn_ref::<Element>().is_some_and(|t| t.id() == "viewer")) {
            outside.close();
        }
    });
    let button = dialog.clone();
    on(&find::<EventTarget>("close"), "click", move |_: Event| button.close());
    // Back, forward, and every link to an object.
    on(&window(), "popstate", |_: Event| follow());
    on(&window(), "resize", |_: Event| wake());
    pointers();
    follow();
}

/// Back, forward and links from other pages restore both filters.
fn follow() {
    let search = window().location().search().unwrap_or_default();
    let params = UrlSearchParams::new_with_str(&search).expect("a query string");
    find::<HtmlInputElement>("find").set_value(&params.get("q").unwrap_or_default());
    let place: HtmlSelectElement = find("place");
    place.set_value(&params.get("place").unwrap_or_default());
    if place.selected_index() < 0 {
        place.set_value("");
    }
    refresh();
}

fn query() -> String {
    let params = UrlSearchParams::new().expect("a query string");
    let words = find::<HtmlInputElement>("find").value();
    for (key, value) in [("q", words.trim()), ("place", &find::<HtmlSelectElement>("place").value())] {
        if !value.is_empty() {
            params.set(key, value);
        }
    }
    let s = String::from(params.to_string());
    if s.is_empty() {
        s
    } else {
        format!("?{s}")
    }
}

fn replace(url: &str) {
    window().history().and_then(|h| h.replace_state_with_url(&JsValue::NULL, "", Some(url))).ok();
}

/// Ordinary links load their own HTML page. For search results the browser
/// already has the index, so keep it through page turns and history changes.
fn turn_page(event: MouseEvent) {
    if event.button() != 0 || event.ctrl_key() || event.meta_key() || event.alt_key() || event.shift_key() {
        return;
    }
    let Some(link) = event.target().and_then(|t| t.dyn_into::<Element>().ok()).and_then(|e| e.get_attribute("href"))
    else {
        return;
    };
    if !link.contains('?') {
        return;
    }
    if window().history().and_then(|h| h.push_state_with_url(&JsValue::NULL, "", Some(&link))).is_ok() {
        event.prevent_default();
        follow();
        find::<HtmlElement>("count").focus().ok();
        find::<Element>("gallery").scroll_into_view();
    }
}

fn assets() -> String {
    find::<Element>("gallery").get_attribute("data-assets").expect("the catalogue folder")
}

fn visible(asked: &str) -> Option<usize> {
    let cards = find::<Element>("cards").query_selector_all(".card").ok()?;
    (0..cards.length()).find_map(|i| {
        let card: Element = cards.item(i)?.dyn_into().ok()?;
        if card.id() != asked {
            return None;
        }
        card.get_attribute("data-index")?.parse().ok()
    })
}

/// The index is only needed to search or resolve a link outside the
/// current page. Multiple keystrokes during the first fetch share it.
fn load_index() {
    if FETCHING.replace(true) {
        return;
    }
    let count: Element = find("count");
    let previous = count.text_content();
    count.set_text_content(Some("Loading…"));
    spawn_local(async move {
        let result = json::<Vec<Card>>(&format!("{}objects/search.json", assets())).await;
        FETCHING.set(false);
        match result {
            Ok(cards) => {
                count.set_text_content(previous.as_deref());
                INDEX.set(Some(cards));
                refresh();
            }
            Err(error) => {
                web_sys::console::error_1(&error);
                count.set_text_content(Some("Couldn’t load the catalogue. Try again."));
            }
        }
    });
}

fn refresh() {
    let location = window().location();
    let path = location.pathname().unwrap_or_default();
    let query = query();
    let key = format!("{path}{query}");
    let hash = location.hash().unwrap_or_default();
    let raw = hash.strip_prefix('#').unwrap_or_default();
    let asked = js_sys::decode_uri_component(raw).map_or_else(|_| raw.to_owned(), String::from);
    let current = if asked.is_empty() { None } else { visible(&asked) };
    let redraw = LIST_URL.with_borrow(|last| last != &key);
    if (redraw || (!asked.is_empty() && current.is_none())) && INDEX.with_borrow(Option::is_none) {
        load_index();
        return;
    }
    if redraw {
        INDEX.with_borrow(|index| {
            let cards = index.as_ref().expect("loaded");
            let words = find::<HtmlInputElement>("find").value();
            let place = find::<HtmlSelectElement>("place").value();
            let results = catalogue::matches(cards, &words, &place);
            let n = path.rsplit('/').next().unwrap_or_default().trim_end_matches(".html").parse().unwrap_or(1);
            let page = catalogue::render(cards, &results, n, &assets(), &query);
            document().set_title(&page.title);
            find::<Element>("cards").set_inner_html(&page.cards);
            find::<Element>("count").set_text_content(Some(&page.count));
            for id in ["pages", "more-pages"] {
                find::<Element>(id).set_inner_html(&page.pager);
            }
        });
    }
    LIST_URL.set(key);
    let selected = current.or_else(|| {
        if asked.is_empty() {
            return None;
        }
        INDEX.with_borrow(|cards| {
            let ids = cards.as_ref()?.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
            let i = link::find(&ids, &asked)?;
            if ids[i] != asked {
                replace(&format!("#{}", ids[i].replace('%', "%25")));
            }
            Some(i)
        })
    });
    let Some(index) = selected else {
        find::<HtmlDialogElement>("viewer").close();
        return;
    };
    open(index);
}

async fn json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, JsValue> {
    let response: Response = JsFuture::from(window().fetch_with_str(url)).await?.dyn_into()?;
    if !response.ok() {
        return Err(format!("{url}: {}", response.status()).into());
    }
    let bytes = Uint8Array::new(&JsFuture::from(response.array_buffer()?).await?).to_vec();
    serde_json::from_slice(&bytes).map_err(|e| e.to_string().into())
}

fn open(index: usize) {
    if SELECTED.replace(Some(index)) == Some(index) {
        return;
    }
    reset_model();
    find::<Element>("facts").set_text_content(None);
    let dialog: HtmlDialogElement = find("viewer");
    if !dialog.open() {
        dialog.show_modal().ok();
    }
    say("Loading the model…");
    spawn_local(async move {
        let detail = json::<Detail>(&format!("{}objects/{index}.json", assets())).await;
        if SELECTED.get() != Some(index) {
            return;
        }
        let result = match detail {
            Ok(detail) => {
                find::<Element>("facts").set_inner_html(&detail.facts);
                show(&detail.model).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            web_sys::console::error_1(&error);
            if SELECTED.get() == Some(index) {
                say("The model can't be shown here.");
            }
        }
    });
}

fn reset_model() {
    VIEWER.with_borrow_mut(|v| {
        if let Some(v) = v {
            v.orbit = v.stage.load(None);
            v.model.clear();
        }
    });
    wake();
}

fn say(text: &str) {
    find::<Element>("status").set_text_content(Some(text));
}

async fn show(model: &str) -> Result<(), JsValue> {
    VIEWER.with_borrow_mut(|viewer| -> Result<(), JsValue> {
        if viewer.is_none() {
            let stage = Stage::new(&find::<HtmlCanvasElement>("model"))?;
            *viewer = Some(Viewer { stage, orbit: None, model: String::new(), fingers: vec![], idle: true, then: 0.0 });
        }
        if let Some(v) = viewer {
            v.orbit = v.stage.load(None);
            v.model = model.into();
        }
        Ok(())
    })?;
    wake();
    let response: Response = JsFuture::from(window().fetch_with_str(model)).await?.dyn_into()?;
    if !response.ok() {
        return Err(format!("{model}: {}", response.status()).into());
    }
    let bytes = Uint8Array::new(&JsFuture::from(response.array_buffer()?).await?).to_vec();
    if bytes.len() as u64 > map_package::rules::MAX_MODEL {
        return Err("model too large".into());
    }
    let (shape, maps) = glb::read_for_viewer(&bytes, MAX_TRIANGLES)?;
    let mut bitmaps = Vec::new();
    for image in &maps.images {
        if VIEWER.with_borrow(|v| v.as_ref().is_none_or(|v| v.model != model)) {
            break;
        }
        bitmaps.push(decode(image).await.ok());
    }
    let calm = window().match_media("(prefers-reduced-motion:reduce)")?.is_some_and(|m| m.matches());
    VIEWER.with_borrow_mut(|viewer| {
        // Another one may have been opened in the meantime.
        if let Some(v) = viewer.as_mut().filter(|v| v.model == model) {
            v.orbit = v.stage.load(Some((&shape, &maps, &bitmaps)));
            (v.idle, v.then) = (!calm, 0.0);
            say("");
        }
    });
    for bitmap in bitmaps.into_iter().flatten() {
        bitmap.close();
    }
    wake();
    Ok(())
}

fn wake() {
    if !ASKED.replace(true) {
        TICK.with(|t| window().request_animation_frame(t.as_ref().unchecked_ref())).expect("a frame");
    }
}

fn tick(time: f64) {
    ASKED.set(false);
    let again = VIEWER.with_borrow_mut(|viewer| {
        let Some(v) = viewer else { return false };
        let canvas: HtmlCanvasElement = find("model");
        let sharp = window().device_pixel_ratio().min(2.0);
        let size =
            [canvas.client_width(), canvas.client_height()].map(|s| (f64::from(s) * sharp).round().max(1.0) as u32);
        if [canvas.width(), canvas.height()] != size {
            canvas.set_width(size[0]);
            canvas.set_height(size[1]);
        }
        let Some(orbit) = &mut v.orbit else {
            // Draws nothing: the old one is gone at once.
            v.stage.draw(&Orbit::new([0.0; 3], [1.0; 3]), size);
            return false;
        };
        if v.idle {
            let passed = if v.then > 0.0 { (time - v.then).min(100.0) } else { 0.0 };
            orbit.turn(passed as f32 * 0.00025, 0.0);
        }
        v.then = time;
        v.stage.draw(orbit, size);
        v.idle
    });
    if again {
        wake();
    }
}

fn with(act: impl FnOnce(&mut Viewer)) {
    VIEWER.with_borrow_mut(|v| v.as_mut().map(act));
    wake();
}

fn pointers() {
    let canvas: HtmlCanvasElement = find("model");
    let target = canvas.clone();
    on(&canvas, "pointerdown", move |e: PointerEvent| {
        target.set_pointer_capture(e.pointer_id()).ok();
        with(|v| {
            v.idle = false;
            if v.fingers.len() < 2 {
                v.fingers.push((e.pointer_id(), place(&e)));
            }
        });
    });
    on(&canvas, "pointermove", |e: PointerEvent| {
        with(|v| {
            let to = place(&e);
            let spread = |f: &[(i32, [f32; 2])]| match f {
                [(_, a), (_, b)] => Some((a[0] - b[0]).hypot(a[1] - b[1]).max(20.0)),
                _ => None,
            };
            let before = spread(&v.fingers);
            let Some(finger) = v.fingers.iter_mut().find(|(id, _)| *id == e.pointer_id()) else { return };
            let from = std::mem::replace(&mut finger.1, to);
            let Some(orbit) = &mut v.orbit else { return };
            // With two fingers each brings half of the way.
            let share = if before.is_some() { 0.004 } else { 0.008 };
            orbit.turn((from[0] - to[0]) * share, (to[1] - from[1]) * share);
            if let (Some(a), Some(b)) = (before, spread(&v.fingers)) {
                orbit.closer(b / a);
            }
        });
    });
    for kind in ["pointerup", "pointercancel", "lostpointercapture"] {
        on(&canvas, kind, |e: PointerEvent| with(|v| v.fingers.retain(|(id, _)| *id != e.pointer_id())));
    }
    on(&canvas, "wheel", |e: WheelEvent| {
        e.prevent_default();
        with(|v| {
            v.idle = false;
            let by = e.delta_y() * if e.delta_mode() == 0 { 1.0 } else { 30.0 };
            if let Some(orbit) = &mut v.orbit {
                orbit.closer((-by.clamp(-120.0, 120.0) as f32 * if e.ctrl_key() { 0.01 } else { 0.002 }).exp());
            }
        });
    });
}

fn place(e: &MouseEvent) -> [f32; 2] {
    [e.client_x() as f32, e.client_y() as f32]
}

async fn decode(image: &glb::albedo::Image) -> Result<ImageBitmap, JsValue> {
    let parts = js_sys::Array::of1(&Uint8Array::from(image.bytes.as_slice()));
    let blob = Blob::new_with_u8_array_sequence(&parts)?;
    let bitmap: ImageBitmap = JsFuture::from(window().create_image_bitmap_with_blob(&blob)?).await?.dyn_into()?;
    if [bitmap.width(), bitmap.height()] != image.size {
        bitmap.close();
        return Err("unexpected image dimensions".into());
    }
    Ok(bitmap)
}
