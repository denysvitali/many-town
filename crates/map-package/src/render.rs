//! Offline, GPU-free software renderer for map packages and standalone GLBs.
//!
//! Produces PNG previews for local inspection and pull-request review:
//! - `city.png` (or `city-1.png`, ...): 3D + top-down views of each local cluster
//! - `objects.png`: tiled contact sheet of every rendered model
//! - `objects/<id>.png`: per-object 3D view beside its 2D footprint-fit plan
//!
//! Treats all package input as hostile: follows no links, reads no network,
//! bounds triangles, files, and image dimensions, and sanitizes drawn text.

mod texture;
use crate::geo::{area, bounds, inside, Plane};
use crate::glb::albedo::Albedo;
use crate::glb::{self, Paint, Triangle};
use crate::rules::{MAX_FEATURES, MAX_LINE, MAX_MODEL, MAX_TOTAL, MAX_TRIANGLES};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use texture::Texture;

const MAX_RENDER_OBJECTS: usize = 64;
const MAX_CITIES: usize = 8;
const CLUSTER_METRES: f64 = 2_000.0;
const PORTRAIT: [u32; 2] = [480, 320];
/// Degrees from south towards east, and up from the horizon.
pub const PORTRAIT_FROM: [f64; 2] = [34.0, 26.0];
const CARD_W: u32 = 880;
const CARD_H: u32 = 440;
const CITY_W: u32 = 1440;
const CITY_H: u32 = 720;

/// What `render` wrote to disk.
#[derive(Debug, Default)]
pub struct RenderSummary {
    pub images: Vec<PathBuf>,
    pub objects: usize,
    pub cities: usize,
    pub skipped: usize,
}

/// Renders either a single `.glb` file (to `out` as a PNG path, or `<out>/<stem>.png`
/// if `out` is a directory) or a full package folder into `out/`.
pub fn render(input: &Path, out: &Path) -> Result<RenderSummary, String> {
    let meta = fs::symlink_metadata(input).map_err(|e| format!("{}: {e}", input.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{}: symlinks are not allowed", input.display()));
    }
    if meta.is_file() {
        render_glb_file(input, out)
    } else if meta.is_dir() {
        render_package(input, out)
    } else {
        Err(format!("{}: expected a package folder or .glb file", input.display()))
    }
}

/// Renders a single standalone `.glb` file to a two-panel PNG (3D + top-down).
pub fn render_glb_file(glb_path: &Path, out: &Path) -> Result<RenderSummary, String> {
    let meta = fs::symlink_metadata(glb_path).map_err(|e| format!("{}: {e}", glb_path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("{}: not a regular file", glb_path.display()));
    }
    if meta.len() > MAX_MODEL {
        return Err(format!("{}: over 20 MB", glb_path.display()));
    }
    let bytes = fs::read(glb_path).map_err(|e| format!("{}: {e}", glb_path.display()))?;
    let (shape, maps) = glb::read_for_viewer(&bytes, MAX_TRIANGLES)?;
    let label = glb_path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    let card = render_object_card(label, &shape.triangles, &shape.paints, None, Some(&maps));

    let dest = if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        out.to_path_buf()
    } else {
        fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
        out.join(format!("{}.png", safe_filename(label)))
    };
    card.save_png(&dest)?;
    Ok(RenderSummary { images: vec![dest], objects: 1, cities: 0, skipped: 0 })
}

/// An isolated object on a transparent background for the site's model cards.
pub fn portrait(shape: &glb::Shape, maps: &Albedo, heading: f64, path: &Path) -> Result<(), String> {
    let placed = place_model_local(&shape.triangles, heading, [0.0, 0.0], 0.0);
    let [w, h] = PORTRAIT;
    let mut canvas = Canvas::new(w * 2, h * 2, [0; 3]);
    let depth = render_scene_3d(&mut canvas, &placed, &shape.paints, &[], PORTRAIT_FROM, false, Some(maps));
    // Only samples covered by the model contribute colour at its silhouette.
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let stride = canvas.width as usize;
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = 2 * (y * stride + x);
            let mut sum = [0u16; 3];
            let mut count = 0;
            for j in [i, i + 1, i + stride, i + stride + 1] {
                if depth[j].is_finite() {
                    count += 1;
                    for (k, ch) in sum.iter_mut().enumerate() {
                        *ch += u16::from(canvas.pixels[j * 3 + k]);
                    }
                }
            }
            rgba.extend(sum.map(|c| (c / count.max(1)) as u8));
            rgba.push((count * 255 / 4) as u8);
        }
    }
    save_png(path, w, h, png::ColorType::Rgba, &rgba)
}

struct LoadedFeature {
    id: String,
    at: [f64; 2],
    /// Outer ring followed by courtyard holes, in WGS84 `[lat, lon]`.
    rings: Vec<Vec<[f64; 2]>>,
    model: Option<LoadedModel>,
}

struct LoadedModel {
    at: [f64; 2],
    heading: f64,
    datum: Option<(String, f64)>,
    triangles: Vec<Triangle>,
    paints: Vec<Paint>,
}

/// Renders a map package folder into `out/`: city cluster overviews, contact sheet,
/// and per-object cards under `out/objects/`.
pub fn render_package(folder: &Path, out: &Path) -> Result<RenderSummary, String> {
    let features = load_package(folder)?;
    if features.is_empty() {
        return Err(format!("{}: no renderable features found", folder.display()));
    }

    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let objects_dir = out.join("objects");
    fs::create_dir_all(&objects_dir).map_err(|e| format!("{}: {e}", objects_dir.display()))?;

    let mut summary = RenderSummary::default();

    // 1. Render per-object cards and collect thumbnails for the contact sheet.
    let mut thumbs: Vec<Canvas> = Vec::new();
    let mut used_names = BTreeSet::new();
    for feat in &features {
        let Some(model) = &feat.model else { continue };
        if summary.objects >= MAX_RENDER_OBJECTS {
            summary.skipped += 1;
            continue;
        }
        let plane = Plane::new(model.at[0], model.at[1]);
        let world_tris = place_model_local(&model.triangles, model.heading, [0.0, 0.0], 0.0);
        let rings_en: Vec<Vec<[f64; 2]>> =
            feat.rings.iter().map(|r| r.iter().map(|[la, lo]| plane.metres(*la, *lo)).collect()).collect();
        let rings_opt = (!rings_en.is_empty()).then_some(rings_en.as_slice());

        let card = render_object_card(&feat.id, &world_tris, &model.paints, rings_opt, None);
        let mut rel_stem = safe_rel_stem(&feat.id);
        if !used_names.insert(rel_stem.clone()) {
            rel_stem = format!("{rel_stem}-{}", summary.objects + 1);
            used_names.insert(rel_stem.clone());
        }
        let obj_path = objects_dir.join(format!("{rel_stem}.png"));
        if let Some(parent) = obj_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        card.save_png(&obj_path)?;
        summary.images.push(obj_path);
        thumbs.push(card.downsample_2x());
        summary.objects += 1;
    }

    // 2. Stitch contact sheet (`objects.png`) when at least one object was rendered.
    if !thumbs.is_empty() {
        let sheet = stitch_sheet(&thumbs);
        let sheet_path = out.join("objects.png");
        sheet.save_png(&sheet_path)?;
        summary.images.push(sheet_path);
    }

    // 3. Cluster features by proximity and render city / district overviews.
    let clusters = cluster_features(&features);
    let total_cities = clusters.len().min(MAX_CITIES);
    let mut used_city_names = BTreeSet::new();
    for (idx, cluster) in clusters.into_iter().take(MAX_CITIES).enumerate() {
        let place_tag = cluster_place_tag(&features, &cluster);
        let city = render_city_cluster(&features, &cluster, place_tag.as_deref());
        let base_name = match &place_tag {
            Some(tag) => format!("city-{}", tag.replace('/', "-")),
            None if total_cities == 1 => "city".into(),
            None => format!("city-{}", idx + 1),
        };
        let mut final_name = base_name.clone();
        let mut suffix = 2usize;
        while !used_city_names.insert(final_name.clone()) {
            final_name = format!("{base_name}-{suffix}");
            suffix += 1;
        }
        let path = out.join(format!("{final_name}.png"));
        city.save_png(&path)?;
        summary.images.push(path);
        summary.cities += 1;
    }

    Ok(summary)
}

