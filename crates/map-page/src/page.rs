use crate::gesture::{Change, Gesture, Point};
use js_sys::{Array, Reflect, Uint8Array};
// Linked for what it exports to JavaScript: `Explorer` and `decode`.
use map_explorer as _;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{
    AddEventListenerOptions, Document, Element, Event, EventTarget, HtmlCanvasElement, HtmlElement, HtmlInputElement,
    HtmlOptionElement, HtmlProgressElement, HtmlSelectElement, KeyboardEvent, MouseEvent, PointerEvent, Response,
    WheelEvent, Window, Worker, WorkerOptions, WorkerType,
};

/// Our copy of the base map (main.yml). Pages lets every site read it, so a
/// page on this machine or a fork shows the map too.
const MAPS: &str = "https://many.town/maps/";
/// Where the tour begins: above the Limmat in Zürich, along the river.
const START: &str = "#47.3672000,8.5440000,500,345,-22";
/// The share of loading that is done once the pictures are there, and once the
/// graphics are ready.
const PICTURES_DONE: f64 = 0.55;
const READY: f64 = 0.65;
/// Milliseconds for a frame of the tour: 30 a second leave the page its time.
const TOUR_FRAME: f64 = 1000.0 / 30.0;
/// The tour is one long ride. For each part the metres above the street (0.1
/// for the seat of a car), the light and how many seconds it takes.
const TOUR: [(f64, &str, f64); 6] = [
    (70.0, "day", 16.0),
    (0.1, "day", 20.0),
    (110.0, "sunset", 18.0),
    (0.1, "sunset", 18.0),
    (110.0, "night", 16.0),
    (0.1, "night", 20.0),
];
/// In the order of `map_render::PICTURES`.
const PICTURES: [&str; 8] = ["leaves", "bark", "ground", "facades", "lawn", "hills", "relief", "shops"];

// The explorer's Rust type is private to its crate, so it comes back in
// through JavaScript.
#[wasm_bindgen]
extern "C" {
    /// The class `Explorer`.
    pub type Class;
    #[wasm_bindgen(method, structural, catch)]
    async fn open(
        this: &Class,
        canvas: &HtmlCanvasElement,
        maps: &str,
        link: &str,
        low: bool,
        decoder: &Worker,
        pictures: &Array,
    ) -> Result<JsValue, JsValue>;

    /// One of its objects.
    #[derive(Clone)]
    type View;
    #[wasm_bindgen(method, structural)]
    fn frame(this: &View, now: f64) -> bool;
    #[wasm_bindgen(method, structural)]
    fn resize(this: &View, width: u32, height: u32);
    #[wasm_bindgen(method, structural)]
    fn lost(this: &View) -> bool;
    #[wasm_bindgen(method, structural)]
    fn free(this: &View);
    #[wasm_bindgen(method, structural)]
    fn steer(this: &View, right: f64, up: f64, ahead: f64, fast: bool);
    #[wasm_bindgen(method, structural)]
    fn grab(this: &View);
    #[wasm_bindgen(method, structural)]
    fn release(this: &View);
    #[wasm_bindgen(method, structural)]
    fn look(this: &View, right: f64, up: f64);
    #[wasm_bindgen(method, structural)]
    fn pinch(this: &View, x: f64, y: f64, to_x: f64, to_y: f64, spread: f64, twist: f64);
    #[wasm_bindgen(method, structural)]
    fn wheel(this: &View, x: f64, y: f64, by: f64);
    #[wasm_bindgen(method, structural)]
    fn approach(this: &View, x: f64, y: f64) -> bool;
    #[wasm_bindgen(method, structural)]
    fn street(this: &View);
    #[wasm_bindgen(method, structural)]
    fn rise(this: &View, height: f64);
    #[wasm_bindgen(method, structural)]
    fn ride(this: &View, on: bool) -> bool;
    #[wasm_bindgen(method, structural)]
    fn level(this: &View);
    #[wasm_bindgen(method, structural)]
    fn go(this: &View, link: &str) -> bool;
    #[wasm_bindgen(method, structural, js_name = setLight)]
    fn set_light(this: &View, preset: &str);
    #[wasm_bindgen(method, structural, js_name = lowerQuality)]
    fn lower_quality(this: &View);
    #[wasm_bindgen(method, structural)]
    fn link(this: &View) -> String;
    #[wasm_bindgen(method, structural)]
    fn whereabouts(this: &View) -> Vec<f64>;
    #[wasm_bindgen(method, structural)]
    fn status(this: &View) -> Status;
    #[wasm_bindgen(method, structural)]
    fn regions(this: &View) -> Array;
    #[wasm_bindgen(method, structural)]
    fn credits(this: &View) -> Array;

    type Status;
    #[wasm_bindgen(method, structural, getter)]
    fn state(this: &Status) -> String;
    #[wasm_bindgen(method, structural, getter)]
    fn riding(this: &Status) -> bool;
    #[wasm_bindgen(method, structural, getter)]
    fn loading(this: &Status) -> bool;
    #[wasm_bindgen(method, structural, getter)]
    fn shown(this: &Status) -> bool;
    #[wasm_bindgen(method, structural, getter)]
    fn outside(this: &Status) -> bool;
    #[wasm_bindgen(method, structural, getter)]
    fn software(this: &Status) -> bool;
    #[wasm_bindgen(method, structural, getter)]
    fn needed(this: &Status) -> u32;
    #[wasm_bindgen(method, structural, getter)]
    fn loaded(this: &Status) -> u32;
}

