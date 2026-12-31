//! Finds cards by what is typed, and opens the one the address names.
//!
//! The address always says what is shown, so that it can be shared:
//! `?q=words&place=zurich#ch/zh/zurich/opernhaus`.
use crate::draw::Stage;
use crate::link::{self, plain};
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

fn cards() -> Vec<HtmlElement> {
    let all = document().query_selector_all(".card").expect("a selector");
    (0..all.length()).filter_map(|i| all.item(i)?.dyn_into().ok()).collect()
}

/// Starts the page in objects.html.
#[wasm_bindgen]
pub fn start() {
    for (id, kind) in [("find", "input"), ("place", "change")] {
        on(&find::<EventTarget>(id), kind, |_: Event| {
            filter();
            remember();
        });
    }
    let dialog: HtmlDialogElement = find("viewer");
    on(&dialog, "close", |_: Event| {
        VIEWER.with_borrow_mut(|v| {
            if let Some(v) = v {
                v.orbit = v.stage.load(None);
                v.model.clear();
            }
        });
        // Leaves no entry behind that would open it again.
        remember();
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

/// Shows what the address says.
fn follow() {
    let asked = address();
    find::<HtmlInputElement>("find").set_value(&asked.get("q").unwrap_or_default());
    let place: HtmlSelectElement = find("place");
    place.set_value(&asked.get("place").unwrap_or_default());
    if place.selected_index() < 0 {
        // A place we don't have.
        place.set_value("");
    }
    filter();
    open();
}

/// Writes the filters into the address, without an object. It replaces the
/// entry in the history: going back doesn't undo letter by letter.
fn remember() {
    let asked = address();
    let words = find::<HtmlInputElement>("find").value();
    for (name, value) in [("q", words.trim()), ("place", &find::<HtmlSelectElement>("place").value())] {
        if value.is_empty() {
            asked.delete(name);
        } else {
            asked.set(name, value);
        }
    }
    let mut to = window().location().pathname().unwrap_or_default();
    let asked = String::from(asked.to_string());
    if !asked.is_empty() {
        to = to + "?" + &asked;
    }
    window().history().and_then(|h| h.replace_state_with_url(&JsValue::NULL, "", Some(&to))).ok();
}

fn address() -> UrlSearchParams {
    let search = window().location().search().unwrap_or_default();
    UrlSearchParams::new_with_str(&search).expect("any text will do")
}

fn filter() {
    let words = plain(&find::<HtmlInputElement>("find").value());
    let place = find::<HtmlSelectElement>("place").value();
    let mut shown = 0;
    for card in cards() {
        let text = plain(&card.text_content().unwrap_or_default());
        let fits = (place.is_empty() || card.get_attribute("data-place").as_ref() == Some(&place))
            && words.split_whitespace().all(|w| text.contains(w));
        card.set_hidden(!fits);
        shown += u32::from(fits);
    }
    let count = match shown {
        0 => "Nothing found".into(),
        1 => "1 object".into(),
        n => format!("{n} objects"),
    };
    find::<Element>("count").set_text_content(Some(&count));
}

/// Opens the object in the address, or closes the viewer if there is none.
fn open() {
    let hash = window().location().hash().unwrap_or_default();
    let asked = hash.strip_prefix('#').unwrap_or_default();
    let asked = js_sys::decode_uri_component(asked).map_or_else(|_| asked.to_owned(), String::from);
    let cards = cards();
    let ids: Vec<String> = cards.iter().map(|c| c.id()).collect();
    let Some(card) = link::find(&ids, &asked).map(|i| &cards[i]) else {
        return find::<HtmlDialogElement>("viewer").close();
    };
    // A short or older link becomes the lasting one.
    if let Some(own) = card.query_selector("a").ok().flatten().and_then(|a| a.get_attribute("href")) {
        if own != hash {
            window().history().and_then(|h| h.replace_state_with_url(&JsValue::NULL, "", Some(&own))).ok();
        }
    }
    let facts: Element = find("facts");
    // The card has it all, more of it than it shows.
    facts.set_inner_html("");
    for part in [".about h3", ".about dl", ".about .actions"] {
        if let Some(copy) = card.query_selector(part).ok().flatten().and_then(|e| e.clone_node_with_deep(true).ok()) {
            facts.append_child(&copy).ok();
        }
    }
    let dialog: HtmlDialogElement = find("viewer");
    if !dialog.open() {
        dialog.show_modal().ok();
    }
    let model = card.get_attribute("data-model").unwrap_or_default();
    say("Loading the model…");
    spawn_local(async move {
        if let Err(error) = show(&model).await {
            web_sys::console::error_1(&error);
            if VIEWER.with_borrow(|v| v.as_ref().is_none_or(|v| v.model == model)) {
                say("The model can't be shown here.");
            }
        }
    });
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
