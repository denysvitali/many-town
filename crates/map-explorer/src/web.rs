//! What src/explore/ calls. The page owns the buttons, this owns the canvas.
use crate::camera::{Camera, Input, BIRD, EYE};
use crate::piece::Piece;
use crate::place::Place;
use crate::scene::Scene;
use js_sys::{Array, Object, Reflect};
use crate::CHANNEL;
use map_render::{Light, MapRenderer, Quality};
use map_runtime::{Decoder, Http, Map, Select, State};
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, Worker};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    backend: &'static str,
    software: bool,
    samples: u32,
    lost: std::sync::Arc<std::sync::atomic::AtomicBool>,
    gl: Option<web_sys::WebGl2RenderingContext>,
}

fn text(e: impl std::fmt::Display) -> JsValue {
    e.to_string().into()
}

impl Gpu {
    /// WebGPU, else WebGL2. A canvas takes one kind of context only, so
    /// WebGPU is probed before the canvas is touched.
    async fn open(canvas: &HtmlCanvasElement) -> Result<Self, JsValue> {
        let instance = |backends| {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backends;
            wgpu::Instance::new(desc)
        };
        let options = |surface| wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: surface, ..Default::default() };
        let software = |a: &wgpu::Adapter| {
            let info = a.get_info();
            let name = info.name.to_ascii_lowercase();
            info.device_type == wgpu::DeviceType::Cpu || ["swiftshader", "llvmpipe", "softpipe", "software"].iter().any(|s| name.contains(s))
        };
        let web = instance(wgpu::Backends::BROWSER_WEBGPU);
        let surface = |instance: &wgpu::Instance| instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone())).map_err(text);
        // In software WebGL2 is the faster one.
        let (adapter, surface) = match web.request_adapter(&options(None)).await.ok().filter(|a| !software(a)) {
            Some(adapter) => (adapter, surface(&web)?),
            None => {
                let gl = instance(wgpu::Backends::GL);
                let surface = surface(&gl)?;
                (gl.request_adapter(&options(Some(&surface))).await.map_err(|_| "This browser has neither WebGPU nor WebGL2.")?, surface)
            }
        };
        let webgpu = adapter.get_info().backend == wgpu::Backend::BrowserWebGpu;
        let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: map_render::limits(adapter.limits()), ..Default::default()
        }).await.map_err(text)?;
        let lost = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |_, _| flag.store(true, std::sync::atomic::Ordering::Relaxed));
        // By default wgpu panics, also over a context that was lost meanwhile.
        device.on_uncaptured_error(std::sync::Arc::new(|e: wgpu::Error| warn(&format!("wgpu: {e}"))));
        let mut config = surface.get_default_config(&adapter, canvas.width().max(1), canvas.height().max(1)).ok_or("The canvas can't be drawn to.")?;
        // The shaders encode sRGB themselves, as not every canvas can.
        if let Some(plain) = surface.get_capabilities(&adapter).formats.iter().find(|f| !f.has_srgb_suffix()) { config.format = *plain; }
        config.view_formats.clear();
        surface.configure(&device, &config);
        let four = [config.format, map_render::DEPTH].iter().all(|f| adapter.get_texture_format_features(*f).flags.sample_count_supported(4));
        Ok(Self {
            software: software(&adapter), backend: if webgpu { "WebGPU" } else { "WebGL2" }, samples: if four { 4 } else { 1 },
            gl: if webgpu { None } else { canvas.get_context("webgl2").ok().flatten().and_then(|c| c.dyn_into().ok()) },
            device, queue, surface, config, lost,
        })
    }

    fn frame(&self) -> Option<wgpu::SurfaceTexture> {
        for _ in 0..2 {
            match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => return Some(f),
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return None,
                _ => self.surface.configure(&self.device, &self.config),
            }
        }
        None
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console)]
    fn warn(text: &str);
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn clock() -> f64;
}

/// Does a job in the worker that `Explorer.open` was given (decoder.ts).
#[wasm_bindgen]
pub fn decode(request: &[u8]) -> Vec<u8> {
    map_runtime::answer::<Piece>(request)
}

fn object(entries: &[(&str, JsValue)]) -> JsValue {
    let out = Object::new();
    for (key, value) in entries { let _ = Reflect::set(&out, &(*key).into(), value); }
    out.into()
}