fn load_package(folder: &Path) -> Result<Vec<LoadedFeature>, String> {
    let fpath = folder.join("features.jsonl");
    let meta = fs::symlink_metadata(&fpath).map_err(|e| format!("{}: {e}", fpath.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("features.jsonl: not a regular file".into());
    }
    let mut total_bytes = meta.len();
    let mut file = BufReader::new(File::open(&fpath).map_err(|e| format!("features.jsonl: {e}"))?);
    let mut line = Vec::new();
    let mut features = Vec::new();

    for row in 1.. {
        line.clear();
        let size = file
            .by_ref()
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| format!("features.jsonl: {e}"))?;
        if size == 0 {
            break;
        }
        if size > MAX_LINE {
            return Err(format!("features.jsonl:{row}: over 1 MB in one line"));
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        if features.len() >= MAX_FEATURES {
            break;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
        let Some(at) = parse_place(&v["at"]) else { continue };
        let id = v["id"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("unnamed").to_string();

        let mut rings = Vec::new();
        if let Some(outer) = parse_ring(&v["outline"]) {
            rings.push(outer);
            if let Some(holes) = v.get("holes").and_then(Value::as_array) {
                for h in holes {
                    if let Some(hr) = parse_ring(h) {
                        rings.push(hr);
                    }
                }
            }
        }

        let model = load_model_for_feature(folder, &v, &mut total_bytes)?;
        if model.is_some() || !rings.is_empty() {
            features.push(LoadedFeature { id, at, rings, model });
        }
    }
    Ok(features)
}

fn load_model_for_feature(folder: &Path, v: &Value, total_bytes: &mut u64) -> Result<Option<LoadedModel>, String> {
    let Some(m) = v.get("model").filter(|m| m.is_object()) else { return Ok(None) };
    let Some(rel) = m["file"].as_str().filter(|f| is_safe_model_name(f)) else { return Ok(None) };
    let Some(at) = parse_place(&m["at"]) else { return Ok(None) };
    let heading = m["heading"].as_f64().filter(|h| h.is_finite()).unwrap_or(0.0);
    let datum = m
        .get("base")
        .and_then(Value::as_object)
        .and_then(|b| Some((b.get("datum")?.as_str()?.to_string(), b.get("height")?.as_f64()?)))
        .filter(|(_, h)| h.is_finite());

    let path = folder.join(rel);
    let meta = fs::symlink_metadata(&path).map_err(|e| format!("{rel}: {e}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("{rel}: not a regular file"));
    }
    if meta.len() > MAX_MODEL {
        return Err(format!("{rel}: over 20 MB"));
    }
    *total_bytes = total_bytes.saturating_add(meta.len());
    if *total_bytes > MAX_TOTAL {
        return Err("package exceeds 500 MB limit".into());
    }
    let bytes = fs::read(&path).map_err(|e| format!("{rel}: {e}"))?;
    let shape = glb::read(&bytes, MAX_TRIANGLES).map_err(|e| format!("{rel}: {e}"))?;
    Ok(Some(LoadedModel { at, heading, datum, triangles: shape.triangles, paints: shape.paints }))
}

fn is_safe_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn is_safe_model_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("models/").and_then(|n| n.strip_suffix(".glb")) else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    (1..=4).contains(&parts.len()) && parts.iter().all(|p| is_safe_segment(p))
}

fn parse_place(v: &Value) -> Option<[f64; 2]> {
    let [lat, lon] = v.as_array()?.as_slice() else { return None };
    let (lat, lon) = (lat.as_f64()?, lon.as_f64()?);
    (lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some([lat, lon])
}

fn parse_ring(v: &Value) -> Option<Vec<[f64; 2]>> {
    let pts: Option<Vec<_>> = v.as_array()?.iter().map(parse_place).collect();
    pts.filter(|p| p.len() >= 3)
}

fn safe_filename(id: &str) -> String {
    let s: String =
        id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(64).collect();
    if s.is_empty() {
        "model".into()
    } else {
        s
    }
}

/// Preserves up to 4 safe `/`-separated segments (e.g. `ch/zh/zurich/jelmoli`).
fn safe_rel_stem(id: &str) -> String {
    let parts: Vec<String> =
        id.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").take(4).map(safe_filename).collect();
    if parts.is_empty() {
        "model".into()
    } else {
        parts.join("/")
    }
}

/// Extracts a logical `<country>/<region>/<location>` (or `<country>/<region>`) tag
/// when features in a cluster use hierarchical `country/region/location/poi` IDs.
fn cluster_place_tag(features: &[LoadedFeature], cluster: &[usize]) -> Option<String> {
    let split_dirs: Vec<Vec<&str>> = cluster
        .iter()
        .filter_map(|&i| {
            let parts: Vec<&str> = features[i].id.split('/').collect();
            (parts.len() >= 2 && parts.iter().all(|p| is_safe_segment(p))).then(|| parts[..parts.len() - 1].to_vec())
        })
        .collect();
    if split_dirs.is_empty() {
        return None;
    }
    let mut shared = split_dirs[0].clone();
    for dirs in &split_dirs[1..] {
        let k = shared.iter().zip(dirs.iter()).take_while(|(a, b)| a == b).count();
        shared.truncate(k);
    }
    if shared.is_empty() {
        None
    } else {
        Some(shared.join("/"))
    }
}

/// Rotates model triangles clockwise by `heading_deg` around Y and translates by `(east, up, -north)`.
fn place_model_local(tris: &[Triangle], heading_deg: f64, offset_en: [f64; 2], y_offset: f64) -> Vec<Triangle> {
    let (sin, cos) = heading_deg.to_radians().sin_cos();
    tris.iter()
        .map(|t| {
            t.map(|[x, y, z]| {
                // Heading rotates clockwise from north (-Z toward +X):
                // east' = x*cos - z*sin, north' = -x*sin - z*cos => south' = x*sin + z*cos
                let ex = offset_en[0] + x * cos - z * sin;
                let sz = -offset_en[1] + x * sin + z * cos;
                [ex, y + y_offset, sz]
            })
        })
        .collect()
}

/// Single-linkage clustering within `CLUSTER_METRES`, sorted largest-first.
fn cluster_features(features: &[LoadedFeature]) -> Vec<Vec<usize>> {
    let n = features.len();
    let mut visited = vec![false; n];
    let mut clusters = Vec::new();
    for i in 0..n {
        if visited[i] {
            continue;
        }
        let mut stack = vec![i];
        let mut group = Vec::new();
        visited[i] = true;
        while let Some(u) = stack.pop() {
            group.push(u);
            let plane = Plane::new(features[u].at[0], features[u].at[1]);
            for v in 0..n {
                if visited[v] {
                    continue;
                }
                let [dx, dy] = plane.metres(features[v].at[0], features[v].at[1]);
                if dx.hypot(dy) <= CLUSTER_METRES {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }
        group.sort_unstable();
        clusters.push(group);
    }
    clusters.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a[0].cmp(&b[0])));
    clusters
}

/// Renders one object card (`880 × 440`): left 3D perspective, right 2D top-down fit plan.
fn render_object_card(
    id: &str,
    tris: &[Triangle],
    paints: &[Paint],
    rings_en: Option<&[Vec<[f64; 2]>]>,
    maps: Option<&Albedo>,
) -> Canvas {
    let header_h = 28u32;
    let body_h = CARD_H - header_h;
    let left_w = 520u32;
    let right_w = CARD_W - left_w;

    let mut card = Canvas::new(CARD_W, CARD_H, [242, 244, 248]);

    // 3D hero view (left)
    let mut left = Canvas::new(left_w, body_h, [205, 222, 242]);
    left.fill_sky();
    render_scene_3d(&mut left, tris, paints, &[], PORTRAIT_FROM, true, maps);
    card.blit(&left, 0, header_h);

    // 2D top-down footprint fit view (right)
    let mut right = Canvas::new(right_w, body_h, [246, 247, 249]);
    let fit_note = render_plan_2d(&mut right, tris, rings_en, &[]);
    card.blit(&right, left_w, header_h);

    // Divider line
    card.fill_rect(left_w, header_h, 1, body_h, [205, 210, 218]);

    // Header strip
    card.fill_rect(0, 0, CARD_W, header_h, [34, 41, 52]);
    let [x0, x1, y0, y1, z0, z1] = bounds_3d(tris);
    let dims = format!("{:.1}x{:.1}x{:.1}m  {} tris", x1 - x0, z1 - z0, y1 - y0.min(0.0), tris.len());
    let title = match fit_note {
        Some(note) => format!("{}  |  {}  |  {}", sanitize_label(id, 34), dims, note),
        None => format!("{}  |  {}", sanitize_label(id, 44), dims),
    };
    card.draw_text(10, 10, &title, 1, [240, 244, 248]);
    card
}

/// Renders one city/district cluster (`1440 × 720`): left 3D city view, right 2D map.
fn render_city_cluster(features: &[LoadedFeature], cluster: &[usize], place_tag: Option<&str>) -> Canvas {
    let header_h = 34u32;
    let body_h = CITY_H - header_h;
    let left_w = 760u32;
    let right_w = CITY_W - left_w;

    // Cluster center in WGS84
    let (mut min_la, mut max_la, mut min_lo, mut max_lo) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for &i in cluster {
        let [la, lo] = features[i].at;
        min_la = min_la.min(la);
        max_la = max_la.max(la);
        min_lo = min_lo.min(lo);
        max_lo = max_lo.max(lo);
    }
    let mid_la = 0.5 * (min_la + max_la);
    let mid_lo = 0.5 * (min_lo + max_lo);
    let plane = Plane::new(mid_la, mid_lo);

    // Check if all models with a height datum share one datum so we can preserve relative elevation.
    let datums: BTreeSet<&str> =
        cluster.iter().filter_map(|&i| features[i].model.as_ref()?.datum.as_ref().map(|(d, _)| d.as_str())).collect();
    let min_datum_h = if datums.len() == 1 {
        cluster
            .iter()
            .filter_map(|&i| features[i].model.as_ref()?.datum.as_ref().map(|(_, h)| *h))
            .fold(f64::INFINITY, f64::min)
    } else {
        0.0
    };

    let mut all_tris: Vec<Triangle> = Vec::new();
    let mut all_paints: Vec<Paint> = Vec::new();
    let mut all_rings: Vec<Vec<Vec<[f64; 2]>>> = Vec::new();
    let mut markers: Vec<([f64; 2], String)> = Vec::new();
    let mut model_count = 0usize;

    // Strip a shared prefix (e.g. "zurich-letzigraben-") when a cluster has multiple similarly named IDs.
    let shared_prefix = common_id_prefix(cluster.iter().map(|&i| features[i].id.as_str()));
    for &i in cluster {
        let f = &features[i];
        let rings_en: Vec<Vec<[f64; 2]>> =
            f.rings.iter().map(|r| r.iter().map(|[la, lo]| plane.metres(*la, *lo)).collect()).collect();
        if !rings_en.is_empty() {
            all_rings.push(rings_en);
        }
        let short_id = f.id.strip_prefix(shared_prefix).filter(|s| !s.is_empty()).unwrap_or(&f.id);
        markers.push((plane.metres(f.at[0], f.at[1]), sanitize_label(short_id, 24)));
        if let Some(m) = &f.model {
            let offset = plane.metres(m.at[0], m.at[1]);
            let y_off = match (&m.datum, datums.len()) {
                (Some((_, h)), 1) if min_datum_h.is_finite() => (h - min_datum_h).clamp(-100.0, 200.0),
                _ => 0.0,
            };
            let placed = place_model_local(&m.triangles, m.heading, offset, y_off);
            all_tris.extend(placed);
            all_paints.extend_from_slice(&m.paints);
            model_count += 1;
        }
    }

    let mut canvas = Canvas::new(CITY_W, CITY_H, [242, 244, 248]);

    // Left panel: 3D cluster view
    let mut left = Canvas::new(left_w, body_h, [205, 222, 242]);
    left.fill_sky();
    let flat_outers: Vec<&[[f64; 2]]> = all_rings.iter().filter_map(|r| r.first().map(Vec::as_slice)).collect();
    render_scene_3d(&mut left, &all_tris, &all_paints, &flat_outers, [32.0, 28.0], true, None);
    canvas.blit(&left, 0, header_h);

    // Right panel: 2D cluster plan
    let mut right = Canvas::new(right_w, body_h, [246, 247, 249]);
    render_city_plan_2d(&mut right, &all_tris, &all_rings, &markers);
    canvas.blit(&right, left_w, header_h);

    canvas.fill_rect(left_w, header_h, 1, body_h, [205, 210, 218]);

    // Header
    canvas.fill_rect(0, 0, CITY_W, header_h, [34, 41, 52]);
    let heading = place_tag.map(|t| sanitize_label(t, 32)).unwrap_or_else(|| "CLUSTER".into());
    let title = format!(
        "{heading} ({:.4}, {:.4})  |  {} features ({} models)  |  {} tris",
        mid_la,
        mid_lo,
        cluster.len(),
        model_count,
        all_tris.len()
    );
    canvas.draw_text(12, 12, &title, 1, [240, 244, 248]);
    canvas
}

fn stitch_sheet(thumbs: &[Canvas]) -> Canvas {
    let cols: u32 = if thumbs.len() <= 2 {
        thumbs.len() as u32
    } else if thumbs.len() <= 4 {
        2
    } else {
        3
    };
    let rows = (thumbs.len() as u32).div_ceil(cols);
    let tw = thumbs[0].width;
    let th = thumbs[0].height;
    let pad = 10u32;
    let w = cols * tw + (cols + 1) * pad;
    let h = rows * th + (rows + 1) * pad;
    let mut sheet = Canvas::new(w, h, [224, 228, 234]);
    for (idx, thumb) in thumbs.iter().enumerate() {
        let c = (idx as u32) % cols;
        let r = (idx as u32) / cols;
        sheet.blit(thumb, pad + c * (tw + pad), pad + r * (th + pad));
    }
    sheet
}

fn bounds_3d(tris: &[Triangle]) -> [f64; 6] {
    let mut b = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
    for t in tris {
        for [x, y, z] in t {
            b[0] = b[0].min(*x);
            b[1] = b[1].max(*x);
            b[2] = b[2].min(*y);
            b[3] = b[3].max(*y);
            b[4] = b[4].min(*z);
            b[5] = b[5].max(*z);
        }
    }
    if !b[0].is_finite() {
        [-5.0, 5.0, 0.0, 5.0, -5.0, 5.0]
    } else {
        b
    }
}

/// Renders 3D triangles + optional `y = 0` ground plane & footprint outlines onto `canvas`.
fn render_scene_3d(
    canvas: &mut Canvas,
    tris: &[Triangle],
    paints: &[Paint],
    ground_outlines: &[&[[f64; 2]]],
    [azim_deg, elev_deg]: [f64; 2],
    show_ground: bool,
    maps: Option<&Albedo>,
) -> Vec<f32> {
    let mut b = bounds_3d(tris);
    for ring in ground_outlines {
        for [e, n] in *ring {
            b[0] = b[0].min(*e);
            b[1] = b[1].max(*e);
            b[2] = b[2].min(0.0);
            b[3] = b[3].max(1.0);
            b[4] = b[4].min(-*n);
            b[5] = b[5].max(-*n);
        }
    }
    let cx = 0.5 * (b[0] + b[1]);
    let cy = 0.5 * (b[2].max(-2.0) + b[3]);
    let cz = 0.5 * (b[4] + b[5]);
    let dx = (b[1] - b[0]).max(2.0);
    let dy = (b[3] - b[2].max(-2.0)).max(2.0);
    let dz = (b[5] - b[4]).max(2.0);
    let radius = 0.5 * (dx * dx + dy * dy + dz * dz).sqrt();

    let az = azim_deg.to_radians();
    let el = elev_deg.to_radians();
    let fwd = norm3([-el.cos() * az.sin(), -el.sin(), -el.cos() * az.cos()]);
    let right = norm3(cross3(fwd, [0.0, 1.0, 0.0]));
    let up = cross3(right, fwd);

    let w = canvas.width as usize;
    let h = canvas.height as usize;
    let fov_y = 38.0_f64.to_radians();
    let focal = 0.5 * (h as f64) / (0.5 * fov_y).tan();
    let sun = norm3(if maps.is_some() { [-0.34, 0.93, 1.0] } else { [0.55, 0.72, 0.42] });

    // Fit all 8 bounding-box corners comfortably inside both horizontal and vertical frustum bounds.
    let half_w = 0.44 * (w as f64);
    let half_h = 0.44 * (h as f64);
    let mut dist = radius * 2.2;
    for &x in &[b[0], b[1]] {
        for &y in &[b[2].max(-2.0), b[3]] {
            for &z in &[b[4], b[5]] {
                let rel = [x - cx, y - cy, z - cz];
                let rx = dot3(rel, right).abs();
                let ry = dot3(rel, up).abs();
                let rz = dot3(rel, fwd);
                let need_x = rx * focal / half_w - rz;
                let need_y = ry * focal / half_h - rz;
                dist = dist.max(need_x).max(need_y);
            }
        }
    }
    let eye = [cx - fwd[0] * dist, cy - fwd[1] * dist, cz - fwd[2] * dist];

    let mut zbuf = vec![f32::INFINITY; w * h];

    let project = |p: [f64; 3]| -> Option<[f64; 3]> {
        let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
        let cz_p = dot3(d, fwd);
        if cz_p < 0.2 {
            return None;
        }
        let sx = 0.5 * (w as f64) + focal * dot3(d, right) / cz_p;
        let sy = 0.5 * (h as f64) - focal * dot3(d, up) / cz_p;
        Some([sx, sy, cz_p])
    };

    // Subtle ground slab at y = 0 so floating or sunken models stand out immediately.
    if show_ground {
        let pad = radius * 0.22;
        let gx0 = b[0] - pad;
        let gx1 = b[1] + pad;
        let gz0 = b[4] - pad;
        let gz1 = b[5] + pad;
        let ground_tris =
            [[[gx0, 0.0, gz0], [gx0, 0.0, gz1], [gx1, 0.0, gz1]], [[gx0, 0.0, gz0], [gx1, 0.0, gz1], [gx1, 0.0, gz0]]];
        for t in &ground_tris {
            if let [Some(a), Some(b), Some(c)] = t.map(project) {
                rasterize([w, h], [a, b, c], &mut zbuf, true, |idx, _| {
                    canvas.pixels[idx * 3..idx * 3 + 3].copy_from_slice(&[218, 224, 214]);
                });
            }
        }
        // Subtle ground grid lines at y = 0.02
        let span = (gx1 - gx0).max(gz1 - gz0);
        let step = nice_step(span / 8.0);
        let mut x = (gx0 / step).ceil() * step;
        while x <= gx1 {
            draw_3d_segment(canvas, &zbuf, [x, 0.02, gz0], [x, 0.02, gz1], [194, 202, 192], &project);
            x += step;
        }
        let mut z = (gz0 / step).ceil() * step;
        while z <= gz1 {
            draw_3d_segment(canvas, &zbuf, [gx0, 0.02, z], [gx1, 0.02, z], [194, 202, 192], &project);
            z += step;
        }
    }

    // Ground outlines (helpful for claims-only buildings in city views)
    for ring in ground_outlines {
        for i in 0..ring.len() {
            let a = ring[i];
            let c = ring[(i + 1) % ring.len()];
            draw_3d_segment(canvas, &zbuf, [a[0], 0.08, -a[1]], [c[0], 0.08, -c[1]], [46, 134, 86], &project);
        }
    }

    // Only a single object at a time carries decoded textures. Package
    // overviews with hundreds of models keep the material colours.
    let details = maps.map(|maps| {
        let textures: Vec<_> = maps.images.iter().map(Texture::decode).collect();
        (&maps.faces, textures, Shadow::new(tris, [cx, cy, cz], radius, sun))
    });
    for (i, (t, paint)) in tris.iter().zip(paints).enumerate() {
        let [a, b, c] = *t;
        let mut n = norm3(cross3(sub(b, a), sub(c, a)));
        if dot3(n, sub(eye, a)) <= 0. {
            if !paint.double_sided {
                continue;
            }
            n = n.map(|x| -x);
        }
        let [Some(p), Some(q), Some(r)] = t.map(project) else { continue };
        let projected = [p, q, r];
        let beam = dot3(n, sun).max(0.) as f32;
        let Some((faces, textures, shadow)) = &details else {
            let shade = 0.30 + 0.18 * n[1].max(0.) as f32 + 0.72 * beam;
            let rgb = paint.color.map(|c| linear_to_srgb(c * shade));
            rasterize([w, h], projected, &mut zbuf, true, |idx, _| {
                canvas.pixels[idx * 3..idx * 3 + 3].copy_from_slice(&rgb);
            });
            continue;
        };
        let sample = faces.get(i).and_then(Option::as_ref).and_then(|f| {
            let texture = textures.get(f.image)?.as_ref()?;
            Some(texture.sampler(f, area2(projected)))
        });
        let sky = 0.34 + 0.16 * n[1] as f32;
        let light = t.map(|point| shadow.project(point));
        rasterize([w, h], projected, &mut zbuf, true, |idx, weights| {
            let direct = if beam > 0. { beam * shadow.visibility(light, weights, beam) } else { 0. };
            let texel = sample.as_ref().map_or([1.; 3], |f| f(weights));
            let rgb = [0, 1, 2].map(|k| {
                let shade = sky * [0.91, 1., 1.14][k] + direct * [1.14, 1.06, 0.95][k];
                linear_to_srgb(paint.color[k] * texel[k] * shade)
            });
            canvas.pixels[idx * 3..idx * 3 + 3].copy_from_slice(&rgb);
        });
    }
    zbuf
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] - b[k])
}

fn area2([a, b, c]: Triangle) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Orthographic depth from the sun. Keep shadows off the texture itself.
struct Shadow {
    centre: [f64; 3],
    axes: Triangle,
    depth: Vec<f32>,
}

impl Shadow {
    const SIDE: usize = 1024;

    fn new(tris: &[Triangle], centre: [f64; 3], radius: f64, sun: [f64; 3]) -> Self {
        let right = norm3(cross3(sun, [0., 1., 0.]));
        let scale = (Self::SIDE - 2) as f64 / (2. * radius);
        let axes = [right, cross3(right, sun), sun.map(|x| -x)].map(|axis| axis.map(|x| x * scale));
        let mut map = Self { centre, axes, depth: vec![f32::INFINITY; Self::SIDE * Self::SIDE] };
        for t in tris {
            let points = t.map(|p| map.project(p));
            rasterize([Self::SIDE; 2], points, &mut map.depth, false, |_, _| {});
        }
        map
    }

    fn project(&self, p: [f64; 3]) -> [f64; 3] {
        self.axes.map(|v| dot3(v, sub(p, self.centre)) + Self::SIDE as f64 * 0.5)
    }

    fn visibility(&self, [a, b, c]: Triangle, [u, v, w]: [f64; 3], beam: f32) -> f32 {
        let [x, y, z] = [0, 1, 2].map(|k| (a[k] * u + b[k] * v + c[k] * w) as f32);
        // The camera's bounds can omit deep foundations.
        let interior = 0.5..Self::SIDE as f32 - 0.5;
        if !interior.contains(&x) || !interior.contains(&y) {
            return 1.;
        }
        // Filter the four nearest visibility tests, with a slope bias in texels.
        let z = z - 0.55 / beam.max(0.15);
        let row = |y: usize| {
            let i = y * Self::SIDE + (x - 0.5) as usize;
            let lit = |j: usize| if z <= self.depth[j] { 1. } else { 0. };
            let f = (x - 0.5).fract();
            lit(i) * (1. - f) + lit(i + 1) * f
        };
        let y = y - 0.5;
        row(y as usize) * (1. - y.fract()) + row(y as usize + 1) * y.fract()
    }
}

/// Return perspective-correct barycentric weights for visible samples.
/// In the orthographic shadow pass the screen weights already suffice.
fn rasterize(
    [width, height]: [usize; 2],
    points: Triangle,
    zbuf: &mut [f32],
    perspective: bool,
    mut draw: impl FnMut(usize, [f64; 3]),
) {
    let [s0, s1, s2] = points;
    let area = area2(points);
    if area.abs() < 1e-4 {
        return;
    }
    let inv_a = 1. / area;
    let (w, h) = (width as i32, height as i32);
    let min_x = s0[0].min(s1[0]).min(s2[0]).floor().max(0.0) as i32;
    let max_x = s0[0].max(s1[0]).max(s2[0]).ceil().min((w - 1) as f64) as i32;
    let min_y = s0[1].min(s1[1]).min(s2[1]).floor().max(0.0) as i32;
    let max_y = s0[1].max(s1[1]).max(s2[1]).ceil().min((h - 1) as f64) as i32;
    if min_x > max_x || min_y > max_y {
        return;
    }

    let z = points.map(|p| if perspective { 1. / p[2] } else { p[2] });
    for py in min_y..=max_y {
        let cy = py as f64 + 0.5;
        let row = (py as usize) * width;
        for px in min_x..=max_x {
            let cx = px as f64 + 0.5;
            let w0 = ((s1[0] - cx) * (s2[1] - cy) - (s1[1] - cy) * (s2[0] - cx)) * inv_a;
            let w1 = ((s2[0] - cx) * (s0[1] - cy) - (s2[1] - cy) * (s0[0] - cx)) * inv_a;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let d = w0 * z[0] + w1 * z[1] + w2 * z[2];
                let depth = if perspective { 1. / d } else { d };
                let idx = row + px as usize;
                if (depth as f32) < zbuf[idx] {
                    zbuf[idx] = depth as f32;
                    let weights = [w0, w1, w2];
                    draw(idx, if perspective { [0, 1, 2].map(|i| weights[i] * z[i] * depth) } else { weights });
                }
            }
        }
    }
}

fn draw_3d_segment(
    canvas: &mut Canvas,
    zbuf: &[f32],
    a: [f64; 3],
    b: [f64; 3],
    color: [u8; 3],
    project: &impl Fn([f64; 3]) -> Option<[f64; 3]>,
) {
    let (Some(p0), Some(p1)) = (project(a), project(b)) else { return };
    let steps = (p1[0] - p0[0]).abs().max((p1[1] - p0[1]).abs()).ceil().min(2000.0) as i32;
    if steps <= 0 {
        return;
    }
    let (w, h) = (canvas.width as i32, canvas.height as i32);
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let x = (p0[0] + t * (p1[0] - p0[0])).round() as i32;
        let y = (p0[1] + t * (p1[1] - p0[1])).round() as i32;
        if x >= 0 && x < w && y >= 0 && y < h {
            let z = (1. / ((1. - t) / p0[2] + t / p1[2])) as f32;
            let idx = (y as usize) * (canvas.width as usize) + (x as usize);
            if z <= zbuf[idx] + 0.05 {
                canvas.put_pixel(x as u32, y as u32, color);
            }
        }
    }
}