struct Page {
    class: Class,
    /// Where this module's files are.
    assets: String,
    pictures: Array,
    view: Option<View>,
    held: BTreeSet<String>,
    fingers: Vec<(i32, Point)>,
    gesture: Option<Gesture>,
    moved: bool,
    drag: Option<Point>,
    pan: bool,
    /// Where and when a finger went down, and the tap before.
    pressed: Option<(Point, f64)>,
    tapped: Option<(Point, f64)>,
    /// Device pixels for each CSS pixel. Falls when frames take too long.
    sharp: f64,
    /// Milliseconds between frames on average, when the last one was, and when
    /// less was last drawn because of it.
    pace: f64,
    drawn: f64,
    eased: f64,
    /// The tour has stopped at one picture.
    frozen: bool,
    /// Nothing is on the canvas since its size changed.
    empty: bool,
    described: f64,
    said: f64,
    introduced: bool,
    /// Whether a ride goes on that nobody has stopped.
    riding: bool,
    /// Until the visitor explores.
    tour: Option<Tour>,
}

/// What the page does by itself: it rides on behind the title.
#[derive(Default)]
struct Tour {
    part: usize,
    /// When the next part begins, once the first has begun.
    next: Option<f64>,
    /// When to look for a street again.
    retry: f64,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
    static TICK: Closure<dyn FnMut(f64)> = Closure::new(tick);
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

/// Does something with the page and its view once the map is open, then draws.
fn with(act: impl FnOnce(&mut Page, &View)) {
    PAGE.with_borrow_mut(|page| {
        if let Some((page, view)) = page.as_mut().and_then(|p| p.view.clone().map(|v| (p, v))) {
            act(page, &view);
        }
    });
    wake();
}

fn wake() {
    if !ASKED.replace(true) {
        TICK.with(|t| window().request_animation_frame(t.as_ref().unchecked_ref())).expect("a frame");
    }
}

fn window() -> Window {
    web_sys::window().expect("a window")
}

fn document() -> Document {
    window().document().expect("a document")
}

fn find<E: JsCast>(id: &str) -> E {
    document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into().ok())
        .unwrap_or_else(|| panic!("index.html has no #{id}"))
}

fn on<E: JsCast + 'static>(target: &EventTarget, kind: &str, act: impl FnMut(E) + 'static) {
    let mut act = act;
    let listener = Closure::<dyn FnMut(Event)>::new(move |e: Event| act(e.unchecked_into()));
    let options = AddEventListenerOptions::new();
    options.set_passive(false);
    target
        .add_event_listener_with_callback_and_add_event_listener_options(
            kind,
            listener.as_ref().unchecked_ref(),
            &options,
        )
        .expect("a listener");
    // As long as the page.
    listener.forget();
}

