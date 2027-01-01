//! Fetch only visible OpenMapTiles. Rasterise once into a bounded GPU cache.
use crate::{
    tiles::{fallback, visible, GRID, SIDE, SLOTS},
    vector::{Step, Tile},
    View,
};
use map_format::{geo::mercator, TileId};
use prost::Message;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Response, WebGl2RenderingContext as Gl};

async fn fetch(url: &str) -> Result<Response, JsValue> {
    let response: Response =
        wasm_bindgen_futures::JsFuture::from(web_sys::window().unwrap().fetch_with_str(url)).await?.dyn_into()?;
    if !response.ok() {
        return Err(response.status().into());
    }
    Ok(response)
}

pub async fn source() -> Result<String, JsValue> {
    let response = fetch("https://tiles.openfreemap.org/planet").await?;
    let json = wasm_bindgen_futures::JsFuture::from(response.json()?).await?;
    let tiles = js_sys::Reflect::get(&json, &"tiles".into())?;
    js_sys::Reflect::get(&tiles, &0.into())?
        .as_string()
        .filter(|url| url.starts_with("https://tiles.openfreemap.org/"))
        .ok_or("Missing tile URL".into())
}

pub async fn load(template: &str, id: TileId) -> Result<HtmlCanvasElement, JsValue> {
    let url =
        template.replace("{z}", &id.z.to_string()).replace("{x}", &id.x.to_string()).replace("{y}", &id.y.to_string());
    let response = fetch(&url).await?;
    let buffer = wasm_bindgen_futures::JsFuture::from(response.array_buffer()?).await?;
    let bytes = js_sys::Uint8Array::new(&buffer);
    if bytes.length() > 8_000_000 {
        return Err("Oversized tile".into());
    }
    let tile = Tile::decode(bytes.to_vec().as_slice()).map_err(|_| "Invalid vector tile")?;
    let canvas: HtmlCanvasElement =
        web_sys::window().unwrap().document().unwrap().create_element("canvas")?.dyn_into()?;
    canvas.set_width(SIDE as u32);
    canvas.set_height(SIDE as u32);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d")?.unwrap().dyn_into()?;
    ctx.set_fill_style_str("#254136");
    ctx.fill_rect(0., 0., SIDE.into(), SIDE.into());
    ctx.set_line_join("round");
    for (name, color, width) in [
        ("landcover", "#30573e", 0.),
        ("landuse", "#44574c", 0.),
        ("park", "#386943", 0.),
        ("water", "#144768", 0.),
        ("waterway", "#24618a", 1.2),
        ("building", "#849286", 0.),
        ("boundary", "#9bb8aa", 0.7),
        ("transportation", "#edcf89", if id.z >= 12 { 1.6 } else { 1. }),
    ] {
        let Some(layer) = tile.layers.iter().find(|l| l.name == name) else { continue };
        let scale = SIDE as f64 / layer.extent.unwrap_or(4096).max(1) as f64;
        ctx.set_transform(scale, 0., 0., scale, 0., 0.)?;
        ctx.set_fill_style_str(color);
        ctx.set_stroke_style_str(color);
        ctx.set_line_width(width / scale);
        ctx.begin_path();
        for feature in &layer.features {
            if feature.kind != if width > 0. { 2 } else { 3 } {
                continue;
            }
            feature
                .trace(|step| match step {
                    Step::Move(x, y) => ctx.move_to(x, y),
                    Step::Line(x, y) => ctx.line_to(x, y),
                    Step::Close => ctx.close_path(),
                })
                .ok_or("Invalid geometry")?;
        }
        if width > 0. {
            ctx.stroke()
        } else {
            ctx.fill()
        }
    }
    Ok(canvas)
}

struct Entry {
    id: TileId,
    used: f64,
    shown: Option<f64>,
}
#[derive(Default)]
pub struct Basemap {
    pub url: Option<String>,
    pub pending: Vec<TileId>,
    pub retry: f64,
    pub failed: Vec<(TileId, f64)>,
    entries: Vec<Entry>,
}