#[wasm_bindgen]
pub struct Explorer {
    gpu: Gpu,
    scene: Scene,
    input: Input,
    last: Option<f64>,
    /// Averages of the time between moving frames, and spent in them.
    pace: f64,
    cpu: f64,
    /// The longest one lately.
    peak: f64,
    #[cfg(feature = "inspector")]
    inspector: inspector::Inspector,
}

#[wasm_bindgen]
impl Explorer {
    /// `maps` is the store's URL. `link` a place as in the page's hash. The
    /// worker answers each message with `decode`, and ends with this.
    /// `pictures` are the files of `map_render::PICTURES`.
    pub async fn open(canvas: HtmlCanvasElement, maps: String, link: String, low: bool, worker: Worker, pictures: Vec<js_sys::Uint8Array>) -> Result<Explorer, JsValue> {
        console_error_panic_hook::set_once();
        // Attach worker listeners before awaiting GPU init so early worker errors aren't missed.
        let decoder = Decoder::worker(worker, !cfg!(feature = "inspector"));
        let pictures = crate::pictures::decode(&pictures.iter().map(js_sys::Uint8Array::to_vec).collect::<Vec<_>>())?;
        let gpu = Gpu::open(&canvas).await?;
        let place = Place::parse(&link);
        let (at, drop) = place.unwrap_or((Place { lat: 0., lon: 0., height: 2e4, heading: 0., pitch: -4. }, false));
        let budget = crate::tile_budget(low);
        let map = Map::new(Box::new(Http::new(&maps)), Select::Channel(CHANNEL.into()), budget, decoder);
        let renderer = MapRenderer::new(&gpu.device, &gpu.queue, gpu.config.format, gpu.samples, &pictures);
        let mut scene = Scene::new(&gpu.device, &gpu.queue, renderer, map, Camera::new(&at, drop));
        scene.camera.size = [gpu.config.width, gpu.config.height];
        if low || gpu.software { scene.renderer.quality = Quality::LOW; }
        Ok(Self {
            gpu, scene, input: Input::default(), last: None, pace: 16., cpu: 0., peak: 0.,
            #[cfg(feature = "inspector")]
            inspector: Default::default(),
        })
    }

    /// Call on every animation frame while it returns true, and after any
    /// other call. False: nothing moves or loads.
    pub fn frame(&mut self, now: f64) -> bool {
        let dt = self.last.map_or_else(|| self.scene.camera.first_step(&self.input), |l| (now - l) / 1000.);
        let begun = clock();
        self.scene.update(now, dt, &self.input);
        let due = self.scene.upload();
        #[cfg(feature = "inspector")]
        let due = self.inspect() || due;
        let mut moving = false;
        if due {
            if let Some(frame) = self.gpu.frame() {
                let view = frame.texture.create_view(&Default::default());
                self.scene.draw(&view);
                self.gpu.queue.present(frame);
                self.cpu += (clock() - begun - self.cpu) * 0.1;
                if self.last.is_some() && dt < 1. { self.pace += (dt * 1000. - self.pace) * 0.1; }
            }
            moving = true;
        }
        self.peak = (self.peak * 0.995).max(clock() - begun);
        let busy = moving || !self.input.idle() || self.scene.loading();
        self.last = busy.then_some(now);
        busy
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let max = self.gpu.device.limits().max_texture_dimension_2d;
        let (width, height) = (width.clamp(1, max), height.clamp(1, max));
        if (width, height) == (self.gpu.config.width, self.gpu.config.height) { return; }
        (self.gpu.config.width, self.gpu.config.height) = (width, height);
        self.gpu.surface.configure(&self.gpu.device, &self.gpu.config);
        self.scene.camera.size = [width, height];
        self.scene.touch();
    }

    /// Whether the graphics device is gone. Only a new canvas helps.
    pub fn lost(&self) -> bool {
        self.gpu.lost.load(std::sync::atomic::Ordering::Relaxed) || self.gpu.gl.as_ref().is_some_and(|g| g.is_context_lost())
    }

    /// Held keys and buttons, each axis from -1 to 1.
    pub fn steer(&mut self, right: f64, up: f64, ahead: f64, fast: bool) {
        self.input = Input { right, up, ahead, fast };
    }

    /// A finger or button went down: whatever still moves, stops.
    pub fn grab(&mut self) {
        self.scene.camera.grab();
    }

    /// The last one went up. The map glides on for a moment.
    pub fn release(&mut self) {
        self.scene.camera.release();
    }

