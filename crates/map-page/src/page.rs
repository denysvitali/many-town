mod world;
use crate::gesture::{stick, Change, Gesture, Point};
use crate::orbit::{Orbit, EXIT};
use crate::pace::{Effects, Pace};
use crate::places::{self, PlaceItem};
use js_sys::{Array, Reflect, Uint8Array, JSON};
// Linked for what it exports to JavaScript: `Explorer` and `decode`.
use map_explorer as _;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{
    AddEventListenerOptions, Document, Element, Event, EventTarget, HtmlCanvasElement, HtmlDialogElement, HtmlElement,
    HtmlInputElement, HtmlProgressElement, HtmlSelectElement, KeyboardEvent, MouseEvent, PointerEvent, Response,
    WheelEvent, Window, Worker, WorkerOptions, WorkerType,
};

/// The share of loading that is done once the pictures are there, and once the
/// graphics are ready.
const PICTURES_DONE: f64 = 0.55;
const READY: f64 = 0.65;
/// Below this many metres a finger looks around and the joystick walks. Above,
/// a finger moves the map.
const STREET: f64 = 12.0;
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
    fn fov(this: &View) -> f64;
    #[wasm_bindgen(method, structural, js_name = globeHeight)]
    fn globe_height(this: &View, height: f64);
    #[wasm_bindgen(method, structural, js_name = takeZoom)]
    fn take_zoom(this: &View) -> Vec<f64>;
    #[wasm_bindgen(method, structural)]
    fn mapped(this: &View, lat: f64, lon: f64) -> Option<bool>;
    #[wasm_bindgen(method, structural)]
    fn descend(this: &View, lat: f64, lon: f64, height: f64);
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
    #[wasm_bindgen(method, structural, js_name = setFree)]
    fn set_free(this: &View, free: bool);
    #[wasm_bindgen(method, structural, js_name = setQuality)]
    fn set_quality(this: &View, high: bool);
    #[wasm_bindgen(method, structural, js_name = lowerQuality)]
    fn lower_quality(this: &View);
    #[wasm_bindgen(method, structural)]
    fn link(this: &View) -> String;
    #[wasm_bindgen(method, structural)]
    fn whereabouts(this: &View) -> Vec<f64>;
    #[wasm_bindgen(method, structural, js_name = shown)]
    fn view_shown(this: &View) -> bool;
    #[wasm_bindgen(method, structural, js_name = loading)]
    fn view_loading(this: &View) -> bool;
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
    /// And where the map is.
    maps: String,
    pictures: Array,
    view: Option<View>,
    earth: Option<world::Earth>,
    orbit: Option<Orbit>,
    held: BTreeSet<String>,
    fingers: Vec<(i32, Point)>,
    gesture: Option<Gesture>,
    moved: bool,
    drag: Option<Point>,
    dragging: bool,
    touch: bool,
    pan: bool,
    /// The second tap still lies on the map and zooms about where it is.
    zoom: Option<Point>,
    /// Right and ahead, as the joystick is held.
    stick: Point,
    thumb: Option<i32>,
    /// Where and when a finger went down, and the tap before.
    pressed: Option<(Point, f64)>,
    tapped: Option<(Point, f64)>,
    pace: Pace,
    software: bool,
    /// What the view draws with now.
    effects: Effects,
    /// Where the camera is, and since when.
    at: String,
    since: f64,
    /// Nothing moves, so the picture is as sharp as it gets.
    resting: bool,
    described: f64,
    said: f64,
    introduced: bool,
    /// Whether a ride goes on that nobody has stopped.
    riding: bool,
    /// Sorted places for the interactive country picker.
    places: Vec<PlaceItem>,
    /// Selected ISO-2 country filter in the picker (`None` = all).
    country: Option<String>,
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
    document().get_element_by_id(id).and_then(|e| e.dyn_into().ok()).unwrap_or_else(|| panic!("map.html has no #{id}"))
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

const OUTSIDE: &str = "No 3D coverage here yet.";

