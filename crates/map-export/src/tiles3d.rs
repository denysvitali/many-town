//! Exports an area of the map as OGC 3D Tiles 1.1 (`tileset.json` + per-tile `.glb`).
//!
//! Each tile `.glb` uses local glTF metres (`+X` east, `+Y` up, `+Z` south)
//! centered at the tile's WGS84 midpoint, paired with an exact column-major
//! ENU-to-ECEF `transform` matrix on its 3D Tiles node so Cesium (Unreal,
//! Unity, web) and `3d-tiles-renderer` place every tile accurately on the Earth.
use crate::glb::{build_glb, CreditEntry, ElevationMode, GlbOptions};
use crate::store::{Bbox, Store};
use map_format::geo::{self, TileId};
use map_format::proto::{Source, TileEntry};
use map_format::UNIT;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Serialize)]
pub struct Tiles3dSummary {
    pub tiles: usize,
    pub bytes: usize,
    pub region: [f64; 6],
}

/// Column-major 4×4 ENU-to-ECEF transform matrix at `(lat_rad, lon_rad, height_m)`.
///
/// Matches 3D Tiles 1.1's glTF Y-up -> Z-up convention: glTF `(x, y, z)` becomes
/// tile Z-up `(x, -z, y)` which maps through `[east, north, up, origin]` to
/// `origin + x * east + y * up + z * south`.
pub fn enu_to_ecef_matrix(lat_rad: f64, lon_rad: f64, height_m: f64) -> [f64; 16] {
    let origin = geo::ecef(lat_rad, lon_rad, height_m);
    let [east, up, south] = geo::axes(lat_rad, lon_rad);
    let north = -south;
    [
        east.x, east.y, east.z, 0.0, // col 0: +X east
        north.x, north.y, north.z, 0.0, // col 1: +Y north
        up.x, up.y, up.z, 0.0, // col 2: +Z up
        origin.x, origin.y, origin.z, 1.0, // col 3: translation
    ]
}

/// `[west, south, east, north, min_h, max_h]` in radians and metres for a tile.
fn tile_region(id: TileId, min_h: f64, max_h: f64) -> [f64; 6] {
    let (north, west) = id.at(0.0, 0.0);
    let (south, east) = id.at(1.0, 1.0);
    [west, south, east, north, min_h, max_h.max(min_h + 1.0)]
}

fn merge_region(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3]), a[4].min(b[4]), a[5].max(b[5])]
}

struct WrittenTile {
    uri: String,
    transform: [f64; 16],
    region: [f64; 6],
    bytes: usize,
}

fn write_tile_glb(
    store: &mut Store,
    id: TileId,
    entry: &TileEntry,
    credits: &[Source],
    tiles_dir: &Path,
) -> Result<Option<WrittenTile>, String> {
    let Some(render) = store.render_tile(entry)? else { return Ok(None) };
    let (lat_rad, lon_rad) = id.at(0.5, 0.5);
    let base_m = f64::from(render.base_cm) * 0.01;
    let options = GlbOptions {
        origin_lat: lat_rad.to_degrees(),
        origin_lon: lon_rad.to_degrees(),
        elevation: ElevationMode::Fixed(base_m),
        clip: None,
        include_props: true,
    };
    let (bytes, _) = match build_glb(&[render], credits, &options) {
        Ok(ok) => ok,
        Err(_) => return Ok(None),
    };
    let name = format!("tiles/{}-{}-{}.glb", id.z, id.x, id.y);
    fs::write(tiles_dir.join(format!("{}-{}-{}.glb", id.z, id.x, id.y)), &bytes)
        .map_err(|e| format!("write {name}: {e}"))?;
    let transform = enu_to_ecef_matrix(lat_rad, lon_rad, base_m);
    let min_h = f64::from(entry.min_cm) * 0.01;
    let max_h = f64::from(entry.max_cm) * 0.01;
    let region = tile_region(id, min_h, max_h);
    Ok(Some(WrittenTile { uri: name, transform, region, bytes: bytes.len() }))
}