    /// Radians.
    pub fn look(&mut self, right: f64, up: f64) {
        self.scene.act(|c, world| c.look(right, up, world));
    }

    /// What lay at one point of the canvas comes to another, both -1 to 1
    /// right and up. `spread` is above 1 for closer, `twist` clockwise.
    pub fn pinch(&mut self, x: f64, y: f64, to_x: f64, to_y: f64, spread: f64, twist: f64) {
        self.scene.act(|c, world| c.pinch([x, y], [to_x, to_y], spread.max(1e-3).ln(), twist, world));
    }

    /// Whether fingers and the wheel go anywhere, not down to a street.
    #[wasm_bindgen(js_name = setFree)]
    pub fn set_free(&mut self, free: bool) {
        self.scene.camera.free = free;
    }

    #[wasm_bindgen(js_name = globeHeight)]
    pub fn globe_height(&mut self, metres: f64) {
        self.scene.camera.globe_height = (metres > 0.).then_some(metres);
    }

    #[wasm_bindgen(js_name = takeZoom)]
    pub fn take_zoom(&mut self) -> Vec<f64> {
        self.scene.camera.take_zoom().to_vec()
    }

    /// Published street units, even when their geometry isn't resident.
    pub fn mapped(&self, lat: f64, lon: f64) -> Option<bool> {
        let snapshot = self.scene.map.snapshot()?;
        let id = map_format::TileId::containing(lat.to_radians(), lon.to_radians(), map_format::UNIT);
        Some(lat.abs() <= 85. && snapshot.regions.iter().any(|r| r.units.chunks_exact(2).any(|u| u == [id.x, id.y])))
    }

    /// Resume the street camera at the globe's scale, above the local terrain.
    pub fn descend(&mut self, lat: f64, lon: f64, height: f64) {
        self.scene.go(&Place { lat, lon, height, heading: 0., pitch: -90. }, true);
    }

    /// The wheel at a point, or a trackpad's pinch: farther above 0.
    pub fn wheel(&mut self, x: f64, y: f64, by: f64) {
        self.scene.act(|c, _| c.wheel([x, y], by));
    }

    /// One step closer to a point, on the street along it.
    pub fn approach(&mut self, x: f64, y: f64) -> bool {
        self.scene.act(|c, world| c.approach([x, y], world))
    }

    /// Down to the street.
    pub fn street(&mut self) {
        self.scene.act(|c, world| {
            c.set_ride(false, world);
            c.reach(EYE, world);
        });
    }

    /// To so many metres above the ground, 0 for a bird's view.
    pub fn rise(&mut self, height: f64) {
        self.scene.act(|c, world| c.reach(if height > 0. { height } else { BIRD }, world));
    }

    /// Along the nearest street, from any height. False if there is none.
    pub fn ride(&mut self, on: bool) -> bool {
        self.scene.act(|c, world| c.set_ride(on, world))
    }

    pub fn level(&mut self) {
        self.scene.act(|c, world| c.level(world));
    }

    /// To a place as in a link or typed coordinates.
    pub fn go(&mut self, link: &str) -> bool {
        let Some((place, drop)) = Place::parse(link) else { return false };
        self.scene.go(&place, drop);
        true
    }

    /// Places the camera directly in WGS84 degrees and metres above sea level
    /// so external renderers (such as Three.js) can sync 1:1 with the map.
    #[wasm_bindgen(js_name = setPose)]
    pub fn set_pose(&mut self, lat: f64, lon: f64, height: f64, heading: f64, pitch: f64) {
        self.scene.camera.set_pose(lat, lon, height, heading, pitch);
        self.scene.touch();
    }

    /// Vertical field of view of the map camera, in degrees.
    pub fn fov(&self) -> f64 {
        self.scene.camera.fov().to_degrees()
    }

    /// Ground elevation (metres above sea level) below `under` and whether it is paved.
    #[wasm_bindgen(js_name = groundAt)]
    pub fn ground_at(&self, lat: f64, lon: f64, under: f64) -> JsValue {
        let (lat, lon) = (lat.to_radians(), lon.to_radians());
        let Some(height) = self.scene.ground.below(lat, lon, under) else { return JsValue::NULL };
        let paved = self.scene.ground.paved(map_format::geo::mercator(lat, lon, 16), 16).unwrap_or(false);
        object(&[("height", height.into()), ("paved", paved.into())])
    }