impl Basemap {
    pub fn insert(&mut self, gl: &Gl, id: TileId, canvas: &HtmlCanvasElement, time: f64) -> Result<(), JsValue> {
        gl.active_texture(Gl::TEXTURE1);
        let result = self.upload(gl, id, canvas, time);
        gl.active_texture(Gl::TEXTURE0);
        result
    }
    fn upload(&mut self, gl: &Gl, id: TileId, canvas: &HtmlCanvasElement, time: f64) -> Result<(), JsValue> {
        if self.entries.is_empty() {
            let texture = gl.create_texture().ok_or("No atlas")?;
            gl.bind_texture(Gl::TEXTURE_2D, Some(&texture));
            gl.tex_storage_2d(Gl::TEXTURE_2D, 1, Gl::RGBA8, GRID * SIDE, GRID * SIDE);
            gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, Gl::LINEAR as i32);
        }
        let slot = if self.entries.len() < SLOTS {
            self.entries.len()
        } else {
            self.entries.iter().enumerate().min_by(|(_, a), (_, b)| a.used.total_cmp(&b.used)).unwrap().0
        };
        gl.tex_sub_image_2d_with_u32_and_u32_and_html_canvas_element(
            Gl::TEXTURE_2D,
            0,
            slot as i32 % GRID * SIDE,
            slot as i32 / GRID * SIDE,
            Gl::RGBA,
            Gl::UNSIGNED_BYTE,
            canvas,
        )?;
        let entry = Entry { id, used: time, shown: None };
        if slot == self.entries.len() {
            self.entries.push(entry)
        } else {
            self.entries[slot] = entry
        }
        Ok(())
    }

    pub fn request(&self, view: View, w: f64, h: f64, r: f64, flight: bool) -> Vec<TileId> {
        let mut ids = visible(view, w, h, r);
        // Have a regional map ready on the way down, before street detail arrives.
        if let Some(&centre) = ids.first().filter(|_| flight) {
            for z in [8, 4] {
                if centre.z > z + 1 {
                    ids.insert(1, centre.ancestor(z));
                }
            }
        }
        let mut requests = Vec::new();
        for id in ids.into_iter().filter_map(|id| fallback(id, &self.failed)) {
            if self.pending.len() + requests.len() >= 4 {
                break;
            }
            if !self.pending.contains(&id) && !requests.contains(&id) && !self.entries.iter().any(|e| e.id == id) {
                requests.push(id);
            }
        }
        requests
    }

    pub fn uniforms(
        &mut self,
        ids: &[TileId],
        view: View,
        time: f64,
        reduced: bool,
    ) -> ([f32; SLOTS * 4], [i32; SLOTS], bool) {
        let mut data = [0.; SLOTS * 4];
        let mut animate = false;
        // Look up only visible slots, finest first. The shader stops at its first hit.
        let mut slots = [0; SLOTS];
        let mut active: Vec<_> = self
            .entries
            .iter_mut()
            .enumerate()
            .filter(|(_, e)| ids.iter().any(|id| id.z >= e.id.z && id.ancestor(e.id.z) == e.id))
            .collect();
        active.sort_unstable_by_key(|(_, e)| std::cmp::Reverse(e.id.z));
        for (i, (slot, e)) in active.into_iter().enumerate() {
            slots[i] = slot as i32;
            if ids.contains(&e.id) {
                e.used = time
            }
            let n = (1 << e.id.z) as f64;
            let [x, y] = mercator(view.lat, view.lon, e.id.z);
            let dx = (x - e.id.x as f64 + n * 0.5).rem_euclid(n) - n * 0.5;
            let fade = if reduced { 1. } else { ((time - *e.shown.get_or_insert(time)) / 280.).clamp(0., 1.) };
            animate |= fade < 1.;
            data[i * 4..i * 4 + 4].copy_from_slice(&[dx as f32, (y - e.id.y as f64) as f32, n as f32, fade as f32]);
        }
        (data, slots, animate)
    }
}
