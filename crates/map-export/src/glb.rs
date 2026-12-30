//! Exports `RenderTile` geometry and props to glTF 2.0 (`.glb`).
//!
//! Coordinates are right-handed glTF metres (`+X` east, `+Y` up, `+Z` south)
//! in the tangent plane at `(origin_lat, origin_lon)` using the exact WGS84
//! placement formula from `map_format::geo`.
use crate::materials::{self, MaterialSpec};
use crate::store::Bbox;
use glam::{DVec3, Vec3};
use map_format::geo::{self, TileId};
use map_format::mesh::Copy as PropCopy;
use map_format::proto::{Finish, Material, Model, RenderTile, Source};
use map_format::RENDER_EXTENT;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Vertical origin for exported `.glb` meshes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ElevationMode {
    /// `y = 0` is the local ground/lowest terrain elevation near the origin.
    Ground,
    /// `y = 0` is WGS84 ellipsoid / sea level at the origin.
    Sea,
    /// `y = 0` is a specific height in metres above the WGS84 ellipsoid.
    Fixed(f64),
}

#[derive(Clone, Debug)]
pub struct GlbOptions {
    pub origin_lat: f64,
    pub origin_lon: f64,
    pub elevation: ElevationMode,
    /// Optional clip bounding box (triangles whose centroid is outside are skipped).
    pub clip: Option<Bbox>,
    /// Include stylized proxy geometry for instanced props (trees, lamps, furniture).
    pub include_props: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct CreditEntry {
    pub id: String,
    pub credit: String,
    pub license: String,
    pub version: String,
    pub url: String,
}

impl From<&Source> for CreditEntry {
    fn from(s: &Source) -> Self {
        Self {
            id: s.id.clone(),
            credit: s.credit.clone(),
            license: s.license.clone(),
            version: s.version.clone(),
            url: s.url.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct GlbSummary {
    pub bytes: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub materials: usize,
    pub props: usize,
    pub origin: [f64; 2],
    pub elevation_m: f64,
}

#[derive(Default)]
struct PrimitiveBuf {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 3]>,
    indices: Vec<u32>,
    tinted: bool,
}

impl PrimitiveBuf {
    fn push_tri(&mut self, p: [[f32; 3]; 3], n: [f32; 3], color: Option<[f32; 3]>) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&p);
        self.normals.extend_from_slice(&[n, n, n]);
        if let Some(c) = color {
            self.colors.extend_from_slice(&[c, c, c]);
            self.tinted = true;
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
}

/// Converts a tile-space point `(x, y, h_mm)` into ECEF using `TileId::place`.
fn tile_ecef(id: TileId, base_m: f64, at: [i32; 3]) -> DVec3 {
    let u = f64::from(at[0]) / RENDER_EXTENT;
    let v = f64::from(at[1]) / RENDER_EXTENT;
    let h = base_m + f64::from(at[2]) * 0.001;
    id.place(u, v, h)
}

/// Tangent frame at `(lat_deg, lon_deg, height_m)` with `+X` east, `+Y` up, `+Z` south.
pub struct LocalFrame {
    pub origin_ecef: DVec3,
    pub axes: [DVec3; 3],
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub elevation_m: f64,
}

impl LocalFrame {
    pub fn new(lat_deg: f64, lon_deg: f64, elevation_m: f64) -> Self {
        let (lat, lon) = (lat_deg.to_radians(), lon_deg.to_radians());
        Self { origin_ecef: geo::ecef(lat, lon, elevation_m), axes: geo::axes(lat, lon), lat_deg, lon_deg, elevation_m }
    }

    pub fn project(&self, ecef: DVec3) -> [f32; 3] {
        let d = ecef - self.origin_ecef;
        [d.dot(self.axes[0]) as f32, d.dot(self.axes[1]) as f32, d.dot(self.axes[2]) as f32]
    }
}

/// Estimates ground elevation directly at `(origin_lat, origin_lon)` by
/// finding the nearest ground vertex in horizontal `(east, south)` distance.
fn estimate_ground_elevation(tiles: &[RenderTile], origin_lat: f64, origin_lon: f64) -> f64 {
    let (lat, lon) = (origin_lat.to_radians(), origin_lon.to_radians());
    let origin_ecef = geo::ecef(lat, lon, 0.0);
    let [east, _, south] = geo::axes(lat, lon);
    let mut best_horiz_d2 = f64::INFINITY;
    let mut best_h = None;
    for tile in tiles {
        let Some(id) = TileId::new(tile.z as u8, tile.x, tile.y) else { continue };
        let base_m = f64::from(tile.base_cm) * 0.01;
        for mesh in &tile.meshes {
            let mat = mesh.kind();
            if !matches!(
                mat,
                Material::Asphalt | Material::Paving | Material::Grass | Material::Land | Material::Gravel
            ) {
                continue;
            }
            let Ok(tris) = mesh.decode() else { continue };
            for v in &tris.vertices {
                let p = tile_ecef(id, base_m, v.at);
                let d = p - origin_ecef;
                let dx = d.dot(east);
                let dz = d.dot(south);
                let d2 = dx * dx + dz * dz;
                if d2 < best_horiz_d2 {
                    best_horiz_d2 = d2;
                    best_h = Some(base_m + f64::from(v.at[2]) * 0.001);
                }
            }
        }
    }
    if let Some(h) = best_h {
        return h;
    }
    tiles.iter().map(|t| f64::from(t.base_cm) * 0.01).fold(f64::INFINITY, f64::min).clamp(-500.0, 1e9)
}

#[derive(Clone, Debug, Serialize)]
struct ExportedProp {
    model: String,
    at: [f32; 3],
    yaw_rad: f32,
    height_m: f32,
    width_m: f32,
}

pub fn model_slug(model: Model) -> &'static str {
    match model {
        Model::Unspecified => "prop",
        Model::TreeBroadleaf => "tree-broadleaf",
        Model::TreeConifer => "tree-conifer",
        Model::Shrub => "shrub",
        Model::Lamp => "lamp",
        Model::TrafficLight => "traffic-light",
        Model::SignCrossing => "sign-crossing",
        Model::Bollard => "bollard",
        Model::Bench => "bench",
        Model::BusShelter => "bus-shelter",
        Model::BicycleRack => "bicycle-rack",
        Model::TreePalm => "tree-palm",
        Model::Railing => "railing",
        Model::TreeGrate => "tree-grate",
        Model::TreePit => "tree-pit",
        Model::CafeSet => "cafe-set",
        Model::CafeTable => "cafe-table",
        Model::Chain => "chain",
        Model::WasteBasket => "waste-basket",
        Model::Bicycle => "bicycle",
        Model::Fountain => "fountain",
        Model::DrinkingFountain => "drinking-fountain",
        Model::Kiosk => "kiosk",
        Model::PostBox => "post-box",
        Model::StreetCabinet => "street-cabinet",
        Model::Drain => "drain",
        Model::Manhole => "manhole",
        Model::LampSuspended => "lamp-suspended",
        Model::LampWall => "lamp-wall",
        Model::Lantern => "lantern",
        Model::Mast => "mast",
        Model::BusStop => "bus-stop",
        Model::AdvertisingColumn => "advertising-column",
        Model::ParkingMeter => "parking-meter",
    }
}

/// Appends a clean outward-wound box to `buf` centered horizontally at `(cx, cz)` from `y0` to `y1`.
fn push_box(buf: &mut PrimitiveBuf, center: [f32; 3], half: [f32; 3], yaw: f32, color: Option<[f32; 3]>) {
    let (sy, cy) = yaw.sin_cos();
    let xform = |lx: f32, ly: f32, lz: f32| -> [f32; 3] {
        [center[0] + lx * cy - lz * sy, center[1] + ly, center[2] + lx * sy + lz * cy]
    };
    let [hx, hy, hz] = half;
    let c = [
        xform(-hx, -hy, -hz), // 0: W B N
        xform(hx, -hy, -hz),  // 1: E B N
        xform(hx, -hy, hz),   // 2: E B S
        xform(-hx, -hy, hz),  // 3: W B S
        xform(-hx, hy, -hz),  // 4: W T N
        xform(hx, hy, -hz),   // 5: E T N
        xform(hx, hy, hz),    // 6: E T S
        xform(-hx, hy, hz),   // 7: W T S
    ];
    // Outward CCW faces in right-handed (+X east, +Y up, +Z south).
    let faces = [
        ([4, 7, 6, 5], [0.0, 1.0, 0.0]),  // top (+Y)
        ([0, 1, 2, 3], [0.0, -1.0, 0.0]), // bottom (-Y)
        ([3, 2, 6, 7], [sy, 0.0, cy]),    // south (+Z)
        ([1, 0, 4, 5], [-sy, 0.0, -cy]),  // north (-Z)
        ([2, 1, 5, 6], [cy, 0.0, -sy]),   // east (+X)
        ([0, 3, 7, 4], [-cy, 0.0, sy]),   // west (-X)
    ];
    for (q, n) in faces {
        buf.push_tri([c[q[0]], c[q[1]], c[q[2]]], n, color);
        buf.push_tri([c[q[0]], c[q[2]], c[q[3]]], n, color);
    }
}

fn add_prop_proxy(
    buckets: &mut BTreeMap<(i32, i32, bool), PrimitiveBuf>,
    model: Model,
    at: [f32; 3],
    yaw: f32,
    height_m: f32,
    width_m: f32,
) {
    let h = height_m.clamp(0.15, 45.0);
    let w = width_m.clamp(0.1, 30.0);
    match model {
        Model::TreeBroadleaf | Model::TreeConifer | Model::TreePalm | Model::Shrub => {
            let trunk_h = if model == Model::Shrub { h * 0.2 } else { h * 0.35 };
            let trunk_r = (w * 0.07).clamp(0.06, 0.35);
            if model != Model::Shrub {
                let wood = buckets.entry((Material::Wall as i32, Finish::Timber as i32, false)).or_default();
                push_box(wood, [at[0], at[1] + trunk_h * 0.5, at[2]], [trunk_r, trunk_h * 0.5, trunk_r], yaw, None);
            }
            let foliage = buckets.entry((Material::Woodland as i32, Finish::Unspecified as i32, false)).or_default();
            let crown_h = (h - trunk_h).max(0.3);
            let crown_r = (w * 0.45).max(0.25);
            push_box(
                foliage,
                [at[0], at[1] + trunk_h + crown_h * 0.5, at[2]],
                [crown_r, crown_h * 0.5, crown_r],
                yaw,
                None,
            );
        }
        Model::Lamp | Model::Lantern | Model::LampSuspended | Model::LampWall | Model::Mast => {
            let metal = buckets.entry((Material::Metal as i32, Finish::Unspecified as i32, false)).or_default();
            let r = 0.06;
            push_box(metal, [at[0], at[1] + h * 0.5, at[2]], [r, h * 0.5, r], yaw, None);
            let lamp = buckets.entry((Material::Wall as i32, Finish::Luminaire as i32, false)).or_default();
            push_box(lamp, [at[0], at[1] + h, at[2]], [0.16, 0.08, 0.16], yaw, None);
        }
        Model::Drain | Model::Manhole | Model::TreeGrate | Model::TreePit => {}
        _ => {
            let metal = buckets.entry((Material::Metal as i32, Finish::Unspecified as i32, false)).or_default();
            let hx = (w * 0.5).clamp(0.08, 4.0);
            let hz = (w * 0.25).clamp(0.08, 2.0);
            push_box(metal, [at[0], at[1] + h * 0.5, at[2]], [hx, h * 0.5, hz], yaw, None);
        }
    }
}

/// Builds a glTF 2.0 `.glb` binary from `tiles`.
pub fn build_glb(
    tiles: &[RenderTile],
    credits: &[Source],
    options: &GlbOptions,
) -> Result<(Vec<u8>, GlbSummary), String> {
    if tiles.is_empty() {
        return Err("no render tiles found in the requested area".into());
    }
    let elevation_m = match options.elevation {
        ElevationMode::Sea => 0.0,
        ElevationMode::Ground => estimate_ground_elevation(tiles, options.origin_lat, options.origin_lon),
        ElevationMode::Fixed(h) => h,
    };
    let frame = LocalFrame::new(options.origin_lat, options.origin_lon, elevation_m);

    // Bucket by (material, finish, has_per_vertex_tint) so untinted meshes carry
    // true linear RGB in `baseColorFactor` without needing a `COLOR_0` attribute.
    let mut buckets: BTreeMap<(i32, i32, bool), PrimitiveBuf> = BTreeMap::new();
    let mut exported_props: Vec<ExportedProp> = Vec::new();

    for tile in tiles {
        let Some(id) = TileId::new(tile.z as u8, tile.x, tile.y) else { continue };
        let base_m = f64::from(tile.base_cm) * 0.01;
        let in_clip = |u: f64, v: f64| -> bool {
            let Some(clip) = options.clip else { return true };
            let (lat, lon) = id.at(u, v);
            let (lat_d, lon_d) = (lat.to_degrees(), lon.to_degrees());
            lat_d >= clip.south && lat_d <= clip.north && lon_d >= clip.west && lon_d <= clip.east
        };

        for mesh in &tile.meshes {
            let material = mesh.kind();
            let tris = mesh.decode().map_err(|e| format!("tile {id} mesh decode: {e}"))?;
            if tris.indices.is_empty() {
                continue;
            }
            // Map each vertex index -> (finish, rgb) from runs.
            let mut v_finish = Vec::with_capacity(tris.vertices.len());
            let mut v_rgb = Vec::with_capacity(tris.vertices.len());
            for run in &tris.runs {
                for _ in 0..run.vertices {
                    v_finish.push(run.finish());
                    v_rgb.push(run.rgb);
                }
            }
            // Project all vertices once.
            let mut pos = Vec::with_capacity(tris.vertices.len());
            for v in &tris.vertices {
                pos.push(frame.project(tile_ecef(id, base_m, v.at)));
            }
            // Accumulate smooth normals per shared vertex inside this mesh.
            let mut smooth = vec![Vec3::ZERO; tris.vertices.len()];
            for tri in tris.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                let p0 = Vec3::from(pos[i0]);
                let p1 = Vec3::from(pos[i1]);
                let p2 = Vec3::from(pos[i2]);
                let cross = (p1 - p0).cross(p2 - p0);
                smooth[i0] += cross;
                smooth[i1] += cross;
                smooth[i2] += cross;
            }
            for n in &mut smooth {
                *n = n.try_normalize().unwrap_or(Vec3::Y);
            }

            // Emit triangles grouped by (Material, Finish).
            for tri in tris.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if options.clip.is_some() {
                    let cu = (f64::from(tris.vertices[i0].at[0])
                        + f64::from(tris.vertices[i1].at[0])
                        + f64::from(tris.vertices[i2].at[0]))
                        / (3.0 * RENDER_EXTENT);
                    let cv = (f64::from(tris.vertices[i0].at[1])
                        + f64::from(tris.vertices[i1].at[1])
                        + f64::from(tris.vertices[i2].at[1]))
                        / (3.0 * RENDER_EXTENT);
                    if !in_clip(cu, cv) {
                        continue;
                    }
                }
                let p0 = Vec3::from(pos[i0]);
                let p1 = Vec3::from(pos[i1]);
                let p2 = Vec3::from(pos[i2]);
                if (p1 - p0).cross(p2 - p0).length_squared() < 1e-12 {
                    continue;
                }
                let finish = v_finish[i0];
                let spec = materials::spec(material, finish);
                let tinted = v_rgb[i0] != 0 || v_rgb[i1] != 0 || v_rgb[i2] != 0;
                let key = (material as i32, finish as i32, tinted);
                let buf = buckets.entry(key).or_default();
                let base = buf.positions.len() as u32;
                for &idx in &[i0, i1, i2] {
                    buf.positions.push(pos[idx]);
                    buf.normals.push(smooth[idx].to_array());
                    if tinted {
                        let rgb = v_rgb[idx];
                        let color = if rgb != 0 { materials::srgb_to_linear(rgb) } else { spec.color };
                        buf.colors.push(color);
                    }
                }
                if tinted {
                    buf.tinted = true;
                }
                buf.indices.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }

        if options.include_props {
            for group in &tile.instances {
                let model = group.model();
                let copies: Vec<PropCopy> = group.decode().map_err(|e| format!("tile {id} instances decode: {e}"))?;
                for copy in copies {
                    let u = f64::from(copy.at[0]) / RENDER_EXTENT;
                    let v = f64::from(copy.at[1]) / RENDER_EXTENT;
                    if !in_clip(u, v) {
                        continue;
                    }
                    let at = frame.project(tile_ecef(id, base_m, copy.at));
                    let yaw = copy.yaw as f32 * 0.001;
                    let height_m = copy.height as f32 * 0.001;
                    let width_m = copy.width as f32 * 0.001;
                    add_prop_proxy(&mut buckets, model, at, yaw, height_m, width_m);
                    exported_props.push(ExportedProp {
                        model: model_slug(model).to_owned(),
                        at,
                        yaw_rad: yaw,
                        height_m,
                        width_m,
                    });
                }
            }
        }
    }