    /// Sweep a rider from one WGS84 position to another. Null while loading,
    /// otherwise the free fraction of the move and the east/south contact normal.
    pub fn sweep(&self, lat: f64, lon: f64, end_lat: f64, end_lon: f64, above: f64, radius: f64) -> JsValue {
        let Some(hit) = self.scene.town().sweep(
            (lat.to_radians(), lon.to_radians()), (end_lat.to_radians(), end_lon.to_radians()), above, radius,
        ) else { return JsValue::NULL };
        object(&[
            ("fraction", hit.fraction.into()), ("east", hit.normal.x.into()),
            ("south", hit.normal.y.into()), ("wall", hit.wall.into()),
        ])
    }

    /// Horizontal push-out vector `[east_m, south_m]` if within `radius` m of a building at `above` m over ground.
    #[wasm_bindgen(js_name = wallPush)]
    pub fn wall_push(&self, lat: f64, lon: f64, above: f64, radius: f64) -> JsValue {
        let Some([e, s]) = self.scene.town().wall_push(lat.to_radians(), lon.to_radians(), above, radius) else {
            return JsValue::NULL;
        };
        let out = Array::new_with_length(2);
        out.set(0, e.into());
        out.set(1, s.into());
        out.into()
    }

    /// Whether the 3D line of sight between two WGS84 points is clear of buildings.
    pub fn visible(&self, lat0: f64, lon0: f64, h0: f64, lat1: f64, lon1: f64, h1: f64) -> bool {
        self.scene.town().clear_line(
            (lat0.to_radians(), lon0.to_radians(), h0),
            (lat1.to_radians(), lon1.to_radians(), h1),
            &self.scene.ground,
        )
    }

    /// Nearest free spot on an open street around `(lat, lon)` facing near `heading` degrees.
    #[wasm_bindgen(js_name = landAt)]
    pub fn land_at(&self, lat: f64, lon: f64, heading: f64) -> JsValue {
        let Some(site) = self.scene.town().land(lat.to_radians(), lon.to_radians(), heading.to_radians(), &self.scene.ground) else {
            return JsValue::NULL;
        };
        let Some(height) = self.scene.ground.top(site.lat, site.lon) else { return JsValue::NULL };
        object(&[
            ("lat", site.lat.to_degrees().into()),
            ("lon", site.lon.to_degrees().into()),
            ("heading", site.heading.to_degrees().into()),
            ("height", height.into()),
        ])
    }

    /// Point `dist` metres ahead along the best matching road lane, for placing dynamic street targets.
    #[wasm_bindgen(js_name = roadAhead)]
    pub fn road_ahead(&self, lat: f64, lon: f64, heading: f64, dist: f64, wish: f64) -> JsValue {
        let (lat_r, lon_r, head_r) = (lat.to_radians(), lon.to_radians(), heading.to_radians());
        let Some(aim) = crate::roads::aim(self.scene.town().tiles(), (lat_r, lon_r), head_r, dist, wish.to_radians()) else {
            return JsValue::NULL;
        };
        let (s, c) = aim.heading.sin_cos();
        let next_lat = lat_r + c * dist / 6_378_137.;
        let next_lon = lon_r + s * dist / (6_378_137. * lat_r.cos().max(1e-6));
        let Some(height) = self.scene.ground.top(next_lat, next_lon) else { return JsValue::NULL };
        object(&[
            ("lat", next_lat.to_degrees().into()),
            ("lon", next_lon.to_degrees().into()),
            ("heading", aim.heading.to_degrees().rem_euclid(360.).into()),
            ("height", height.into()),
        ])
    }

    /// Retain the camera and the loaded tiles when changing the light.
    #[wasm_bindgen(js_name = setLight)]
    pub fn set_light(&mut self, preset: &str) {
        self.scene.renderer.light = match preset {
            "sunset" => Light::SUNSET,
            "night" => Light::NIGHT,
            _ => Light::DAY,
        };
        self.scene.touch();
    }

    #[wasm_bindgen(js_name = setQuality)]
    pub fn set_quality(&mut self, high: bool) {
        self.scene.renderer.quality = if high { Quality::HIGH } else { Quality::LOW };
        self.scene.touch();
    }

    /// Automatic reductions keep the sun's shadows as long as possible.
    #[wasm_bindgen(js_name = lowerQuality)]
    pub fn lower_quality(&mut self) {
        self.scene.renderer.quality = if self.scene.renderer.quality == Quality::HIGH { Quality::BALANCED } else { Quality::LOW };
        self.pace = 16.;
        self.scene.touch();
    }