fn show(id: &str, shown: bool) {
    find::<HtmlElement>(id).set_hidden(!shown);
}

fn say(text: &str) {
    find::<Element>("message").set_text_content(Some(text));
    show("message", !text.is_empty());
}

fn now() -> f64 {
    js_sys::Date::now()
}

impl Page {
    /// Says something for a moment.
    fn mention(&mut self, text: &str) {
        self.said = now();
        say(text);
    }

    fn steer(&mut self, view: &View) {
        let any = |keys: &[&str]| f64::from(keys.iter().any(|k| self.held.contains(*k)));
        view.steer(
            any(&["KeyD", "ArrowRight"]) - any(&["KeyA", "ArrowLeft"]),
            any(&["KeyE"]) - any(&["KeyQ"]),
            any(&["KeyW", "ArrowUp", "forward"]) - any(&["KeyS", "ArrowDown"]),
            any(&["ShiftLeft", "ShiftRight"]) > 0.0,
        );
    }

    fn ride(&mut self, view: &View) {
        let status = view.status();
        self.riding = false;
        if !view.ride(!status.riding()) {
            self.mention(if status.loading() { "The streets are still loading" } else { "No street nearby" });
        }
    }

    fn play(&mut self, view: &View, time: f64) {
        let Some(tour) = &mut self.tour else { return };
        // Whoever asked for less motion gets a still picture.
        if calm() || !view.status().shown() {
            return;
        }
        if !view.status().riding() && time > tour.retry {
            tour.retry = time + 1000.0;
            view.ride(true);
        }
        let begin = match tour.next {
            None => true,
            Some(next) => {
                dim(time > next - 500.0);
                time > next
            }
        };
        if begin {
            tour.part = tour.next.map_or(0, |_| (tour.part + 1) % TOUR.len());
            let (height, light, seconds) = TOUR[tour.part];
            tour.next = Some(time + seconds * 1000.0);
            view.set_light(light);
            view.rise(height);
            dim(false);
        }
    }

    /// Ends the tour: the title goes, the buttons come.
    fn take_over(&mut self) {
        if self.tour.take().is_some() {
            // Finer, unless the tour was already too much.
            if self.sharp == 1.0 {
                self.sharp = finest();
            }
            self.frozen = false;
            dim(false);
            find::<HtmlSelectElement>("light").set_value(TOUR[0].1);
            window().scroll_to_with_x_and_y(0.0, 0.0);
            body().class_list().add_1("exploring").expect("a class");
        }
    }

    fn street(&mut self, view: &View) {
        self.riding = false;
        view.street();
    }

    fn resize(&mut self, view: &View) {
        let [w, h] = canvas_size(self.sharp);
        if let Some(canvas) = document().query_selector("#stage canvas").ok().flatten() {
            let canvas: HtmlCanvasElement = canvas.unchecked_into();
            // Setting the size empties the canvas, even to the size it has.
            if (canvas.width(), canvas.height()) != (w, h) {
                canvas.set_width(w);
                canvas.set_height(h);
                self.empty = true;
            }
        }
        view.resize(w, h);
    }

    fn start_drag(&mut self, view: &View, from: Point, touch: bool, right: bool) {
        // The same for the whole drag, even across sloping ground.
        self.pan = right || (touch && !view.status().riding() && view.whereabouts()[2] >= 30.0);
        self.drag = Some(from);
    }

    fn flush(&mut self, view: &View) {
        let [(_, a), (_, b)] = self.fingers[..] else { return };
        if !std::mem::take(&mut self.moved) {
            return;
        }
        match self.gesture.as_mut().and_then(|g| g.step([a, b])) {
            Some(Change::Tilt(down)) => view.look(0.0, down * 1.8 / stage_size()[1]),
            Some(Change::Pinch { from, to, spread, turn }) => {
                let ([x, y], [u, v]) = (on_screen(from), on_screen(to));
                view.pinch(x, y, u, v, spread, turn);
            }
            None => {}
        }
    }