/// Renders a 2D top-down footprint-fit panel for one object. Returns `"cov X% / in Y%"` if an outline is present.
fn render_plan_2d(
    canvas: &mut Canvas,
    tris: &[Triangle],
    rings_en: Option<&[Vec<[f64; 2]>]>,
    _markers: &[([f64; 2], String)],
) -> Option<String> {
    let flat: Vec<[[f64; 2]; 3]> = tris.iter().map(|t| t.map(|[x, _, z]| [x, -z])).collect();
    let mut b = bounds(flat.iter().flatten().copied());
    if let Some(rings) = rings_en {
        for r in rings {
            let rb = bounds(r.iter().copied());
            b = [b[0].min(rb[0]), b[1].min(rb[1]), b[2].max(rb[2]), b[3].max(rb[3])];
        }
    }
    if !b[0].is_finite() {
        return None;
    }

    let pad_px = 28.0;
    let footer_h = 34.0;
    let avail_w = (canvas.width as f64 - 2.0 * pad_px).max(10.0);
    let avail_h = (canvas.height as f64 - 2.0 * pad_px - footer_h).max(10.0);
    let span_x = (b[2] - b[0]).max(1.0);
    let span_y = (b[3] - b[1]).max(1.0);
    let scale = (avail_w / span_x).min(avail_h / span_y) * 0.92;
    let mid_x = 0.5 * (b[0] + b[2]);
    let mid_y = 0.5 * (b[1] + b[3]);
    let cx = 0.5 * canvas.width as f64;
    let cy = 0.5 * (canvas.height as f64 - footer_h);

    let to_px = |[e, n]: [f64; 2]| -> [f64; 2] { [cx + (e - mid_x) * scale, cy - (n - mid_y) * scale] };
    let from_px = |px: f64, py: f64| -> [f64; 2] { [mid_x + (px - cx) / scale, mid_y - (py - cy) / scale] };

    // Rasterize model footprint onto a pixel mask
    let w = canvas.width as usize;
    let h = (canvas.height as usize).saturating_sub(footer_h as usize);
    let mut mod_mask = vec![false; w * h];
    for t in &flat {
        if area(t).abs() < 1e-9 {
            continue;
        }
        let p = t.map(to_px);
        let min_x = p[0][0].min(p[1][0]).min(p[2][0]).floor().max(0.0) as usize;
        let max_x = p[0][0].max(p[1][0]).max(p[2][0]).ceil().min((w - 1) as f64) as usize;
        let min_y = p[0][1].min(p[1][1]).min(p[2][1]).floor().max(0.0) as usize;
        let max_y = p[0][1].max(p[1][1]).max(p[2][1]).ceil().min((h - 1) as f64) as usize;
        for py in min_y..=max_y {
            let row = py * w;
            for px in min_x..=max_x {
                if !mod_mask[row + px] && inside(from_px(px as f64 + 0.5, py as f64 + 0.5), t) {
                    mod_mask[row + px] = true;
                }
            }
        }
    }

    let (mut both, mut out_cnt, mut mod_cnt) = (0usize, 0usize, 0usize);
    for py in 0..h {
        let row = py * w;
        for px in 0..w {
            let in_m = mod_mask[row + px];
            let in_o = rings_en.is_some_and(|rings| {
                let pt = from_px(px as f64 + 0.5, py as f64 + 0.5);
                inside(pt, &rings[0]) && !rings[1..].iter().any(|hole| inside(pt, hole))
            });
            out_cnt += usize::from(in_o);
            mod_cnt += usize::from(in_m);
            both += usize::from(in_o && in_m);
            let col = match (in_o, in_m) {
                (true, true) => Some([66, 138, 178]),   // model inside outline (good: teal-blue)
                (true, false) => Some([168, 218, 176]), // outline uncovered (mint green)
                (false, true) if rings_en.is_some() => Some([228, 118, 86]), // overhang/outside (coral)
                (false, true) => Some([78, 132, 168]),  // standalone GLB silhouette
                (false, false) => None,
            };
            if let Some(c) = col {
                canvas.put_pixel(px as u32, py as u32, c);
            }
        }
    }

    // Crisp outline borders (outer in dark green, courtyard holes in dark grey)
    if let Some(rings) = rings_en {
        for (idx, ring) in rings.iter().enumerate() {
            let c = if idx == 0 { [24, 112, 62] } else { [90, 96, 106] };
            let pts: Vec<[f64; 2]> = ring.iter().copied().map(to_px).collect();
            canvas.draw_polyline(&pts, true, c);
        }
    }

    // Origin crosshair at (0, 0)
    let o = to_px([0.0, 0.0]);
    canvas.draw_line(o[0] - 5.0, o[1], o[0] + 5.0, o[1], [30, 34, 42]);
    canvas.draw_line(o[0], o[1] - 5.0, o[0], o[1] + 5.0, [30, 34, 42]);

    draw_north_and_scale(canvas, scale, footer_h as u32, rings_en.is_some());

    rings_en.map(|_| {
        let cov = if out_cnt == 0 { 0.0 } else { 100.0 * both as f64 / out_cnt as f64 };
        let ins = if mod_cnt == 0 { 0.0 } else { 100.0 * both as f64 / mod_cnt as f64 };
        format!("cov {:.0}% in {:.0}%", cov, ins)
    })
}

