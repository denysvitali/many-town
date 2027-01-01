//! The second canvas shares the stage and its input. Keep the last 3D frame
//! underneath until the globe has covered it, and vice versa on descent.
use super::*;
use crate::orbit::{radius, scale, Orbit, ENTER, EXIT};
use globe::{
    basemap::{self, Basemap},
    draw::Globe,
    tiles,
};
use web_sys::HtmlImageElement;

pub(super) struct Earth {
    globe: Globe,
    map: Basemap,
    pub(super) reduced: bool,
    detail: Option<HtmlImageElement>,
}

pub(super) fn load(assets: String) {
    spawn_local(async move {
        let Ok(img) = HtmlImageElement::new() else { return };
        img.set_src(&format!("{assets}earth.jpg"));
        if JsFuture::from(img.decode()).await.is_err() {
            return;
        }
        let canvas: HtmlCanvasElement = document().create_element("canvas").unwrap().unchecked_into();
        canvas.set_id("orbit");
        canvas.set_hidden(true);
        let Ok(globe) = Globe::new(canvas, &img) else { return };
        let reduced =
            window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|q| q.matches());
        PAGE.with_borrow_mut(|page| {
            let Some(page) = page else { return };
            if let Some(view) = &page.view {
                view.globe_height(EXIT)
            }
            page.earth = Some(Earth { globe, map: Basemap::default(), reduced, detail: None });
        });
        wake();
    });
}

fn update(act: impl FnOnce(&mut Earth)) {
    PAGE.with_borrow_mut(|p| {
        if let Some(earth) = p.as_mut().and_then(|p| p.earth.as_mut()) {
            act(earth)
        }
    });
    wake();
}

impl Earth {
    fn draw(&mut self, orbit: &Orbit, time: f64, assets: &str) -> bool {
        let [w, h] = stage_size();
        let r = radius([w, h]) * orbit.view.zoom;
        let canvas = &self.globe.canvas;
        if !canvas.is_connected() {
            find::<Element>("stage").append_child(canvas).ok();
        }
        canvas.set_hidden(false);
        if orbit.view.zoom < 10. && self.detail.is_none() {
            if let Ok(image) = HtmlImageElement::new() {
                image.set_src(&format!("{assets}earth-detail.jpg"));
                self.detail = Some(image.clone());
                spawn_local(async move {
                    if JsFuture::from(image.decode()).await.is_ok() {
                        update(|earth| {
                            let _ = earth.globe.texture(&image);
                        });
                    }
                });
            }
        }
        let view = orbit.view;
        if view.zoom > 2. && time >= self.map.retry {
            self.map.failed.retain(|(_, until)| *until > time);
            if let Some(url) = &self.map.url {
                for id in self.map.request(view, w, h, r, self.map.pending.is_empty() && orbit.share < 1.) {
                    self.map.pending.push(id);
                    let url = url.clone();
                    spawn_local(async move {
                        let result = basemap::load(&url, id).await;
                        update(|page| {
                            page.map.pending.retain(|i| *i != id);
                            let now = window().performance().unwrap().now();
                            if result.and_then(|canvas| page.map.insert(&page.globe.gl, id, &canvas, now)).is_err() {
                                page.map.failed.push((id, now + 5000.));
                            }
                        });
                    });
                }
            } else {
                self.map.retry = f64::INFINITY;
                spawn_local(async {
                    let result = basemap::source().await;
                    update(|page| {
                        page.map.url = result.ok();
                        page.map.retry =
                            if page.map.url.is_some() { 0. } else { window().performance().unwrap().now() + 5000. };
                    });
                });
            }
        }
        let ids = tiles::visible(view, w, h, r);
        let (data, slots, animate) = self.map.uniforms(&ids, view, time, self.reduced);
        self.globe.map(&data, &slots, view.zoom);
        self.globe.reveal(orbit.share);
        self.globe.render(view, w, h, r);
        animate
    }
}