    fn lift(&mut self, view: &View, e: &PointerEvent) {
        if !self.fingers.iter().any(|(id, _)| *id == e.pointer_id()) {
            return;
        }
        self.flush(view);
        self.fingers.retain(|(id, _)| *id != e.pointer_id());
        self.gesture = None;
        let up = e.type_() == "pointerup";
        if let Some((_, rest)) = self.fingers.first().copied() {
            view.grab();
            self.start_drag(view, rest, true, false);
        } else {
            if !up {
                view.grab();
            }
            view.release();
            self.drag = None;
        }
        let (at, time) = (place(e), e.time_stamp());
        let still = |tap: Option<(Point, f64)>, within: f64| {
            tap.is_some_and(|(p, then)| time - then < within && (at[0] - p[0]).hypot(at[1] - p[1]) < 12.0)
        };
        if !up || !still(self.pressed, 350.0) {
            self.tapped = None;
        } else if still(self.tapped, 420.0) {
            self.tapped = None;
            let [x, y] = on_screen(at);
            if !view.approach(x, y) {
                self.mention("Nothing to stand on there");
            }
        } else {
            self.tapped = Some((at, time));
        }
    }

    /// Fills in what the map says about itself, once it is there.
    fn introduce(&mut self, view: &View) {
        let (places, sources) = (view.regions(), view.credits());
        if self.introduced || (places.length() == 0 && sources.length() == 0) {
            return;
        }
        self.introduced = true;
        let get =
            |o: &JsValue, key: &str| Reflect::get(o, &key.into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
        let list: HtmlSelectElement = find("places");
        for p in places.iter() {
            let option = HtmlOptionElement::new_with_text_and_value(&get(&p, "name"), &get(&p, "link"));
            list.append_child(&option.expect("an option")).expect("a place in the list");
        }
        let credits: Element = find("credits");
        credits.set_text_content(Some("Base map: "));
        for (i, s) in sources.iter().enumerate() {
            let url = get(&s, "url");
            let linked = url.starts_with("https://");
            let entry = document().create_element(if linked { "a" } else { "span" }).expect("an element");
            entry.set_text_content(Some(&get(&s, "text")));
            if linked {
                entry.set_attribute("href", &url).expect("a link");
            }
            let gap = if i == 0 { "" } else { " · " };
            credits.append_with_str_1(gap).and_then(|()| credits.append_with_node_1(&entry)).expect("a credit");
        }
        credits
            .append_with_str_1(". Reconstructed from open data, partly guessed. Not for navigation.")
            .expect("a note");
    }

    fn describe(&mut self, view: &View) {
        self.introduce(view);
        let s = view.status();
        if self.riding && !s.riding() {
            self.mention("The street ends here");
        }
        self.riding = s.riding();
        let at = view.whereabouts();
        let up = if at[2] < 1000.0 { format!("{:.0} m", at[2]) } else { format!("{:.1} km", at[2] / 1000.0) };
        let mut line = if self.tour.is_some() {
            format!("Zürich, live · {up} up")
        } else {
            format!("{:.5}, {:.5} · {up} up", at[0], at[1])
        };
        if s.riding() {
            line += &format!(" · {:.0} km/h", at[4] * 3.6);
        }
        if self.tour.is_none() && s.loading() && s.needed() > s.loaded() {
            line += &format!(" · loading {} of {}", s.loaded(), s.needed());
        }
        let ride: Element = find("ride");
        ride.set_text_content(Some(if s.riding() { "Stop" } else { "Ride" }));
        for (id, pressed) in [("ride", s.riding()), ("street", !s.riding() && at[2] < 5.0), ("above", at[2] > 300.0)] {
            find::<Element>(id).set_attribute("aria-pressed", &pressed.to_string()).expect("a state");
        }
        // Nothing half made: bare land would look like a broken map.
        if s.shown() {
            if !body().class_list().contains("shown") {
                body().class_list().add_1("shown").expect("a class");
            }
        } else {
            line = "Loading the map…".into();
            if s.needed() > 0 {
                line = format!("Loading the map, {} of {} tiles", s.loaded(), s.needed());
                progress(READY + (1.0 - READY) * f64::from(s.loaded()) / f64::from(s.needed()));
            }
        }
        find::<Element>("where").set_text_content(Some(&line));
        let trouble = match s.state().as_str() {
            "absent" | "unavailable" => "The map can't be reached. Trying again…",
            "incompatible" => "The map has moved on. Reload this page.",
            _ if s.outside() => "There is no map here yet. Pick one of the places.",
            _ => "",
        };
        if !trouble.is_empty() {
            say(trouble);
        } else if now() - self.said > 2500.0 {
            say("");
        }
    }

    /// Draws less as long as frames take too long, whatever the reason. During
    /// the tour some tiles are always loading, so that is no excuse.
    fn keep_pace(&mut self, view: &View, time: f64) {
        let passed = (time - std::mem::replace(&mut self.drawn, time)).min(250.0);
        self.pace += (passed - self.pace) * 0.1;
        let most = if self.tour.is_some() { 1.4 * TOUR_FRAME } else { 28.0 };
        if self.pace < most || time - self.eased < 1000.0 {
            return;
        }
        (self.eased, self.pace) = (time, 0.0);
        match self.sharp {
            s if s > 1.0 => self.sharp = 1.0,
            s if s > 0.75 => self.sharp = 0.75,
            s if s > 0.5 => {
                self.sharp = 0.5;
                view.lower_quality();
            }
            // As little as it gets. A still picture beats a stuttering tour.
            _ => self.frozen = self.tour.is_some() && view.status().shown(),
        }
        self.resize(view);
    }
}

fn tick(time: f64) {
    ASKED.set(false);
    let mut again = false;
    let mut lost = None;
    PAGE.with_borrow_mut(|page| {
        let Some(page) = page else { return };
        let Some(view) = page.view.clone() else { return };
        if view.lost() {
            lost = Some(view.link());
            page.view = None;
            view.free();
            return;
        }
        if page.tour.is_some() && !page.empty && view.status().shown() {
            // The picture stands still while the page scrolls over it.
            if page.frozen || window().scroll_y().unwrap_or_default() > 40.0 {
                page.drawn = time;
                return;
            }
            if time - page.drawn < TOUR_FRAME - 6.0 {
                again = true;
                return;
            }
        }
        if again_soon(time, page.drawn) {
            page.keep_pace(&view, time);
        } else {
            page.drawn = time;
        }
        page.play(&view, time);
        page.flush(&view);
        again = view.frame(time);
        page.empty = false;
        if !again || time - page.described > 150.0 {
            page.described = time;
            page.describe(&view);
        }
        if !again && page.introduced && page.tour.is_none() {
            let link = view.link();
            window().history().and_then(|h| h.replace_state_with_url(&JsValue::NULL, "", Some(&link))).ok();
        }
    });
    if let Some(link) = lost {
        // A lost graphics device takes its canvas along.
        spawn_local(async move {
            if open(link).await.is_err() {
                say("The map stopped. Reload the page to go on.");
            }
        });
    }
    if again {
        wake();
    }
}

fn body() -> HtmlElement {
    document().body().expect("a body")
}

/// Darkens the picture for a moment, so that the light can change behind it.
fn dim(on: bool) {
    body().class_list().toggle_with_force("dim", on).expect("a class");
}

fn calm() -> bool {
    window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|m| m.matches())
}