    // Remove empty buckets.
    buckets.retain(|_, b| !b.indices.is_empty());
    if buckets.is_empty() {
        return Err("no geometry remained inside the requested area".into());
    }

    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut gltf_materials: Vec<Value> = Vec::new();
    let mut primitives: Vec<Value> = Vec::new();

    let mut total_triangles = 0usize;
    let mut total_vertices = 0usize;

    for ((mat_id, fin_id, tinted), buf) in buckets {
        let material = Material::try_from(mat_id).unwrap_or(Material::Land);
        let finish = Finish::try_from(fin_id).unwrap_or(Finish::Unspecified);
        let spec: MaterialSpec = materials::spec(material, finish);

        let mat_index = gltf_materials.len();
        let mat_name = if finish == Finish::Unspecified {
            format!("many-town:{}", spec.material)
        } else {
            format!("many-town:{}.{}", spec.material, spec.finish)
        };
        let base_color = if tinted {
            [1.0, 1.0, 1.0, spec.alpha]
        } else {
            [spec.color[0], spec.color[1], spec.color[2], spec.alpha]
        };
        let mut mat_json = json!({
            "name": mat_name,
            "pbrMetallicRoughness": {
                "baseColorFactor": base_color,
                "metallicFactor": spec.metallic,
                "roughnessFactor": spec.roughness
            },
            "doubleSided": spec.double_sided,
            "extras": {
                "manyTown": {
                    "material": spec.material,
                    "finish": spec.finish,
                    "defaultColor": spec.color
                }
            }
        });
        if spec.alpha < 0.999 {
            mat_json["alphaMode"] = json!("BLEND");
        }
        if spec.emissive.iter().any(|&v| v > 0.0) {
            mat_json["emissiveFactor"] = json!(spec.emissive);
        }
        gltf_materials.push(mat_json);

        let pos_acc = append_vec3(&mut bin, &mut buffer_views, &mut accessors, &buf.positions, 34962, true);
        let norm_acc = append_vec3(&mut bin, &mut buffer_views, &mut accessors, &buf.normals, 34962, false);
        let idx_acc = append_indices(&mut bin, &mut buffer_views, &mut accessors, &buf.indices);

        total_vertices += buf.positions.len();
        total_triangles += buf.indices.len() / 3;

        let mut attrs = json!({
            "POSITION": pos_acc,
            "NORMAL": norm_acc
        });
        if tinted && !buf.colors.is_empty() {
            let col_acc = append_vec3(&mut bin, &mut buffer_views, &mut accessors, &buf.colors, 34962, false);
            attrs["COLOR_0"] = json!(col_acc);
        }
        primitives.push(json!({
            "attributes": attrs,
            "indices": idx_acc,
            "material": mat_index
        }));
    }