    pub fn link(&self) -> String {
        self.scene.camera.place().link()
    }

    /// Latitude and longitude in degrees, height above the ground, heading in
    /// degrees, speed in metres per second.
    pub fn whereabouts(&self) -> Vec<f64> {
        let (c, above) = (&self.scene.camera, self.scene.above());
        let p = c.place();
        vec![p.lat, p.lon, above, p.heading, c.speed(above, self.input.fast)]
    }

    // The frame scheduler only needs these two flags. Keep the diagnostics
    // object and ground lookup off the animation path.
    pub fn shown(&self) -> bool { self.scene.shown() }

    pub fn loading(&self) -> bool { self.scene.loading() }

    pub fn status(&self) -> JsValue {
        let tiles = self.scene.map.stats();
        object(&[
            ("riding", self.scene.camera.riding().into()),
            ("state", match self.scene.map.state() {
                State::Loading => "loading",
                State::Ready => "ready",
                State::Incompatible => "incompatible",
                State::Absent => "absent",
                State::Unavailable => "unavailable",
            }.into()),
            ("loading", self.scene.loading().into()),
            ("shown", self.scene.shown().into()),
            ("needed", (tiles.needed as u32).into()),
            ("loaded", (tiles.needed.saturating_sub(tiles.waiting) as u32).into()),
            ("indexing", (tiles.indexing as u32).into()),
            ("requests", (tiles.requests as u32).into()),
            ("failed", (tiles.failed as f64).into()),
            ("corrupt", (tiles.corrupt as f64).into()),
            ("downloaded", (tiles.downloaded_bytes as f64).into()),
            ("tiles", (self.scene.drawn().len() as u32).into()),
            // Nothing to stand on, though all has loaded.
            ("outside", (!self.scene.loading() && !self.scene.grounded()).into()),
            ("software", self.gpu.software.into()),
            ("backend", self.gpu.backend.into()),
            ("high", (self.scene.renderer.quality.shadows > 0).into()),
            ("pace", self.pace.into()),
        ])
    }

    /// `[{id, name, link}]`, empty until the snapshot is there.
    pub fn regions(&self) -> Array {
        self.scene.map.snapshot().iter().flat_map(|s| &s.regions).filter_map(|r| {
            let start = r.start?;
            Some(object(&[
                ("id", r.id.as_str().into()), ("name", r.name.as_str().into()),
                ("link", format!("#{:.7},{:.7},above,{:.1},-38", start.latitude, start.longitude, start.heading).into()),
            ]))
        }).collect()
    }

    /// `[{text, url}]`
    pub fn credits(&self) -> Array {
        self.scene.credits().iter().map(|(text, url)| object(&[("text", text.as_str().into()), ("url", url.as_str().into())])).collect()
    }
}

#[cfg(feature = "inspector")]
mod inspector {
    use super::*;
    use crate::inspect::{self, Label, Layers};
    use glam::DVec3;
    use map_format::proto::{DebugTile, SemanticTile};
    use map_format::TileId;
    use map_render::{Debug, Segment};
    use std::sync::Arc;

    #[derive(Default)]
    pub struct Inspector {
        layers: Layers,
        labels: Vec<Label>,
        picked: Vec<Segment>,
        /// What the overlay was made for.
        made: Option<(DVec3, Layers, Vec<TileId>, usize, usize)>,
        semantic: Vec<Arc<SemanticTile>>,
        debug: Vec<Arc<DebugTile>>,
        again: bool,
    }

    impl Explorer {
        /// Brings the overlay up to date. Returns whether it changed.
        pub(super) fn inspect(&mut self) -> bool {
            let (lat, lon) = (self.scene.camera.lat, self.scene.camera.lon);
            // Loaded at once, so that a click has an answer.
            self.inspector.semantic = self.scene.semantic();
            self.inspector.debug = crate::scene::around(lat, lon).into_iter().filter_map(|id| self.scene.map.debug(id)).collect();
            let i = &mut self.inspector;
            let eye = self.scene.camera.eye();
            let counts = (i.semantic.len(), i.debug.len());
            let same = i.made.as_ref().is_some_and(|m| m.0.distance(eye) < 15. && m.1 == i.layers && m.2 == self.scene.drawn() && (m.3, m.4) == counts);
            if same && !std::mem::take(&mut i.again) { return false; }
            i.made = Some((eye, i.layers, self.scene.drawn().to_vec(), counts.0, counts.1));
            let made = inspect::overlay(i.layers, (lat, lon), &self.scene.ground, self.scene.drawn(), &i.semantic, &i.debug);
            i.labels = made.labels;
            let mut lines = made.lines;
            lines.extend(&i.picked);
            self.scene.renderer.set_lines(lines);
            true
        }
    }