/// How far loading is, 0 to 1. The page itself fills the first part while it
/// fetches this module.
fn progress(share: f64) {
    find::<HtmlProgressElement>("progress").set_value(share);
}

/// Whether the address leads to a place on the map, not to a part of the page.
fn linked() -> Option<String> {
    let hash = window().location().hash().ok()?;
    hash.trim_start_matches('#').starts_with(|c: char| c.is_ascii_digit() || c == '-').then_some(hash)
}

/// Whether a frame follows the one before, not a rest.
fn again_soon(time: f64, before: f64) -> bool {
    time - before < 1000.0
}

fn finest() -> f64 {
    window().device_pixel_ratio().min(1.5)
}

fn stage_size() -> [f64; 2] {
    let stage: HtmlElement = find("stage");
    [f64::from(stage.client_width().max(1)), f64::from(stage.client_height().max(1))]
}

fn canvas_size(sharp: f64) -> [u32; 2] {
    stage_size().map(|v| (v * sharp).round().max(1.0) as u32)
}

fn place(e: &MouseEvent) -> Point {
    [f64::from(e.client_x()), f64::from(e.client_y())]
}

/// As the map counts: -1 to 1, right and up. The stage fills the window.
fn on_screen([x, y]: Point) -> Point {
    let [w, h] = stage_size();
    [x / w * 2.0 - 1.0, 1.0 - y / h * 2.0]
}

