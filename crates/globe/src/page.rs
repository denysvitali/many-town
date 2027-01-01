//! On-demand frames only. The 3D street viewer is loaded after a destination flight.
use crate::{
    basemap::{self, Basemap},
    draw::Globe,
    tiles, View,
};
use map_format::{TileId, UNIT};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, EventTarget, HtmlElement, HtmlImageElement, KeyboardEvent, MouseEvent, PointerEvent, WheelEvent};

fn window() -> web_sys::Window {
    web_sys::window().unwrap()
}
fn el(id: &str) -> HtmlElement {
    window().document().unwrap().get_element_by_id(id).unwrap().unchecked_into()
}

struct City {
    lat: f64,
    lon: f64,
    name: String,
    link: String,
    marker: HtmlElement,
    count: usize,
    entry: HtmlElement,
    group: usize,
}
struct Flight {
    from: View,
    to: View,
    start: Option<f64>,
    duration: f64,
    link: Option<String>,
}
struct Page {
    globe: Globe,
    map: Basemap,
    coverage: Vec<u32>,
    cities: Vec<City>,
    view: View,
    flight: Option<Flight>,
    pending: bool,
    fingers: Vec<(i32, [f64; 2])>,
    moved: bool,
    down: [f64; 2],
    reduced: bool,
    selection: Option<[f64; 2]>,
    detail: Option<HtmlImageElement>,
}
thread_local! {static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };}
fn with_page(f: impl FnOnce(&mut Page)) {
    PAGE.with_borrow_mut(|slot| {
        if let Some(page) = slot {
            f(page)
        }
    })
}

fn on<E: JsCast + 'static>(target: &EventTarget, kind: &str, f: impl Fn(&mut Page, E) + 'static) {
    let cb = Closure::<dyn Fn(Event)>::new(move |e: Event| with_page(|page| f(page, e.unchecked_into())));
    let options = web_sys::AddEventListenerOptions::new();
    options.set_passive(false);
    target
        .add_event_listener_with_callback_and_add_event_listener_options(kind, cb.as_ref().unchecked_ref(), &options)
        .unwrap();
    cb.forget();
}

fn place(marker: &HtmlElement, x: f64, y: f64) {
    marker.style().set_property("transform", &format!("translate({x:.2}px,{y:.2}px) translate(-50%,-50%)")).unwrap();
    marker.set_hidden(false);
}