fn render_city_plan_2d(
    canvas: &mut Canvas,
    tris: &[Triangle],
    all_rings: &[Vec<Vec<[f64; 2]>>],
    markers: &[([f64; 2], String)],
) {
    let flat: Vec<[[f64; 2]; 3]> = tris.iter().map(|t| t.map(|[x, _, z]| [x, -z])).collect();
    let mut b = bounds(flat.iter().flatten().copied());
    for rings in all_rings {
        for r in rings {
            let rb = bounds(r.iter().copied());
            b = [b[0].min(rb[0]), b[1].min(rb[1]), b[2].max(rb[2]), b[3].max(rb[3])];
        }
    }
    for (pt, _) in markers {
        b = [b[0].min(pt[0]), b[1].min(pt[1]), b[2].max(pt[0]), b[3].max(pt[1])];
    }
    if !b[0].is_finite() {
        return;
    }

    let pad_px = 32.0;
    let footer_h = 34.0;
    let avail_w = (canvas.width as f64 - 2.0 * pad_px).max(10.0);
    let avail_h = (canvas.height as f64 - 2.0 * pad_px - footer_h).max(10.0);
    let span_x = (b[2] - b[0]).max(20.0);
    let span_y = (b[3] - b[1]).max(20.0);
    let scale = (avail_w / span_x).min(avail_h / span_y) * 0.92;
    let mid_x = 0.5 * (b[0] + b[2]);
    let mid_y = 0.5 * (b[1] + b[3]);
    let cx = 0.5 * canvas.width as f64;
    let cy = 0.5 * (canvas.height as f64 - footer_h);
    let to_px = |[e, n]: [f64; 2]| -> [f64; 2] { [cx + (e - mid_x) * scale, cy - (n - mid_y) * scale] };

    // Light metric grid
    let step = nice_step(span_x.max(span_y) / 6.0);
    let mut gx = (b[0] / step).floor() * step;
    while gx <= b[2] + step {
        let p0 = to_px([gx, b[1] - step]);
        let p1 = to_px([gx, b[3] + step]);
        canvas.draw_line(p0[0], p0[1], p1[0], p1[1], [230, 234, 238]);
        gx += step;
    }
    let mut gy = (b[1] / step).floor() * step;
    while gy <= b[3] + step {
        let p0 = to_px([b[0] - step, gy]);
        let p1 = to_px([b[2] + step, gy]);
        canvas.draw_line(p0[0], p0[1], p1[0], p1[1], [230, 234, 238]);
        gy += step;
    }

    // Fill outlines (mint green), punch holes, then overlay projected model triangles (teal-blue)
    let w = canvas.width as usize;
    let h = (canvas.height as usize).saturating_sub(footer_h as usize);
    for rings in all_rings {
        let rb = bounds(rings[0].iter().copied());
        let p0 = to_px([rb[0], rb[3]]);
        let p1 = to_px([rb[2], rb[1]]);
        let x0 = p0[0].floor().max(0.0) as usize;
        let x1 = p1[0].ceil().min((w - 1) as f64) as usize;
        let y0 = p0[1].floor().max(0.0) as usize;
        let y1 = p1[1].ceil().min((h - 1) as f64) as usize;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let pt = [mid_x + (px as f64 + 0.5 - cx) / scale, mid_y - (py as f64 + 0.5 - cy) / scale];
                if inside(pt, &rings[0]) && !rings[1..].iter().any(|hole| inside(pt, hole)) {
                    canvas.put_pixel(px as u32, py as u32, [168, 218, 176]);
                }
            }
        }
    }

    for t in &flat {
        if area(t).abs() < 1e-9 {
            continue;
        }
        let p = t.map(to_px);
        let x0 = p[0][0].min(p[1][0]).min(p[2][0]).floor().max(0.0) as usize;
        let x1 = p[0][0].max(p[1][0]).max(p[2][0]).ceil().min((w - 1) as f64) as usize;
        let y0 = p[0][1].min(p[1][1]).min(p[2][1]).floor().max(0.0) as usize;
        let y1 = p[0][1].max(p[1][1]).max(p[2][1]).ceil().min((h - 1) as f64) as usize;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let pt = [mid_x + (px as f64 + 0.5 - cx) / scale, mid_y - (py as f64 + 0.5 - cy) / scale];
                if inside(pt, t) {
                    canvas.put_pixel(px as u32, py as u32, [66, 138, 178]);
                }
            }
        }
    }

    for rings in all_rings {
        for (idx, ring) in rings.iter().enumerate() {
            let c = if idx == 0 { [24, 112, 62] } else { [90, 96, 106] };
            let pts: Vec<[f64; 2]> = ring.iter().copied().map(to_px).collect();
            canvas.draw_polyline(&pts, true, c);
        }
    }

    // Place non-overlapping labels for up to 24 features in the cluster
    let mut placed_boxes: Vec<[i32; 4]> = Vec::new();
    for (pt, label) in markers.iter().take(24) {
        let p = to_px(*pt);
        let lx = (p[0] as i32 + 4).clamp(6, canvas.width as i32 - 110);
        let ly = (p[1] as i32 - 4).clamp(6, h as i32 - 14);
        let bx = [lx - 2, ly - 2, lx + (label.len() as i32) * 6 + 2, ly + 10];
        if placed_boxes.iter().any(|o| !(bx[2] < o[0] || bx[0] > o[2] || bx[3] < o[1] || bx[1] > o[3])) {
            continue;
        }
        placed_boxes.push(bx);
        canvas.fill_rect(bx[0].max(0) as u32, bx[1].max(0) as u32, (bx[2] - bx[0]).max(1) as u32, 11, [252, 253, 255]);
        canvas.draw_text(lx.max(0) as u32, ly.max(0) as u32, label, 1, [30, 38, 50]);
    }

    draw_north_and_scale(canvas, scale, footer_h as u32, true);
}