async fn open(link: String) -> Result<(), JsValue> {
    let (class, worker, pictures, sharp) = {
        let Some(parts) = PAGE.with_borrow(|page| {
            let page = page.as_ref()?;
            let options = WorkerOptions::new();
            options.set_type(WorkerType::Module);
            let worker = Worker::new_with_options(&format!("{}decoder.js", page.assets), &options).ok()?;
            Some((page.class.clone().unchecked_into::<Class>(), worker, page.pictures.clone(), page.sharp))
        }) else {
            return Err("no worker could be started".into());
        };
        parts
    };
    let canvas: HtmlCanvasElement = document().create_element("canvas").expect("a canvas").unchecked_into();
    canvas.set_attribute("aria-label", "3D map. Drag to look around, W A S D to move.").expect("a label");
    let [w, h] = canvas_size(sharp);
    canvas.set_width(w);
    canvas.set_height(h);
    find::<Element>("stage").replace_children_with_node_1(&canvas);
    match class.open(&canvas, MAPS, &link, false, &worker, &pictures).await {
        Ok(view) => {
            let view: View = view.unchecked_into();
            view.set_light(&find::<HtmlSelectElement>("light").value());
            PAGE.with_borrow_mut(|page| {
                if let Some(page) = page {
                    progress(READY);
                    if view.status().software() {
                        page.sharp = 0.5;
                    }
                    // Without the costliest effects, but with the sun's shadows.
                    view.lower_quality();
                    page.resize(&view);
                    page.view = Some(view);
                }
            });
            wake();
            Ok(())
        }
        Err(e) => Err(e),
    }
}

async fn fetch(url: &str) -> Result<Uint8Array, JsValue> {
    let response: Response = JsFuture::from(window().fetch_with_str(url)).await?.unchecked_into();
    if !response.ok() {
        return Err(format!("{url}: {}", response.status()).into());
    }
    Ok(Uint8Array::new(&JsFuture::from(response.array_buffer()?).await?))
}

/// Opens the map in index.html. `assets` is the address of this module's folder.
#[wasm_bindgen]
pub async fn start(class: Class, assets: String) -> Result<(), JsValue> {
    let pictures = Array::new();
    let loads = PICTURES.map(|name| {
        let url = format!("{assets}{name}.webp");
        wasm_bindgen_futures::future_to_promise(async move { fetch(&url).await.map(Into::into) })
    });
    for load in loads {
        pictures.push(&JsFuture::from(load).await?);
    }
    PAGE.set(Some(Page {
        class,
        assets,
        pictures,
        view: None,
        held: BTreeSet::new(),
        fingers: vec![],
        gesture: None,
        moved: false,
        drag: None,
        pan: false,
        pressed: None,
        tapped: None,
        // Behind the title nobody needs more. Exploring asks for more.
        sharp: if body().class_list().contains("exploring") { finest() } else { 1.0 },
        pace: 0.0,
        drawn: 0.0,
        eased: 0.0,
        frozen: false,
        empty: false,
        described: 0.0,
        said: 0.0,
        introduced: false,
        riding: false,
        // The button may have been pressed while this was loading.
        tour: (!body().class_list().contains("exploring")).then(Tour::default),
    }));
    progress(PICTURES_DONE);
    pointers();
    keys();
    buttons();
    open(linked().unwrap_or_else(|| START.into())).await
}