impl Page {
    pub(super) fn zoom_by(&mut self, view: &View, at: Point, by: f64) {
        self.at.clear();
        if let Some(o) = &mut self.orbit {
            if by > 0. {
                o.landing = false;
            }
            o.wheel(at, by);
        } else {
            view.wheel(at[0], at[1], by)
        }
    }

    pub(super) fn leave_world(&mut self) {
        self.orbit = None;
        if let Some(e) = &self.earth {
            e.globe.canvas.set_hidden(true);
        }
        body().class_list().remove_1("orbit").ok();
        self.described = f64::NEG_INFINITY;
        say("");
    }

    pub(super) fn link(&self, view: &View) -> String {
        self.orbit.as_ref().map_or_else(|| view.link(), Orbit::link)
    }

    // Keep the 3D renderer asleep when the map is a globe. The two different
    // thresholds prevent oscillation when terrain height is refined.
    pub(super) fn enter_world(&mut self, view: &View) {
        if self.earth.is_none() || !whole() {
            return;
        }
        let at = view.whereabouts();
        let covered = view.mapped(at[0], at[1]);
        if covered.is_none() || (covered == Some(true) && at[2] < EXIT) {
            return;
        }
        let zoom = scale(stage_size(), view.fov()) / at[2].max(1000.);
        let mut o = Orbit::new(at[0], at[1], zoom);
        let motion = view.take_zoom();
        o.wheel([motion[0], motion[1]], motion[2].max(0.));
        if !view.view_shown() {
            o.share = 1.;
        }
        self.orbit = Some(o);
        self.riding = false;
        self.stop_walking(view);
    }

    pub(super) fn world_frame(&mut self, view: &View, time: f64) -> bool {
        if !self.introduced {
            self.introduce(view);
        }
        let o = self.orbit.as_mut().unwrap();
        let earth = self.earth.as_mut().unwrap();
        let dt = o.elapsed(time);
        let size = stage_size();
        let key = |a: &str, b: &str| f64::from(self.held.contains(a)) - f64::from(self.held.contains(b));
        let up = key("KeyE", "KeyQ");
        let dx = key("KeyD", "KeyA") + key("ArrowRight", "ArrowLeft");
        let dy = key("KeyW", "KeyS") + key("ArrowUp", "ArrowDown");
        if !o.landing {
            if up != 0. {
                o.wheel([0.; 2], up * dt * 1.8);
            }
            o.step(size, dt);
            if dx != 0. || dy != 0. {
                o.view = o.view.rotate(-dx * dt / o.view.zoom, dy * dt / o.view.zoom);
            }
        }
        let [lat, lon] = o.coords();
        let mapped = view.mapped(lat, lon);
        let height = scale(size, view.fov()) / o.view.zoom;
        let mut again = false;
        if mapped.is_none() {
            again = view.frame(time) || view.mapped(lat, lon).is_some();
        }
        if !o.landing && height <= ENTER && mapped == Some(true) && o.pull <= 0. && self.fingers.is_empty() {
            view.descend(lat, lon, height.max(360.));
            o.landing = true;
        }
        let mut ready = false;
        if o.landing {
            again = view.frame(time);
            ready = view.view_shown() && !view.status().outside();
        }
        if o.fade(dt, earth.reduced, ready) {
            if o.pull < 0. {
                view.wheel(o.at[0], o.at[1], o.pull);
            }
            self.leave_world();
            return true;
        }
        let class = body().class_list();
        class.add_2("orbit", "shown").ok();
        class.remove_2("busy", "low").ok();
        let close = o.view.zoom >= 128.;
        let mode = if o.landing {
            "Loading 3D…"
        } else if !close {
            "World"
        } else if mapped == Some(true) {
            "Zoom in for 3D"
        } else {
            "OpenStreetMap"
        };
        find::<Element>("where").set_text_content(Some(&format!("{lat:.5}, {lon:.5} · {mode}")));
        if close && mapped == Some(false) {
            say(OUTSIDE)
        } else if now() - self.said > 2500. {
            say("")
        }
        again |= earth.draw(o, time, &self.assets);
        again || !self.held.is_empty() || (!o.landing && o.pull != 0.) || ready || o.share < 1.
    }
}