    pad4(&mut bin, 0);

    let credit_entries: Vec<CreditEntry> = credits.iter().map(CreditEntry::from).collect();
    let copyright = if credit_entries.is_empty() {
        "Map data © OpenStreetMap contributors (ODbL 1.0) and many.town contributors".to_owned()
    } else {
        credit_entries
            .iter()
            .map(|c| if c.license.is_empty() { c.credit.clone() } else { format!("{} ({})", c.credit, c.license) })
            .collect::<Vec<_>>()
            .join("; ")
    };

    let gltf = json!({
        "asset": {
            "version": "2.0",
            "generator": "many-town-export",
            "copyright": copyright,
            "extras": {
                "manyTown": {
                    "origin": [options.origin_lat, options.origin_lon],
                    "elevationDatum": match options.elevation {
                        ElevationMode::Ground => "ground",
                        ElevationMode::Sea | ElevationMode::Fixed(_) => "WGS84-ellipsoid",
                    },
                    "elevationMeters": elevation_m,
                    "credits": credit_entries,
                    "props": exported_props
                }
            }
        },
        "scene": 0,
        "scenes": [{ "name": "many-town", "nodes": [0] }],
        "nodes": [{ "name": "many-town-area", "mesh": 0 }],
        "meshes": [{ "name": "many-town-area", "primitives": primitives }],
        "materials": gltf_materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }]
    });

    let mut json_bytes = serde_json::to_vec(&gltf).map_err(|e| format!("glTF JSON: {e}"))?;
    pad4(&mut json_bytes, b' ');

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);

    let summary = GlbSummary {
        bytes: glb.len(),
        triangles: total_triangles,
        vertices: total_vertices,
        materials: gltf_materials.len(),
        props: exported_props.len(),
        origin: [options.origin_lat, options.origin_lon],
        elevation_m,
    };
    Ok((glb, summary))
}