fn pointers() {
    let stage: HtmlElement = find("stage");
    on(&stage, "contextmenu", |e: Event| e.prevent_default());
    let target = stage.clone();
    on(&stage, "pointerdown", move |e: PointerEvent| {
        with(|p, view| {
            if !matches!(e.button(), 0 | 2) || p.fingers.len() >= 2 {
                return;
            }
            if p.tour.is_some() {
                // A finger scrolls the page as long as the title is there.
                if e.pointer_type() == "touch" {
                    return;
                }
                p.take_over();
                p.resize(view);
            }
            target.set_pointer_capture(e.pointer_id()).ok();
            let at = place(&e);
            p.fingers.push((e.pointer_id(), at));
            if let [(_, a), (_, b)] = p.fingers[..] {
                (p.pressed, p.tapped, p.drag) = (None, None, None);
                p.gesture = Some(Gesture::new([a, b]));
            } else {
                p.pressed = (e.button() == 0).then(|| (at, e.time_stamp()));
                p.start_drag(view, at, e.pointer_type() == "touch", e.button() == 2);
            }
            view.grab();
        });
    });
    on(&stage, "pointermove", |e: PointerEvent| {
        with(|p, view| {
            let to = place(&e);
            let Some(finger) = p.fingers.iter_mut().find(|(id, _)| *id == e.pointer_id()) else { return };
            finger.1 = to;
            if p.gesture.is_some() {
                p.moved = true;
                return;
            }
            let Some(from) = p.drag else { return };
            let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
            // A resting thumb shouldn't nudge the map.
            if p.pressed.is_some() && e.pointer_type() == "touch" && dx.hypot(dy) < 5.0 {
                return;
            }
            p.pressed = None;
            if p.pan {
                let ([x, y], [u, v]) = (on_screen(from), on_screen(to));
                view.pinch(x, y, u, v, 1.0, 0.0);
            } else {
                let scale = 1.05 / stage_size()[1];
                view.look(-dx * scale, dy * scale);
            }
            p.drag = Some(to);
        });
    });
    for kind in ["pointerup", "pointercancel", "lostpointercapture"] {
        on(&stage, kind, |e: PointerEvent| with(|p, view| p.lift(view, &e)));
    }
    on(&stage, "wheel", |e: WheelEvent| {
        with(|p, view| {
            // The wheel scrolls the page as long as the title is there.
            if p.tour.is_some() {
                return;
            }
            e.prevent_default();
            if p.fingers.is_empty() {
                // A trackpad's pinch comes as a wheel with Ctrl, in small steps.
                let lines = if e.delta_mode() == 0 { 1.0 } else { 30.0 };
                let turn = (e.delta_y() * lines).clamp(-120.0, 120.0);
                let [x, y] = on_screen(place(&e));
                view.wheel(x, y, turn * if e.ctrl_key() { 0.01 } else { 0.0022 });
            }
        });
    });
    let forward: HtmlElement = find("forward");
    on(&forward, "pointerdown", |_: PointerEvent| {
        with(|p, view| {
            p.held.insert("forward".into());
            p.steer(view);
        });
    });
    for kind in ["pointerup", "pointercancel", "pointerleave"] {
        on(&forward, kind, |_: PointerEvent| {
            with(|p, view| {
                p.held.remove("forward");
                p.steer(view);
            });
        });
    }
}