fn draw_north_and_scale(canvas: &mut Canvas, px_per_metre: f64, footer_h: u32, legend: bool) {
    let y0 = canvas.height.saturating_sub(footer_h);
    canvas.fill_rect(0, y0, canvas.width, footer_h, [235, 238, 243]);
    canvas.fill_rect(0, y0, canvas.width, 1, [205, 210, 218]);

    // Scale bar (~80 px target)
    let bar_m = nice_step(80.0 / px_per_metre.max(1e-6));
    let bar_px = (bar_m * px_per_metre).round().clamp(16.0, 140.0) as u32;
    let by = y0 + 18;
    canvas.fill_rect(12, by, bar_px, 3, [40, 48, 60]);
    canvas.fill_rect(12, by - 3, 2, 7, [40, 48, 60]);
    canvas.fill_rect(12 + bar_px.saturating_sub(2), by - 3, 2, 7, [40, 48, 60]);
    let label = if bar_m >= 1000.0 { format!("{:.0} km", bar_m / 1000.0) } else { format!("{:.0} m", bar_m) };
    canvas.draw_text(14, y0 + 6, &label, 1, [40, 48, 60]);

    // Legend (outline / inside / overhang)
    if legend && canvas.width >= 320 {
        let lx = 12 + bar_px + 18;
        canvas.fill_rect(lx, y0 + 12, 9, 9, [66, 138, 178]);
        canvas.draw_text(lx + 12, y0 + 13, "FIT", 1, [40, 48, 60]);
        canvas.fill_rect(lx + 40, y0 + 12, 9, 9, [168, 218, 176]);
        canvas.draw_text(lx + 52, y0 + 13, "OUTLINE", 1, [40, 48, 60]);
        if lx + 145 < canvas.width {
            canvas.fill_rect(lx + 104, y0 + 12, 9, 9, [228, 118, 86]);
            canvas.draw_text(lx + 116, y0 + 13, "OUT", 1, [40, 48, 60]);
        }
    }

    // North arrow in top-right corner
    let nx = canvas.width.saturating_sub(20);
    canvas.draw_line(nx as f64, 24.0, nx as f64, 10.0, [40, 48, 60]);
    canvas.draw_line(nx as f64, 10.0, (nx - 4) as f64, 16.0, [40, 48, 60]);
    canvas.draw_line(nx as f64, 10.0, (nx + 4) as f64, 16.0, [40, 48, 60]);
    canvas.draw_text(nx.saturating_sub(3), 28, "N", 1, [40, 48, 60]);
}