/// Writes `tileset.json` and `tiles/*.glb` into `out_dir`.
pub fn export_tiles3d(
    store: &mut Store,
    entries: &BTreeMap<TileId, TileEntry>,
    bbox: &Bbox,
    credits: &[Source],
    out_dir: &Path,
) -> Result<Tiles3dSummary, String> {
    let tiles_dir = out_dir.join("tiles");
    fs::create_dir_all(&tiles_dir).map_err(|e| format!("{}: {e}", tiles_dir.display()))?;

    let mut total_tiles = 0usize;
    let mut total_bytes = 0usize;
    let mut root_region: Option<[f64; 6]> = None;
    let mut unit_children: Vec<Value> = Vec::new();

    for unit_id in bbox.tiles(UNIT) {
        let mut detail_nodes: Vec<Value> = Vec::new();
        let mut unit_region: Option<[f64; 6]> = None;

        for z16_id in unit_id.descendants(16) {
            // Only emit z16 tiles intersecting the requested bbox.
            let (north, west) = z16_id.at(0.0, 0.0);
            let (south, east) = z16_id.at(1.0, 1.0);
            if south.to_degrees() > bbox.north
                || north.to_degrees() < bbox.south
                || west.to_degrees() > bbox.east
                || east.to_degrees() < bbox.west
            {
                continue;
            }
            let Some(entry) = entries.get(&z16_id) else { continue };
            if let Some(t) = write_tile_glb(store, z16_id, entry, credits, &tiles_dir)? {
                total_tiles += 1;
                total_bytes += t.bytes;
                unit_region = Some(unit_region.map_or(t.region, |r| merge_region(r, t.region)));
                detail_nodes.push(json!({
                    "boundingVolume": { "region": t.region },
                    "geometricError": 0.0,
                    "transform": t.transform,
                    "content": { "uri": t.uri }
                }));
            }
        }

        // Optional z14 overview node if available.
        let z14_built = if let Some(entry) = entries.get(&unit_id) {
            write_tile_glb(store, unit_id, entry, credits, &tiles_dir)?
        } else {
            None
        };

        match (z14_built, detail_nodes.is_empty()) {
            (Some(t), false) => {
                total_tiles += 1;
                total_bytes += t.bytes;
                let merged = unit_region.map_or(t.region, |r| merge_region(r, t.region));
                root_region = Some(root_region.map_or(merged, |r| merge_region(r, merged)));
                unit_children.push(json!({
                    "boundingVolume": { "region": merged },
                    "geometricError": 16.0,
                    "refine": "REPLACE",
                    "transform": t.transform,
                    "content": { "uri": t.uri },
                    "children": detail_nodes
                }));
            }
            (Some(t), true) => {
                total_tiles += 1;
                total_bytes += t.bytes;
                root_region = Some(root_region.map_or(t.region, |r| merge_region(r, t.region)));
                unit_children.push(json!({
                    "boundingVolume": { "region": t.region },
                    "geometricError": 0.0,
                    "transform": t.transform,
                    "content": { "uri": t.uri }
                }));
            }
            (None, false) => {
                let region = unit_region.unwrap();
                root_region = Some(root_region.map_or(region, |r| merge_region(r, region)));
                unit_children.push(json!({
                    "boundingVolume": { "region": region },
                    "geometricError": 16.0,
                    "refine": "ADD",
                    "children": detail_nodes
                }));
            }
            (None, true) => {}
        }
    }

    let Some(region) = root_region else {
        return Err("no render tiles found for 3D Tiles export".into());
    };
    let credit_entries: Vec<CreditEntry> = credits.iter().map(CreditEntry::from).collect();
    let tileset = json!({
        "asset": {
            "version": "1.1",
            "generator": "many-town-export",
            "extras": {
                "manyTown": {
                    "credits": credit_entries
                }
            }
        },
        "geometricError": 256.0,
        "root": {
            "boundingVolume": { "region": region },
            "geometricError": 64.0,
            "refine": "ADD",
            "children": unit_children
        }
    });
    let tileset_bytes = serde_json::to_vec_pretty(&tileset).map_err(|e| format!("tileset.json: {e}"))?;
    total_bytes += tileset_bytes.len();
    fs::write(out_dir.join("tileset.json"), &tileset_bytes).map_err(|e| format!("write tileset.json: {e}"))?;

    Ok(Tiles3dSummary { tiles: total_tiles, bytes: total_bytes, region })
}