fn keys() {
    on(&window(), "keydown", |e: KeyboardEvent| {
        let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
        let within = |what: &str| target.as_ref().is_some_and(|t| t.closest(what).ok().flatten().is_some());
        if e.ctrl_key() || e.meta_key() || e.alt_key() || within("input,select") {
            return;
        }
        let code = e.code();
        if code == "Space" && within("button,summary,a") {
            return;
        }
        let ours = code.starts_with("Arrow") || code.starts_with("Shift") || {
            matches!(&code[..], "KeyW" | "KeyA" | "KeyS" | "KeyD" | "KeyQ" | "KeyE" | "KeyR" | "Space")
                || matches!(&code[..], "Digit1" | "Digit2" | "Digit3" | "Digit4")
        };
        if !ours {
            return;
        }
        if PAGE.with_borrow(|p| p.as_ref().is_none_or(|p| p.tour.is_some())) {
            return;
        }
        e.prevent_default();
        with(|p, view| match &code[..] {
            "Space" if e.repeat() => {}
            "Space" | "Digit1" => p.ride(view),
            "Digit2" => p.street(view),
            "Digit3" => view.rise(60.0),
            "Digit4" => view.rise(0.0),
            "KeyR" => view.level(),
            _ => {
                if matches!(&code[..], "KeyS" | "ArrowDown") {
                    // Going back ends a ride.
                    p.riding = false;
                }
                p.held.insert(code);
                p.steer(view);
            }
        });
    });
    on(&window(), "keyup", |e: KeyboardEvent| {
        with(|p, view| {
            if p.held.remove(&e.code()) {
                p.steer(view);
            }
        });
    });
    on(&window(), "blur", |_: Event| {
        with(|p, view| {
            p.held.clear();
            p.steer(view);
        });
    });
}

fn buttons() {
    type Act = fn(&mut Page, &View);
    let acts: [(&str, Act); 5] = [
        ("ride", |p, view| p.ride(view)),
        ("street", |p, view| p.street(view)),
        ("above", |_, view| view.rise(0.0)),
        ("closer", |_, view| view.wheel(0.0, 0.0, -std::f64::consts::LN_2)),
        ("farther", |_, view| view.wheel(0.0, 0.0, std::f64::consts::LN_2)),
    ];
    for (id, act) in acts {
        on(&find::<EventTarget>(id), "click", move |_: Event| with(act));
    }
    on(&find::<EventTarget>("light"), "change", |_: Event| {
        with(|_, view| view.set_light(&find::<HtmlSelectElement>("light").value()));
    });
    on(&find::<EventTarget>("places"), "change", |_: Event| {
        let list: HtmlSelectElement = find("places");
        with(|_, view| {
            view.go(&list.value());
        });
        // So that the same place can be picked again.
        list.set_selected_index(0);
    });
    on(&find::<EventTarget>("go"), "submit", |e: Event| {
        e.prevent_default();
        with(|p, view| {
            if !view.go(&find::<HtmlInputElement>("coordinates").value()) {
                p.mention("Latitude and longitude, please, like 47.3700, 8.5432");
            }
        });
    });
    on(&find::<EventTarget>("copy"), "click", |_: Event| {
        with(|p, view| {
            let address = window().location();
            address.set_hash(&view.link()).ok();
            let copied = address.href().map(|link| window().navigator().clipboard().write_text(&link));
            p.mention(if copied.is_ok() { "Link copied" } else { "The address bar has the link" });
        });
    });
    // Also while the view is still opening.
    on(&window(), "explore", |_: Event| {
        PAGE.with_borrow_mut(|page| {
            if let Some(page) = page {
                page.take_over();
                if let Some(view) = page.view.clone() {
                    page.resize(&view);
                }
            }
        });
        wake();
    });
    on(&window(), "scroll", |_: Event| wake());
    on(&window(), "hashchange", |_: Event| {
        if let Some(place) = linked() {
            with(|p, view| {
                p.take_over();
                view.go(&place);
            });
        }
    });
    on(&window(), "resize", |_: Event| with(|p, view| p.resize(view)));
    on(&window(), "focus", |_: Event| wake());
    // Asks again while the map can't be reached, and takes old messages away.
    let again = Closure::<dyn FnMut()>::new(|| {
        if !find::<HtmlElement>("message").hidden() {
            wake();
        }
    });
    window()
        .set_interval_with_callback_and_timeout_and_arguments_0(again.as_ref().unchecked_ref(), 2000)
        .expect("a clock");
    again.forget();
}