    #[wasm_bindgen]
    impl Explorer {
        /// Overlays by name. False for one that doesn't exist.
        pub fn layer(&mut self, name: &str, on: bool) -> bool {
            let l = &mut self.inspector.layers;
            match name {
                "borders" => l.borders = on,
                "roads" => l.roads = on,
                "evidence" => l.evidence = on,
                "notes" => l.notes = on,
                "wireframe" => self.scene.renderer.wireframe = on,
                _ => return false,
            }
            self.scene.touch();
            true
        }

        /// Colours: 0 the map's own, 1 by level, 2 by material, 3 normals.
        pub fn paint(&mut self, mode: u32) {
            self.scene.renderer.debug = match mode { 1 => Debug::Levels, 2 => Debug::Materials, 3 => Debug::Normals, _ => Debug::Off };
            self.scene.touch();
        }

        /// `[{x, y, text}]` in the picture, -1 to 1 right and up.
        pub fn labels(&self) -> Array {
            let view = self.scene.view();
            let clip = view.clip();
            self.inspector.labels.iter().filter_map(|l| {
                let p = clip * view.pose.relative(l.at).extend(1.);
                (p.w > 1. && p.x.abs() < p.w && p.y.abs() < p.w).then(|| object(&[("x", (p.x / p.w).into()), ("y", (p.y / p.w).into()), ("text", l.text.as_str().into())]))
            }).take(60).collect()
        }

        /// What is at a point of the picture, or null.
        pub fn pick(&mut self, x: f64, y: f64) -> JsValue {
            let ray = self.scene.camera.ray([x, y]);
            let found = inspect::pick(self.scene.camera.eye(), ray, &self.scene.ground, &self.inspector.semantic, &self.inspector.debug);
            self.inspector.again = true;
            self.inspector.picked = found.as_ref().map(|f| f.outline.clone()).unwrap_or_default();
            let Some(f) = found else { return JsValue::NULL };
            let dataset = f.dataset.and_then(|d| self.scene.map.snapshot()?.sources.get(d as usize)).map(|s| format!("{} {}", s.id, s.version));
            object(&[
                ("kind", f.kind.into()), ("id", f.id.to_string().into()), ("source", f.source.as_str().into()), ("evidence", f.evidence.to_lowercase().into()),
                ("confidence", f.confidence.into()), ("dataset", dataset.into()), ("osm", f.osm().into()),
                ("at", format!("{:.7}, {:.7}, {:.2} m", f.at.0, f.at.1, f.at.2).into()),
                ("facts", f.facts.iter().map(|(k, v)| Array::of2(&k.as_str().into(), &v.as_str().into())).collect::<Array>().into()),
            ])
        }

        pub fn stats(&self) -> JsValue {
            let (r, m) = (self.scene.renderer.stats(), self.scene.map.stats());
            let snapshot = self.scene.map.snapshot();
            let sources = snapshot.iter().flat_map(|s| &s.sources)
                .map(|s| object(&[("id", s.id.as_str().into()), ("version", s.version.as_str().into()), ("license", s.license.as_str().into())])).collect::<Array>();
            object(&[
                ("backend", self.gpu.backend.into()), ("cpu", self.cpu.into()), ("peak", self.peak.into()), ("pace", self.pace.into()),
                ("draws", r.draws.into()), ("triangles", (r.triangles as f64).into()), ("instances", r.instances.into()), ("tiles", r.tiles.into()),
                ("gpuBytes", (r.gpu_bytes as f64).into()), ("fixedBytes", (self.scene.fixed_bytes() as f64).into()), ("cpuBytes", (m.cpu_bytes as f64).into()),
                ("downloaded", (m.downloaded_bytes as f64).into()), ("requests", (m.requests as u32).into()), ("waiting", (m.waiting as u32).into()),
                ("known", (m.known as u32).into()), ("failed", (m.failed as f64).into()), ("corrupt", (m.corrupt as f64).into()),
                ("format", snapshot.map(|s| s.format).into()), ("shards", snapshot.map(|s| s.shards.len() as u32).into()), ("sources", sources.into()),
            ])
        }
    }
}