fn common_id_prefix<'a>(mut ids: impl Iterator<Item = &'a str>) -> &'a str {
    let Some(first) = ids.next() else { return "" };
    let mut prefix = first;
    let mut count = 1usize;
    for id in ids {
        count += 1;
        let shared = prefix.bytes().zip(id.bytes()).take_while(|(a, b)| a == b).count();
        prefix = &prefix[..shared];
    }
    if count < 2 {
        return "";
    }
    match prefix.rfind(['-', '_', '/']) {
        Some(pos) if pos >= 3 => &prefix[..=pos],
        _ => "",
    }
}

fn nice_step(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return 10.0;
    }
    let exp = raw.log10().floor();
    let base = 10.0_f64.powf(exp);
    let frac = raw / base;
    let mult = if frac <= 1.5 {
        1.0
    } else if frac <= 3.5 {
        2.0
    } else if frac <= 7.5 {
        5.0
    } else {
        10.0
    };
    (mult * base).max(1.0)
}

fn norm3(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn sanitize_label(s: &str, max_len: usize) -> String {
    s.chars().map(|c| if c.is_ascii() && !c.is_control() { c } else { ' ' }).take(max_len).collect()
}

struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32, bg: [u8; 3]) -> Self {
        let mut pixels = vec![0u8; (width as usize) * (height as usize) * 3];
        for px in pixels.chunks_exact_mut(3) {
            px.copy_from_slice(&bg);
        }
        Self { width, height, pixels }
    }

    fn put_pixel(&mut self, x: u32, y: u32, c: [u8; 3]) {
        if x < self.width && y < self.height {
            let o = ((y as usize) * (self.width as usize) + (x as usize)) * 3;
            self.pixels[o..o + 3].copy_from_slice(&c);
        }
    }

    fn fill_sky(&mut self) {
        let h = self.height.max(1) as f32;
        for y in 0..self.height {
            let t = y as f32 / h;
            let c = [(170.0 + 62.0 * t) as u8, (198.0 + 38.0 * t) as u8, (228.0 + 18.0 * t) as u8];
            let start = (y as usize) * (self.width as usize) * 3;
            let end = start + (self.width as usize) * 3;
            for px in self.pixels[start..end].chunks_exact_mut(3) {
                px.copy_from_slice(&c);
            }
        }
    }

    fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, c: [u8; 3]) {
        let x1 = x.saturating_add(w).min(self.width);
        let y1 = y.saturating_add(h).min(self.height);
        for py in y..y1 {
            for px in x..x1 {
                self.put_pixel(px, py, c);
            }
        }
    }

    fn draw_line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, c: [u8; 3]) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).ceil().min(4000.0) as i32;
        if steps <= 0 {
            if x0 >= 0.0 && y0 >= 0.0 {
                self.put_pixel(x0.round() as u32, y0.round() as u32, c);
            }
            return;
        }
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let x = (x0 + t * (x1 - x0)).round() as i32;
            let y = (y0 + t * (y1 - y0)).round() as i32;
            if x >= 0 && y >= 0 {
                self.put_pixel(x as u32, y as u32, c);
            }
        }
    }

    fn draw_polyline(&mut self, pts: &[[f64; 2]], closed: bool, c: [u8; 3]) {
        if pts.len() < 2 {
            return;
        }
        for i in 0..pts.len() - 1 {
            self.draw_line(pts[i][0], pts[i][1], pts[i + 1][0], pts[i + 1][1], c);
        }
        if closed {
            let last = pts[pts.len() - 1];
            self.draw_line(last[0], last[1], pts[0][0], pts[0][1], c);
        }
    }

    fn blit(&mut self, src: &Canvas, dst_x: u32, dst_y: u32) {
        let copy_w = src.width.min(self.width.saturating_sub(dst_x)) as usize;
        let copy_h = src.height.min(self.height.saturating_sub(dst_y)) as usize;
        for y in 0..copy_h {
            let s = y * (src.width as usize) * 3;
            let d = ((dst_y as usize + y) * (self.width as usize) + dst_x as usize) * 3;
            self.pixels[d..d + copy_w * 3].copy_from_slice(&src.pixels[s..s + copy_w * 3]);
        }
    }

    fn downsample_2x(&self) -> Canvas {
        let w = (self.width / 2).max(1);
        let h = (self.height / 2).max(1);
        let mut out = Canvas::new(w, h, [0, 0, 0]);
        let sw = self.width as usize;
        for y in 0..h as usize {
            for x in 0..w as usize {
                let mut sum = [0u32; 3];
                for dy in 0..2 {
                    for dx in 0..2 {
                        let o = ((y * 2 + dy) * sw + (x * 2 + dx)) * 3;
                        for (k, ch) in sum.iter_mut().enumerate() {
                            *ch += u32::from(self.pixels[o + k]);
                        }
                    }
                }
                out.put_pixel(x as u32, y as u32, [(sum[0] / 4) as u8, (sum[1] / 4) as u8, (sum[2] / 4) as u8]);
            }
        }
        out
    }

    fn draw_text(&mut self, mut x: u32, y: u32, text: &str, scale: u32, color: [u8; 3]) {
        for ch in text.chars() {
            let rows = glyph_5x7(ch.to_ascii_uppercase());
            for (ry, bits) in rows.iter().enumerate() {
                for rx in 0..5u32 {
                    if (bits >> (4 - rx)) & 1 == 1 {
                        self.fill_rect(x + rx * scale, y + (ry as u32) * scale, scale, scale, color);
                    }
                }
            }
            x = x.saturating_add(6 * scale);
            if x >= self.width {
                break;
            }
        }
    }

    fn save_png(&self, path: &Path) -> Result<(), String> {
        save_png(path, self.width, self.height, png::ColorType::Rgb, &self.pixels)
    }
}