fn say(text: &str) {
    find::<Element>("message-text").set_text_content(Some(text));
    show("contribute", text == OUTSIDE);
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
        let [right, ahead] = self.stick;
        view.steer(
            any(&["KeyD", "ArrowRight"]) - any(&["KeyA", "ArrowLeft"]) + right,
            any(&["KeyE"]) - any(&["KeyQ"]),
            any(&["KeyW", "ArrowUp"]) - any(&["KeyS", "ArrowDown"]) + ahead,
            // All the way is a run, and a little is still a stroll.
            any(&["ShiftLeft", "ShiftRight"]) > 0.0 || self.stick != [0.0; 2],
        );
    }

    fn hold(&mut self, view: &View, to: Point) {
        let far = to[0].hypot(to[1]).max(1.0);
        let [x, y] = to.map(|v| (v / far * 32.0).round());
        let knob: HtmlElement = find("knob");
        knob.style().set_property("transform", &format!("translate({x}px,{y}px)")).ok();
        self.stick = stick(to);
        self.steer(view);
    }

    fn stop_walking(&mut self, view: &View) {
        if self.thumb.take().is_some() {
            self.hold(view, [0.0; 2]);
        }
    }

    fn ride(&mut self, view: &View) {
        let status = view.status();
        self.riding = false;
        if !view.ride(!status.riding()) {
            self.mention(if status.loading() { "The streets are still loading" } else { "No street nearby" });
        }
    }

    fn street(&mut self, view: &View) {
        self.riding = false;
        view.street();
    }

    fn resize(&mut self, view: &View) {
        let [w, h] = canvas_size(self.pace.sharp(stage_size(), ratio(), self.resting));
        if let Some(canvas) = document().query_selector("#stage canvas").ok().flatten() {
            let canvas: HtmlCanvasElement = canvas.unchecked_into();
            // Setting the size empties the canvas, even to the size it has.
            if (canvas.width(), canvas.height()) != (w, h) {
                canvas.set_width(w);
                canvas.set_height(h);
            }
        }
        view.resize(w, h);
    }

    fn start_drag(&mut self, view: &View, from: Point, touch: bool, right: bool) {
        // The same for the whole drag, even across sloping ground.
        self.pan = right || (touch && !view.status().riding() && view.whereabouts()[2] >= STREET);
        self.drag = Some(from);
        self.dragging = false;
        self.touch = touch;
    }

    fn flush(&mut self, view: &View) {
        // Apply the latest positions once per picture, including the last
        // movement before a finger joins or leaves the gesture.
        if !std::mem::take(&mut self.moved) {
            return;
        }
        if let ([(_, to)], Some(from)) = (&self.fingers[..], self.drag) {
            let to = *to;
            let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
            if let Some(o) = &mut self.orbit {
                o.landing = false;
                if let Some(about) = self.zoom {
                    o.gesture(stage_size(), on_screen(about), on_screen(about), (dy / 130.).exp());
                } else {
                    o.gesture(stage_size(), on_screen(from), on_screen(to), 1.);
                }
            } else if let Some(about) = self.zoom {
                let [x, y] = on_screen(about);
                // Down is closer, as on other maps. 90 pixels double it.
                view.pinch(x, y, x, y, (dy / 130.0).exp(), 0.0);
            } else if self.pan {
                let ([x, y], [u, v]) = (on_screen(from), on_screen(to));
                view.pinch(x, y, u, v, 1.0, 0.0);
            } else {
                let [w, h] = stage_size();
                // A thumb has little way to go: most of a quarter turn for a phone's width.
                let scale = if self.touch { 2.6 / w.max(h) } else { 1.05 / h };
                view.look(-dx * scale, dy * scale);
            }
            self.drag = Some(to);
            return;
        }
        let [(_, a), (_, b)] = self.fingers[..] else { return };
        match self.gesture.as_mut().and_then(|g| g.step([a, b])) {
            Some(Change::Tilt(down)) => {
                if let Some(o) = &mut self.orbit {
                    o.view = o.view.rotate(0., down / (crate::orbit::radius(stage_size()) * o.view.zoom));
                } else {
                    view.look(0.0, down * 1.8 / stage_size()[1])
                }
            }
            Some(Change::Pinch { from, to, spread, turn }) => {
                let ([x, y], [u, v]) = (on_screen(from), on_screen(to));
                if let Some(o) = &mut self.orbit {
                    o.landing = false;
                    o.gesture(stage_size(), [x, y], [u, v], spread)
                } else {
                    view.pinch(x, y, u, v, spread, turn);
                }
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
            (self.drag, self.zoom) = (None, None);
        }
        let (at, time) = (place(e), e.time_stamp());
        let still = |tap: Option<(Point, f64)>, within: f64| tap.is_some_and(|tap| near(tap, at, time, within));
        if !up || !still(self.pressed, 350.0) {
            self.tapped = None;
        } else if still(self.tapped, 420.0) {
            self.tapped = None;
            let [x, y] = on_screen(at);
            if self.orbit.is_some() {
                self.zoom_by(view, [x, y], -std::f64::consts::LN_2);
            } else if !view.approach(x, y) {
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
        let regions: Vec<(String, String, String)> =
            places.iter().map(|p| (get(&p, "id"), get(&p, "name"), get(&p, "link"))).collect();
        self.places = places::merge(std::mem::take(&mut self.places), &regions);
        self.render_picker();
        let credits: Element = find("sources");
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

    fn render_picker(&self) {
        self.render_countries();
        self.render_place_list();
    }

    fn render_countries(&self) {
        let bar: Element = find("countries");
        bar.set_inner_html("");
        let list = places::countries(&self.places);
        let add = |code: &str, label: &str, active: bool| {
            let btn = document().create_element("button").expect("button");
            btn.set_attribute("type", "button").ok();
            btn.set_attribute("data-country", code).ok();
            btn.set_attribute("aria-pressed", &active.to_string()).ok();
            btn.set_text_content(Some(label));
            bar.append_child(&btn).ok();
        };
        add("", &format!("All ({})", self.places.len()), self.country.is_none());
        for (code, name, count) in list {
            let active = self.country.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&code));
            add(&code, &format!("{name} ({count})"), active);
        }
    }

    fn render_place_list(&self) {
        let container: Element = find("place-list");
        container.set_inner_html("");
        let query = find::<HtmlInputElement>("place-search").value();
        let matched = places::filter(&self.places, self.country.as_deref(), &query);
        if matched.is_empty() {
            let empty = document().create_element("p").expect("p");
            empty.set_attribute("class", "place-empty").ok();
            empty.set_text_content(Some("No matching places."));
            container.append_child(&empty).ok();
            return;
        }
        let grouped = self.country.is_none();
        let groups: Vec<(String, Vec<&PlaceItem>)> = if grouped {
            let mut by_country: std::collections::BTreeMap<(String, String), Vec<&PlaceItem>> = Default::default();
            for p in matched {
                let cname = places::country_name(&p.country);
                by_country.entry((places::fold(&cname), cname)).or_default().push(p);
            }
            by_country.into_iter().map(|((_, cname), items)| (cname, items)).collect()
        } else {
            vec![(String::new(), matched)]
        };
        for (heading, items) in groups {
            if !heading.is_empty() {
                let h3 = document().create_element("h3").expect("h3");
                h3.set_text_content(Some(&heading));
                container.append_child(&h3).ok();
            }
            let grid = document().create_element("div").expect("div");
            grid.set_attribute("class", "place-grid").ok();
            for p in items {
                let btn = document().create_element("button").expect("button");
                btn.set_attribute("type", "button").ok();
                btn.set_attribute("class", "place-item").ok();
                btn.set_attribute("data-link", &p.link).ok();
                let title = document().create_element("strong").expect("strong");
                title.set_text_content(Some(&p.name));
                btn.append_child(&title).ok();
                let sub = match (p.landmark.is_empty(), p.objects) {
                    (false, n) if n > 1 => format!("{} · {n} objects", p.landmark),
                    (false, _) => p.landmark.clone(),
                    (true, 1) => "1 object".into(),
                    (true, n) if n > 1 => format!("{n} objects"),
                    _ => String::new(),
                };
                if !sub.is_empty() {
                    let span = document().create_element("span").expect("span");
                    span.set_text_content(Some(&sub));
                    btn.append_child(&span).ok();
                }
                grid.append_child(&btn).ok();
            }
            container.append_child(&grid).ok();
        }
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
        let mut line = format!("{:.5}, {:.5} · {up} up", at[0], at[1]);
        if s.riding() {
            line += &format!(" · {:.0} km/h", at[4] * 3.6);
        }
        if s.loading() && s.needed() > s.loaded() {
            line += &format!(" · loading {} of {}", s.loaded(), s.needed());
        }
        let class = body().class_list();
        let low = at[2] < STREET && !s.riding();
        if !low {
            self.stop_walking(view);
        }
        class.toggle_with_force("low", low).expect("a class");
        class.toggle_with_force("busy", s.shown() && s.loading() && s.needed() > s.loaded()).expect("a class");
        if s.shown() && s.needed() > 0 {
            progress(f64::from(s.loaded()) / f64::from(s.needed()));
        }
        let ride: Element = document().query_selector("#ride span").ok().flatten().expect("a label");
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
            _ if s.outside() => OUTSIDE,
            _ => "",
        };
        if !trouble.is_empty() {
            say(trouble);
        } else if now() - self.said > 2500.0 {
            say("");
        }
    }

    /// Sets the size and the effects by the pace.
    fn adjust(&mut self, view: &View) {
        let effects = self.pace.effects(self.resting);
        if std::mem::replace(&mut self.effects, effects) != effects {
            view.set_quality(effects != Effects::Low);
            if effects == Effects::Balanced {
                view.lower_quality();
            }
        }
        self.resize(view);
    }

    /// Before each frame: less while it moves too slowly, all once it rests.
    fn keep_pace(&mut self, view: &View, time: f64) {
        let shown = view.view_shown();
        let touched =
            !self.held.is_empty() || self.stick != [0.0; 2] || !self.fingers.is_empty() || self.drag.is_some();
        if touched {
            self.since = time;
        } else {
            let at = view.link();
            if at != self.at {
                (self.at, self.since) = (at, time);
            }
        }
        let resting = time - self.since > 250.0 && shown && !self.software;
        if std::mem::replace(&mut self.resting, resting) != resting {
            self.adjust(view);
        }
        // New tiles take time too, and drawing less wouldn't help.
        if resting || !shown || view.view_loading() {
            self.pace.skip();
        } else if self.pace.frame(time, || (stage_size(), ratio())) {
            self.adjust(view);
        }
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
            lost = Some(page.link(&view));
            page.view = None;
            view.free();
            return;
        }
        page.flush(&view);
        if page.orbit.is_none() || page.earth.is_none() {
            page.keep_pace(&view, time);
            again = view.frame(time);
            if page.orbit.is_none() {
                page.enter_world(&view);
            }
        }
        if page.orbit.is_some() && page.earth.is_some() {
            page.pace.skip();
            again = page.world_frame(&view, time);
        } else {
            if !again {
                page.pace.skip();
                again = !page.resting && !page.software && view.view_shown();
            }
            if !again || time - page.described > 150.0 {
                page.described = time;
                page.describe(&view);
            }
        }
        if !again && page.introduced && whole() {
            let link = page.link(&view);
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

/// Whether the map has the whole window. Else it is one picture of a page that
/// people scroll and type in.
fn whole() -> bool {
    body().class_list().contains("exploring")
}

fn body() -> HtmlElement {
    document().body().expect("a body")
}

/// How far loading is, 0 to 1. The page itself fills the first part while it
/// fetches this module.
fn progress(share: f64) {
    find::<HtmlProgressElement>("progress").set_value(share);
}

/// Device pixels for each CSS pixel.
fn ratio() -> f64 {
    window().device_pixel_ratio()
}

fn stage_size() -> [f64; 2] {
    let stage: HtmlElement = find("stage");
    [f64::from(stage.client_width().max(1)), f64::from(stage.client_height().max(1))]
}

fn canvas_size(sharp: f64) -> [u32; 2] {
    stage_size().map(|v| (v * sharp).round().max(1.0) as u32)
}

/// Whether something at that place and time belongs to an earlier tap.
fn near((tap, then): (Point, f64), at: Point, time: f64, within: f64) -> bool {
    time - then < within && (at[0] - tap[0]).hypot(at[1] - tap[1]) < 24.0
}

fn place(e: &MouseEvent) -> Point {
    [f64::from(e.client_x()), f64::from(e.client_y())]
}

/// From a place in the window to how the map counts: -1 to 1, right and up.
fn on_screen([x, y]: Point) -> Point {
    let ([w, h], stage) = (stage_size(), find::<Element>("stage").get_bounding_client_rect());
    [(x - stage.left()) / w * 2.0 - 1.0, 1.0 - (y - stage.top()) / h * 2.0]
}

async fn open(link: String) -> Result<(), JsValue> {
    let (class, maps, worker, pictures, sharp) = {
        let Some(parts) = PAGE.with_borrow(|page| {
            let page = page.as_ref()?;
            let options = WorkerOptions::new();
            options.set_type(WorkerType::Module);
            let worker = Worker::new_with_options(&format!("{}decoder.js", page.assets), &options).ok()?;
            Some((
                page.class.clone().unchecked_into::<Class>(),
                page.maps.clone(),
                worker,
                page.pictures.clone(),
                page.pace.sharp(stage_size(), ratio(), false),
            ))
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
    let link = if let Some(o) = Orbit::parse(&link) {
        let [lat, lon] = o.coords();
        format!("#{},{lon},1500,0,-90", lat.clamp(-85., 85.))
    } else {
        link
    };
    match class.open(&canvas, &maps, &link, false, &worker, &pictures).await {
        Ok(view) => {
            let view: View = view.unchecked_into();
            // Nobody is taken to a street or on a ride who hasn't asked for it.
            view.set_free(true);
            view.set_light(&find::<HtmlSelectElement>("light").value());
            PAGE.with_borrow_mut(|page| {
                if let Some(page) = page {
                    progress(READY);
                    if page.earth.is_some() {
                        view.globe_height(EXIT);
                    }
                    page.software = view.status().software();
                    if page.software {
                        page.pace.least();
                    }
                    (page.effects, page.resting) = (Effects::High, false);
                    page.adjust(&view);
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

/// Goes to a link's place.
#[wasm_bindgen]
pub fn go(link: String) {
    with(|page, view| {
        if let Some(o) = Orbit::parse(&link) {
            page.orbit = Some(o);
        } else if view.go(&link) {
            page.leave_world();
        }
    });
}

fn read_curated_places() -> Vec<PlaceItem> {
    let Some(el) = document().get_element_by_id("places-data") else { return vec![] };
    let text = el.text_content().unwrap_or_default();
    let Ok(val) = JSON::parse(&text) else { return vec![] };
    let Ok(arr) = val.dyn_into::<Array>() else { return vec![] };
    let str_field =
        |o: &JsValue, key: &str| Reflect::get(o, &key.into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
    let num_field = |o: &JsValue, key: &str| {
        Reflect::get(o, &key.into()).ok().and_then(|v| v.as_f64()).map_or(0, |n| n.max(0.0) as u32)
    };
    arr.iter()
        .filter_map(|o| {
            let id = str_field(&o, "id");
            let link = str_field(&o, "link");
            (!id.is_empty() && !link.is_empty()).then(|| PlaceItem {
                id,
                name: str_field(&o, "name"),
                country: str_field(&o, "country"),
                link,
                landmark: str_field(&o, "landmark"),
                objects: num_field(&o, "objects"),
            })
        })
        .collect()
}

/// Opens the map of map.html at a link's place. `assets` is the address of
/// this module's folder, `maps` that of the map.
#[wasm_bindgen]
pub async fn start(class: Class, assets: String, maps: String, link: String) -> Result<(), JsValue> {
    let pictures = Array::new();
    let loads = PICTURES.map(|name| {
        let url = format!("{assets}{name}.webp");
        wasm_bindgen_futures::future_to_promise(async move { fetch(&url).await.map(Into::into) })
    });
    for load in loads {
        pictures.push(&JsFuture::from(load).await?);
    }
    let curated = read_curated_places();
    world::load(assets.clone());
    PAGE.set(Some(Page {
        class,
        assets,
        maps,
        pictures,
        view: None,
        earth: None,
        orbit: Orbit::parse(&link),
        held: BTreeSet::new(),
        fingers: vec![],
        gesture: None,
        moved: false,
        drag: None,
        dragging: false,
        touch: false,
        pan: false,
        zoom: None,
        stick: [0.0; 2],
        thumb: None,
        pressed: None,
        tapped: None,
        pace: Pace::default(),
        software: false,
        effects: Effects::High,
        at: String::new(),
        since: 0.0,
        resting: false,
        described: 0.0,
        said: 0.0,
        introduced: false,
        riding: false,
        places: curated,
        country: None,
    }));
    PAGE.with_borrow(|p| {
        if let Some(p) = p {
            p.render_picker();
        }
    });
    progress(PICTURES_DONE);
    pointers();
    keys();
    buttons();
    open(link).await
}

fn pointers() {
    let stage: HtmlElement = find("stage");
    on(&stage, "contextmenu", |e: Event| e.prevent_default());
    // Else a quick drag counts as a fling, and the browser swallows the next tap.
    on(&stage, "touchstart", |e: Event| e.prevent_default());
    let target = stage.clone();
    on(&stage, "pointerdown", move |e: PointerEvent| {
        more(false);
        with(|p, view| {
            if !matches!(e.button(), 0 | 2) || p.fingers.len() >= 2 {
                return;
            }
            target.set_pointer_capture(e.pointer_id()).ok();
            let at = place(&e);
            p.flush(view);
            if let Some(o) = &mut p.orbit {
                o.pull = 0.;
            }
            p.fingers.push((e.pointer_id(), at));
            if let [(_, a), (_, b)] = p.fingers[..] {
                (p.pressed, p.tapped, p.drag, p.zoom) = (None, None, None, None);
                p.gesture = Some(Gesture::new([a, b]));
            } else {
                p.pressed = (e.button() == 0).then(|| (at, e.time_stamp()));
                let touch = e.pointer_type() == "touch";
                let again = p.tapped.is_some_and(|tap| near(tap, at, e.time_stamp(), 420.0));
                p.zoom = (touch && again).then_some(at);
                p.start_drag(view, at, touch, e.button() == 2);
            }
            view.grab();
        });
    });
    on(&stage, "pointermove", |e: PointerEvent| {
        PAGE.with_borrow_mut(|page| {
            let Some(p) = page else { return };
            let Some(finger) = p.fingers.iter_mut().find(|(id, _)| *id == e.pointer_id()) else { return };
            let to = place(&e);
            finger.1 = to;
            if let Some(from) = p.drag {
                // A resting thumb shouldn't nudge the map.
                if !p.dragging && p.touch && (to[0] - from[0]).hypot(to[1] - from[1]) < 6.0 {
                    return;
                }
                p.dragging = true;
                p.pressed = None;
            }
            p.moved = true;
            wake();
        });
    });
    for kind in ["pointerup", "pointercancel", "lostpointercapture"] {
        on(&stage, kind, |e: PointerEvent| with(|p, view| p.lift(view, &e)));
    }
    on(&stage, "wheel", |e: WheelEvent| {
        // In the middle of a page the wheel scrolls on. A pinch still zooms.
        if !whole() && !e.ctrl_key() {
            return;
        }
        with(|p, view| {
            e.prevent_default();
            if p.fingers.is_empty() {
                // A trackpad's pinch comes as a wheel with Ctrl, in small steps.
                let lines = if e.delta_mode() == 0 { 1.0 } else { 30.0 };
                let turn = (e.delta_y() * lines).clamp(-120.0, 120.0);
                let [x, y] = on_screen(place(&e));
                // The camera applies the wheel during the next frame. Leave rest before sizing it.
                p.at.clear();
                p.zoom_by(view, [x, y], turn * if e.ctrl_key() { 0.01 } else { 0.0022 });
            }
        });
    });
    joystick();
}

fn joystick() {
    let pad: HtmlElement = find("stick");
    for kind in ["pointerdown", "pointermove"] {
        let pad = pad.clone();
        on(&pad.clone(), kind, move |e: PointerEvent| {
            with(|p, view| {
                let id = e.pointer_id();
                if kind == "pointerdown" && p.thumb.is_none() && pad.set_pointer_capture(id).is_ok() {
                    p.thumb = Some(id);
                    p.riding = false;
                }
                if p.thumb != Some(id) {
                    return;
                }
                let r = pad.get_bounding_client_rect();
                let radius = r.width() / 2.0;
                let [x, y] = place(&e);
                p.hold(view, [(x - r.left() - radius) / radius, (y - r.top() - radius) / radius]);
            });
        });
    }
    for kind in ["pointerup", "pointercancel", "lostpointercapture"] {
        on(&pad, kind, |e: PointerEvent| {
            with(|p, view| {
                if p.thumb == Some(e.pointer_id()) {
                    p.stop_walking(view);
                }
            });
        });
    }
}

fn keys() {
    on(&window(), "keydown", |e: KeyboardEvent| {
        let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
        let within = |what: &str| target.as_ref().is_some_and(|t| t.closest(what).ok().flatten().is_some());
        if !whole() || e.ctrl_key() || e.meta_key() || e.alt_key() || within("input,select,dialog") {
            return;
        }
        let code = e.code();
        if code == "Space" && within("button,summary,a") {
            return;
        }
        if matches!(code.as_str(), "Equal" | "Minus" | "NumpadAdd" | "NumpadSubtract") {
            e.prevent_default();
            let by = if matches!(code.as_str(), "Equal" | "NumpadAdd") { -0.6 } else { 0.6 };
            with(|p, view| p.zoom_by(view, [0.; 2], by));
            return;
        }
        let ours = code.starts_with("Arrow") || code.starts_with("Shift") || {
            matches!(&code[..], "KeyW" | "KeyA" | "KeyS" | "KeyD" | "KeyQ" | "KeyE" | "KeyR" | "Space")
                || matches!(&code[..], "Digit1" | "Digit2" | "Digit3" | "Digit4")
        };
        if !ours {
            return;
        }
        e.prevent_default();
        with(|p, view| match &code[..] {
            "Space" | "Digit1" | "Digit2" | "Digit3" | "Digit4" | "KeyR" if p.orbit.is_some() => {}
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
            p.stop_walking(view);
            p.tapped = None;
            if !p.fingers.is_empty() {
                p.fingers.clear();
                p.gesture = None;
                p.drag = None;
                p.pressed = None;
                p.moved = false;
                view.grab();
                view.release();
            }
            p.steer(view);
        });
    });
}

/// Opens or closes the sheet of a phone.
fn more(open: bool) {
    if open {
        with(|p, view| p.stop_walking(view));
    }
    body().class_list().toggle_with_force("more", open).expect("a class");
    find::<Element>("more").set_attribute("aria-expanded", &open.to_string()).expect("a state");
}

fn buttons() {
    on(&find::<EventTarget>("zoom-world"), "click", |_: Event| {
        with(|p, v| {
            if p.earth.is_none() {
                p.mention("The globe is still loading");
                return;
            }
            let at = v.whereabouts();
            let orbit = p.orbit.get_or_insert_with(|| {
                Orbit::new(at[0], at[1], crate::orbit::scale(stage_size(), v.fov()) / at[2].max(EXIT))
            });
            orbit.landing = false;
            orbit.pull = orbit.view.zoom.ln();
            p.riding = false;
            orbit.at = [0.; 2];
            if p.earth.as_ref().is_some_and(|e| e.reduced) {
                orbit.pull = 0.;
                orbit.view.zoom = 1.;
            }
        })
    });
    for (id, by) in [("zoom-in", -0.69), ("zoom-out", 0.69)] {
        on(&find::<EventTarget>(id), "click", move |_: Event| with(|p, v| p.zoom_by(v, [0.; 2], by)));
    }
    type Act = fn(&mut Page, &View);
    let acts: [(&str, Act); 3] =
        [("ride", |p, view| p.ride(view)), ("street", |p, view| p.street(view)), ("above", |_, view| view.rise(0.0))];
    for (id, act) in acts {
        on(&find::<EventTarget>(id), "click", move |_: Event| {
            more(false);
            with(act);
        });
    }
    on(&find::<EventTarget>("more"), "click", |_: Event| more(!body().class_list().contains("more")));
    on(&find::<EventTarget>("light"), "change", |_: Event| {
        with(|_, view| view.set_light(&find::<HtmlSelectElement>("light").value()));
    });
    on(&find::<EventTarget>("places"), "click", |_: Event| {
        let dialog: HtmlDialogElement = find("picker");
        PAGE.with_borrow(|p| {
            if let Some(p) = p {
                p.render_picker();
            }
        });
        dialog.show_modal().ok();
    });
    let picker: HtmlDialogElement = find("picker");
    on(&find::<EventTarget>("close-picker"), "click", {
        let picker = picker.clone();
        move |_: Event| picker.close()
    });
    on(&picker.clone().into(), "click", move |e: MouseEvent| {
        if e.target().is_some_and(|t| t == *picker.as_ref()) {
            picker.close();
        }
    });
    on(&find::<EventTarget>("countries"), "click", |e: MouseEvent| {
        let Some(btn) = e
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest("button[data-country]").ok().flatten())
        else {
            return;
        };
        let code = btn.get_attribute("data-country").unwrap_or_default();
        PAGE.with_borrow_mut(|p| {
            if let Some(p) = p {
                p.country = (!code.is_empty()).then_some(code);
                p.render_picker();
            }
        });
    });
    on(&find::<EventTarget>("place-search"), "input", |_: Event| {
        PAGE.with_borrow(|p| {
            if let Some(p) = p {
                p.render_place_list();
            }
        });
    });
    on(&find::<EventTarget>("place-list"), "click", |e: MouseEvent| {
        let Some(btn) = e
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest("button[data-link]").ok().flatten())
        else {
            return;
        };
        let Some(link) = btn.get_attribute("data-link") else { return };
        find::<HtmlDialogElement>("picker").close();
        more(false);
        go(link);
    });
    on(&find::<EventTarget>("objects"), "change", |_: Event| {
        let list: HtmlSelectElement = find("objects");
        more(false);
        go(list.value());
        // So that the same object can be picked again.
        list.set_selected_index(0);
    });
    on(&find::<EventTarget>("go"), "submit", |e: Event| {
        e.prevent_default();
        with(|p, view| {
            let field: HtmlInputElement = find("coordinates");
            if view.go(&field.value()) {
                p.leave_world();
                // Puts a phone's keyboard away.
                field.blur().ok();
                more(false);
            } else {
                p.mention("Latitude and longitude, please, like 47.3700, 8.5432");
            }
        });
    });
    on(&find::<EventTarget>("copy"), "click", |_: Event| {
        with(|p, view| {
            let address = window().location();
            let link = p.link(view);
            window().history().and_then(|h| h.replace_state_with_url(&JsValue::NULL, "", Some(&link))).ok();
            let copied = address.href().map(|link| window().navigator().clipboard().write_text(&link));
            p.mention(if copied.is_ok() { "Link copied" } else { "The address bar has the link" });
        });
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