impl Page {
    fn schedule(&mut self) {
        if self.pending {
            return;
        }
        self.pending = true;
        let frame = Closure::once_into_js(|time: f64| with_page(|page| page.frame(time)));
        window().request_animation_frame(frame.unchecked_ref()).unwrap();
    }
    fn size(&self) -> (f64, f64, f64) {
        let w = self.globe.canvas.client_width() as f64;
        let h = self.globe.canvas.client_height() as f64;
        (w, h, 0.45 * w.min(h) * self.view.zoom)
    }
    fn update_map(&mut self, time: f64, w: f64, h: f64, r: f64) {
        let target = self.target();
        if target.zoom > 2. && time >= self.map.retry {
            self.map.failed.retain(|(_, until)| *until > time);
            if let Some(url) = &self.map.url {
                for id in
                    self.map.request(target, w, h, r * target.zoom / self.view.zoom, target.zoom > self.view.zoom * 4.)
                {
                    self.map.pending.push(id);
                    let url = url.clone();
                    spawn_local(async move {
                        let result = basemap::load(&url, id).await;
                        with_page(|page| {
                            page.map.pending.retain(|i| *i != id);
                            let now = window().performance().unwrap().now();
                            if result.and_then(|canvas| page.map.insert(&page.globe.gl, id, &canvas, now)).is_err() {
                                page.map.failed.push((id, now + 5000.));
                            }
                            page.schedule();
                        });
                    });
                }
            } else {
                self.map.retry = f64::INFINITY;
                spawn_local(async {
                    let result = basemap::source().await;
                    with_page(|page| {
                        page.map.url = result.ok();
                        page.map.retry =
                            if page.map.url.is_some() { 0. } else { window().performance().unwrap().now() + 5000. };
                        page.schedule();
                    });
                });
            }
        }
        let ids = tiles::visible(self.view, w, h, r);
        let (data, slots, animate) = self.map.uniforms(&ids, self.view, time, self.reduced);
        self.globe.map(&data, &slots, self.view.zoom);
        if animate {
            self.schedule()
        }
    }
    fn area(&self) {
        let panel = el("coverage");
        panel.set_hidden(self.selection.is_none() && self.view.zoom < 256.);
        if panel.hidden() {
            return;
        }
        let [lat, lon] = self.selection.unwrap_or([self.view.lat, self.view.lon]);
        let unit = TileId::containing(lat, lon, UNIT);
        let mapped = lat.to_degrees().abs() <= 85. && self.coverage.binary_search(&((unit.y << UNIT) | unit.x)).is_ok();
        let link = el("area-link");
        let (message, label, href) = if mapped {
            ("Mapped in 3D", "Explore", format!("#{:.7},{:.7},above,0,-38", lat.to_degrees(), lon.to_degrees()))
        } else {
            ("Not mapped in 3D yet", "Add your town", "#join".to_string())
        };
        if link.get_attribute("href").as_ref() != Some(&href) || el("area").text_content().as_deref() != Some(message) {
            el("area").set_text_content(Some(message));
            link.set_text_content(Some(label));
            let _ = link.set_attribute("href", &href);
        }
    }
    fn frame(&mut self, time: f64) {
        self.pending = false;
        let (w, h, _) = self.size();
        if w == 0. || h == 0. {
            self.flight = None;
            return;
        }
        let mut arrival = None;
        if let Some(f) = &mut self.flight {
            let t = if self.reduced { 1. } else { ((time - *f.start.get_or_insert(time)) / f.duration).min(1.) };
            self.view = f.from.towards(f.to, t * t * (3. - 2. * t));
            if t < 1. {
                self.schedule()
            } else if let Some(link) = self.flight.take().unwrap().link {
                arrival = Some(link);
            }
        }
        if self.view.zoom > 1.6 && self.detail.is_none() {
            let image: HtmlImageElement = el("detail").unchecked_into();
            image.set_src(&image.get_attribute("data-src").unwrap());
            self.detail = Some(image);
        }
        let (_, _, r) = self.size();
        self.update_map(time, w, h, r);
        self.globe.render(self.view, w, h, r);
        if let Some(link) = arrival {
            // Keep the last frame behind the 3D loading bar instead of switching cities.
            if let Ok(url) = self.globe.canvas.to_data_url_with_type("image/jpeg") {
                el("still").unchecked_into::<HtmlImageElement>().set_src(&url);
            }
            let _ = window().location().set_hash(&link);
            return;
        }
        let project = |lat, lon| self.view.project(lat, lon).map(|[x, y]| [w / 2. + x * r, h / 2. + y * r]);
        // Reuse each city's button as the representative of screen-space neighbours.
        let mut groups: Vec<(usize, f64, f64, usize)> = Vec::new();
        for (i, city) in self.cities.iter_mut().enumerate() {
            city.group = i;
            let Some([x, y]) = project(city.lat, city.lon).filter(|[x, y]| *x >= 0. && *x < w && *y >= 0. && *y < h)
            else {
                city.marker.set_hidden(true);
                continue;
            };
            if let Some(group) = groups.iter_mut().find(|(_, a, b, _)| (x - a).hypot(y - b) < 42.) {
                city.group = group.0;
                group.3 += 1;
                city.marker.set_hidden(true);
            } else {
                groups.push((i, x, y, 1));
            }
        }
        for (i, x, y, count) in groups {
            let city = &mut self.cities[i];
            if count != city.count {
                city.count = count;
                let label = if count == 1 {
                    format!("Explore {} in 3D", city.name)
                } else {
                    format!("Zoom into {count} cities")
                };
                city.marker.set_class_name(if count == 1 { "pin single" } else { "pin" });
                city.marker.set_text_content((count > 1).then(|| count.to_string()).as_deref());
                city.marker.set_attribute("aria-label", &label).unwrap();
                city.marker.set_title(&label);
            }
            place(&city.marker, x, y);
        }
        let selection = el("selection");
        self.selection =
            self.selection.filter(|[a, b]| project(*a, *b).is_some_and(|[x, y]| x >= 0. && y >= 0. && x < w && y < h));
        self.area();
        if let Some([x, y]) = self.selection.and_then(|[a, b]| project(a, b)) {
            place(&selection, x, y);
        } else {
            selection.set_hidden(true)
        }
    }
    fn fly(&mut self, to: View, duration: f64, link: Option<String>) {
        self.flight = Some(Flight { from: self.view, to, start: None, duration, link });
        self.schedule();
    }
    fn target(&self) -> View {
        self.flight.as_ref().map_or(self.view, |f| f.to)
    }
    fn zoom(&mut self, factor: f64, at: [f64; 2]) {
        self.selection = None;
        let target = (self.target().zoom * factor).clamp(1., View::MAX);
        self.fly(self.view.magnify(target / self.view.zoom, at), 280., None);
    }
    fn visit(&mut self, i: usize, cluster: bool) {
        let city = &self.cities[i];
        let more = cluster && city.count > 1;
        if more && self.view.zoom >= View::MAX - 0.01 {
            for r in &self.cities {
                r.entry.set_hidden(r.group != i);
            }
            el("cities").set_hidden(false);
            el("missing").set_hidden(true);
            el("reset").set_hidden(false);
            el("city-search").unchecked_into::<web_sys::HtmlInputElement>().set_value("");
            let _ = city.entry.focus();
            return;
        }
        let zoom = if more { (self.view.zoom * 6.).min(View::MAX) } else { View::MAX };
        let to = View { lat: city.lat, lon: city.lon, zoom };
        let link = (!more).then(|| city.link.clone());
        if cluster {
            el("reset").click();
        }
        self.selection = None;
        self.fly(to, if more { 850. } else { 1100. }, link);
    }
    fn point(&self, x: i32, y: i32) -> [f64; 2] {
        let rect = self.globe.canvas.get_bounding_client_rect();
        let (w, h, r) = self.size();
        [(x as f64 - rect.left() - w / 2.) / r, (y as f64 - rect.top() - h / 2.) / r]
    }
    fn pointer(&mut self, e: PointerEvent) {
        let id = e.pointer_id();
        let p = [e.client_x() as f64, e.client_y() as f64];
        let distance = |[x, y]: [f64; 2], [a, b]: [f64; 2]| (x - a).hypot(y - b);
        if e.type_() == "pointerdown" {
            if e.button() != 0 {
                return;
            }
            self.flight = None;
            self.moved = !self.fingers.is_empty();
            self.down = p;
            self.fingers.push((id, p));
            let _ = self.globe.canvas.set_pointer_capture(id);
            return;
        }
        let Some(i) = self.fingers.iter().position(|(n, _)| *n == id) else { return };
        if e.type_() != "pointermove" {
            self.fingers.remove(i);
            if !self.moved && e.type_() == "pointerup" {
                self.selection = self.view.pick(self.point(e.client_x(), e.client_y()));
                if let Some([lat, lon]) = self.selection {
                    let zoom = self.view.zoom.max(512.);
                    self.fly(View { lat, lon, zoom }, 850., None);
                }
            }
            return;
        }
        if !self.moved && distance(p, self.down) < 4. {
            return;
        }
        self.selection = None;
        self.moved = true;
        let old = std::mem::replace(&mut self.fingers[i].1, p);
        let (_, _, r) = self.size();
        if self.fingers.len() == 2 {
            let other = self.fingers[1 - i].1;
            let ratio = distance(p, other) / distance(old, other).max(1.);
            let mid = |i: usize| ((other[i] + old[i]) / 2.) as i32;
            self.view = self.view.magnify(ratio, self.point(mid(0), mid(1)));
        }
        let scale = r * self.fingers.len() as f64;
        self.view = self.view.rotate((p[0] - old[0]) / scale, (p[1] - old[1]) / scale);
        self.schedule();
    }
}