fn save_png(path: &Path, width: u32, height: u32, color: png::ColorType, pixels: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| format!("{}: {e}", path.display()))?;
    writer.write_image_data(pixels).map_err(|e| format!("{}: {e}", path.display()))
}

/// Minimal 5×7 bitmap font (uppercase ASCII + digits + punctuation).
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1c, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1c],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1b, 0x11],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        '3' => [0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        '-' => [0x00, 0x00, 0x00, 0x1f, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1f],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x0c],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        ':' => [0x00, 0x0c, 0x0c, 0x00, 0x0c, 0x0c, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        '%' => [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '+' => [0x00, 0x04, 0x04, 0x1f, 0x04, 0x04, 0x00],
        _ => [0x00; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_coordinates_follow_perspective_depth() {
        let mut depth = [f32::INFINITY];
        let points = [[0., 0., 1.], [2., 0., 2.], [0., 2., 2.]];
        rasterize([1, 1], points, &mut depth, true, |_, weights| {
            assert_eq!(weights, [2. / 3., 1. / 6., 1. / 6.]);
        });
        assert_eq!(depth[0], 4. / 3.);
    }

    #[test]
    fn shadow_only_reaches_samples_behind_the_surface() {
        let wall = [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]];
        let shadow = Shadow::new(&[wall], [0.; 3], 2., [0., 0., 1.]);
        let lit = |p| shadow.visibility([shadow.project(p); 3], [1., 0., 0.], 1.);
        assert_eq!(lit([0., 0., 0.]), 1.);
        assert_eq!(lit([0., 0., -1.]), 0.);
        assert_eq!(lit([0., -5., -1.]), 1.);
    }
}
