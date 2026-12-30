//! Exports areas of the many.town map to standard open formats:
//! - glTF 2.0 (`.glb`) for Three.js, Godot, Unity, Unreal and Blender
//! - OGC 3D Tiles 1.1 (`tileset.json` + `.glb`) for Cesium and large scenes
//! - GeoParquet 1.1.0 (`.parquet`) for DuckDB, PyArrow, QGIS and routing/analysis
pub mod geoparquet;
pub mod glb;
pub mod materials;
pub mod store;
pub mod tiles3d;

use glb::{build_glb, CreditEntry, ElevationMode, GlbOptions, GlbSummary};
use map_format::proto::{RenderTile, SemanticTile, Source};
use map_format::UNIT;
use serde::Serialize;
use std::fs;
use std::path::Path;
use store::{credits_for, Bbox, Store};
use tiles3d::{export_tiles3d, Tiles3dSummary};

#[derive(Clone, Debug, Serialize)]
pub struct CreditsDocument {
    pub snapshot: String,
    pub area: [f64; 4],
    pub origin: [f64; 2],
    pub sources: Vec<CreditEntry>,
}

/// Writes `credits.json` and `CREDITS.md` so attribution always travels with exports.
pub fn write_credits(snapshot_id: &str, bbox: &Bbox, sources: &[Source], out_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let (lat, lon) = bbox.centre();
    let entries: Vec<CreditEntry> = sources.iter().map(CreditEntry::from).collect();
    let doc = CreditsDocument {
        snapshot: snapshot_id.to_owned(),
        area: [bbox.south, bbox.west, bbox.north, bbox.east],
        origin: [lat, lon],
        sources: entries.clone(),
    };
    let json = serde_json::to_string_pretty(&doc).map_err(|e| format!("credits.json: {e}"))?;
    fs::write(out_dir.join("credits.json"), format!("{json}\n")).map_err(|e| format!("write credits.json: {e}"))?;

    let mut md = String::from("# Map credits\n\n");
    md.push_str("Data exported from [many.town](https://many.town) (code MIT, map data ODbL 1.0 unless noted).\n\n");
    if entries.is_empty() {
        md.push_str("- Map data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright) (ODbL-1.0)\n");
    } else {
        for c in &entries {
            let link = if c.url.is_empty() { c.credit.clone() } else { format!("[{}]({})", c.credit, c.url) };
            let lic = if c.license.is_empty() { String::new() } else { format!(" — {}", c.license) };
            let ver = if c.version.is_empty() { String::new() } else { format!(" ({})", c.version) };
            md.push_str(&format!("- {link}{ver}{lic}\n"));
        }
    }
    fs::write(out_dir.join("CREDITS.md"), md).map_err(|e| format!("write CREDITS.md: {e}"))
}

/// Fetches detail render tiles (z16, falling back to z14) covering `bbox`.
pub fn load_render_tiles(
    store: &mut Store,
    entries: &std::collections::BTreeMap<map_format::TileId, map_format::proto::TileEntry>,
    bbox: &Bbox,
    zoom: u8,
) -> Result<Vec<RenderTile>, String> {
    let mut out = Vec::new();
    for id in bbox.tiles(zoom) {
        if let Some(entry) = entries.get(&id) {
            if let Some(tile) = store.render_tile(entry)? {
                out.push(tile);
            }
        }
    }
    if out.is_empty() && zoom == 16 {
        for id in bbox.tiles(UNIT) {
            if let Some(entry) = entries.get(&id) {
                if let Some(tile) = store.render_tile(entry)? {
                    out.push(tile);
                }
            }
        }
    }
    Ok(out)
}

pub fn load_semantic_tiles(
    store: &mut Store,
    entries: &std::collections::BTreeMap<map_format::TileId, map_format::proto::TileEntry>,
    bbox: &Bbox,
) -> Result<Vec<SemanticTile>, String> {
    let mut out = Vec::new();
    for id in bbox.tiles(UNIT) {
        if let Some(entry) = entries.get(&id) {
            if let Some(tile) = store.semantic_tile(entry)? {
                out.push(tile);
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, Serialize)]
pub struct ExportReport {
    pub snapshot: String,
    pub glb: Option<GlbSummary>,
    pub tiles3d: Option<Tiles3dSummary>,
    pub geoparquet: Option<geoparquet::GeoParquetSummary>,
    pub credits: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Glb,
    Tiles3d,
    GeoParquet,
    All,
}

pub struct ExportRequest {
    pub format: ExportFormat,
    pub bbox: Bbox,
    pub channel: String,
    pub zoom: u8,
    pub elevation: ElevationMode,
    pub include_props: bool,
    pub clip: bool,
}

pub fn export_area(store: &mut Store, req: &ExportRequest, out_dir: &Path) -> Result<ExportReport, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let (snap_id, snapshot) = store.snapshot(&req.channel)?;
    let entries = store.entries_in(&snapshot, &req.bbox)?;
    let credits = credits_for(&snapshot, &req.bbox);
    write_credits(&snap_id, &req.bbox, &credits, out_dir)?;

    let mut report =
        ExportReport { snapshot: snap_id, glb: None, tiles3d: None, geoparquet: None, credits: credits.len() };

    if matches!(req.format, ExportFormat::Glb | ExportFormat::All) {
        let tiles = load_render_tiles(store, &entries, &req.bbox, req.zoom)?;
        let (lat, lon) = req.bbox.centre();
        let (bytes, summary) = build_glb(
            &tiles,
            &credits,
            &GlbOptions {
                origin_lat: lat,
                origin_lon: lon,
                elevation: req.elevation,
                clip: req.clip.then_some(req.bbox),
                include_props: req.include_props,
            },
        )?;
        fs::write(out_dir.join("area.glb"), &bytes).map_err(|e| format!("write area.glb: {e}"))?;
        report.glb = Some(summary);
    }

    if matches!(req.format, ExportFormat::Tiles3d | ExportFormat::All) {
        let target = if req.format == ExportFormat::All { out_dir.join("3dtiles") } else { out_dir.to_path_buf() };
        report.tiles3d = Some(export_tiles3d(store, &entries, &req.bbox, &credits, &target)?);
    }

    if matches!(req.format, ExportFormat::GeoParquet | ExportFormat::All) {
        let target = if req.format == ExportFormat::All { out_dir.join("geoparquet") } else { out_dir.to_path_buf() };
        let semantics = load_semantic_tiles(store, &entries, &req.bbox)?;
        report.geoparquet = Some(geoparquet::export_geoparquet(&semantics, &target)?);
    }

    Ok(report)
}