fn pad4(buf: &mut Vec<u8>, byte: u8) {
    while !buf.len().is_multiple_of(4) {
        buf.push(byte);
    }
}

fn append_vec3(
    bin: &mut Vec<u8>,
    views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
    data: &[[f32; 3]],
    target: u32,
    with_minmax: bool,
) -> usize {
    pad4(bin, 0);
    let offset = bin.len();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for v in data {
        for i in 0..3 {
            let x = if v[i].is_finite() { v[i] } else { 0.0 };
            min[i] = min[i].min(x);
            max[i] = max[i].max(x);
            bin.extend_from_slice(&x.to_le_bytes());
        }
    }
    let byte_len = bin.len() - offset;
    let view_idx = views.len();
    views.push(json!({
        "buffer": 0,
        "byteOffset": offset,
        "byteLength": byte_len,
        "target": target
    }));
    let acc_idx = accessors.len();
    let mut acc = json!({
        "bufferView": view_idx,
        "componentType": 5126, // FLOAT
        "count": data.len(),
        "type": "VEC3"
    });
    if with_minmax && !data.is_empty() {
        acc["min"] = json!(min);
        acc["max"] = json!(max);
    }
    accessors.push(acc);
    acc_idx
}

fn append_indices(bin: &mut Vec<u8>, views: &mut Vec<Value>, accessors: &mut Vec<Value>, data: &[u32]) -> usize {
    pad4(bin, 0);
    let offset = bin.len();
    for &i in data {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let byte_len = bin.len() - offset;
    let view_idx = views.len();
    views.push(json!({
        "buffer": 0,
        "byteOffset": offset,
        "byteLength": byte_len,
        "target": 34963 // ELEMENT_ARRAY_BUFFER
    }));
    let acc_idx = accessors.len();
    accessors.push(json!({
        "bufferView": view_idx,
        "componentType": 5125, // UNSIGNED_INT
        "count": data.len(),
        "type": "SCALAR"
    }));
    acc_idx
}