#[wasm_bindgen]
pub fn start() -> Result<(), JsValue> {
    let canvas = el("globe");
    let globe = Globe::new(canvas.clone().unchecked_into(), &el("earth-image").unchecked_into())?;
    let reduced = window().match_media("(prefers-reduced-motion: reduce)")?.is_some_and(|m| m.matches());
    let mut cities = Vec::new();
    let entries = el("cities").query_selector_all("a")?;
    for n in 0..entries.length() {
        let entry: HtmlElement = entries.get(n).unwrap().unchecked_into();
        let link = entry.get_attribute("href").unwrap();
        let mut fields = link.trim_start_matches('#').split(',');
        let (Some(a), Some(b)) = (fields.next(), fields.next()) else { continue };
        let (Ok(lat), Ok(lon)) = (a.parse::<f64>(), b.parse::<f64>()) else { continue };
        let name = entry.first_child().unwrap().text_content().unwrap_or_default().trim().to_owned();
        let marker: HtmlElement = window().document().unwrap().create_element("button")?.unchecked_into();
        marker.set_hidden(true);
        el("markers").append_child(&marker)?;
        let i = cities.len();
        on(&marker, "click", move |page, _: Event| page.visit(i, true));
        on(&entry, "click", move |page, e: MouseEvent| {
            if !(e.ctrl_key() || e.meta_key() || e.shift_key() || e.alt_key() || page.reduced) {
                e.prevent_default();
                page.visit(i, false);
            }
        });
        cities.push(City {
            lat: lat.to_radians(),
            lon: lon.to_radians(),
            link,
            name,
            marker,
            entry,
            group: i,
            count: 0,
        });
    }
    for kind in ["pointerdown", "pointermove", "pointerup", "pointercancel", "lostpointercapture"] {
        on(&canvas, kind, Page::pointer);
    }
    on(&el("earth"), "wheel", |page, e: WheelEvent| {
        e.prevent_default();
        let amount = e.delta_y() * if e.delta_mode() == 0 { 0.003 } else { 0.1 };
        page.zoom((-amount.clamp(-1., 1.)).exp(), page.point(e.client_x(), e.client_y()));
    });
    on(&canvas, "keydown", |page, e: KeyboardEvent| {
        page.selection = None;
        let step = 0.25 / page.view.zoom;
        match e.key().as_str() {
            "+" | "=" => page.zoom(2., [0., 0.]),
            "-" => page.zoom(0.5, [0., 0.]),
            "Home" => page.fly(View::HOME, 850., None),
            "ArrowLeft" => page.fly(page.target().rotate(step, 0.), 180., None),
            "ArrowRight" => page.fly(page.target().rotate(-step, 0.), 180., None),
            "ArrowUp" => page.fly(page.target().rotate(0., step), 180., None),
            "ArrowDown" => page.fly(page.target().rotate(0., -step), 180., None),
            _ => return,
        }
        e.prevent_default();
    });
    for (id, factor) in [("closer", 2.), ("farther", 0.5)] {
        on(&el(id), "click", move |page, _: Event| page.zoom(factor, [0., 0.]));
    }
    on(&el("area-link"), "click", |page, e: MouseEvent| {
        if e.ctrl_key() || e.meta_key() || e.shift_key() || e.alt_key() {
            return;
        }
        if let Some(link) = el("area-link").get_attribute("href").filter(|s| s != "#join") {
            e.prevent_default();
            let [lat, lon] = page.selection.unwrap_or([page.view.lat, page.view.lon]);
            page.fly(View { lat, lon, zoom: View::MAX }, 650., Some(link));
        }
    });
    on(&el("home"), "click", |page, _: Event| {
        el("reset").click();
        page.selection = None;
        page.fly(View::HOME, 850., None);
    });
    on(&window(), "resize", |page, _: Event| page.schedule());
    on(&el("detail"), "load", |page, _: Event| {
        if let Some(img) = &page.detail {
            let _ = page.globe.texture(img);
            page.schedule();
        }
    });
    on(&canvas, "webglcontextlost", |_, _: Event| {
        let _ = el("earth").class_list().remove_1("ready");
    });
    el("earth").class_list().add_1("ready")?;
    let coverage = canvas
        .get_attribute("data-coverage")
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse().ok())
        .collect();
    let mut page = Page {
        map: Basemap::default(),
        coverage,
        globe,
        cities,
        view: View::HOME,
        flight: None,
        pending: false,
        fingers: vec![],
        moved: false,
        down: [0.; 2],
        reduced,
        selection: None,
        detail: None,
    };
    page.schedule();
    PAGE.with_borrow_mut(|slot| *slot = Some(page));
    Ok(())
}
