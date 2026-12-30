//! Pure-Rust GeoParquet 1.1.0 writer for semantic map layers (roads, buildings,
//! crossings, props).
//!
//! Writes standard Apache Parquet v1 files (ZSTD-compressed PLAIN data pages,
//! Thrift Compact Protocol metadata) with ISO WKB geometries in WGS84 degrees
//! and GeoParquet 1.1.0 `"geo"` file metadata. Readable by DuckDB, PyArrow,
//! GDAL/OGR, QGIS and Polars.
use crate::glb::model_slug;
use map_format::geo::TileId;
use map_format::proto::{Evidence, Roof, SemanticTile, Structure};
use map_format::{SEMANTIC_EXTENT, UNIT};
use serde::Serialize;
use serde_json::json;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Serialize)]
pub struct GeoParquetSummary {
    pub roads: usize,
    pub buildings: usize,
    pub crossings: usize,
    pub props: usize,
}

// ------------------------------------------------------------ WKB geometry

fn wkb_point(lon: f64, lat: f64) -> Vec<u8> {
    let mut out = Vec::with_capacity(21);
    out.push(1); // little-endian
    out.extend_from_slice(&1u32.to_le_bytes()); // Point
    out.extend_from_slice(&lon.to_le_bytes());
    out.extend_from_slice(&lat.to_le_bytes());
    out
}

fn wkb_linestring(pts: &[[f64; 2]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(9 + pts.len() * 16);
    out.push(1);
    out.extend_from_slice(&2u32.to_le_bytes()); // LineString
    out.extend_from_slice(&(pts.len() as u32).to_le_bytes());
    for [lon, lat] in pts {
        out.extend_from_slice(&lon.to_le_bytes());
        out.extend_from_slice(&lat.to_le_bytes());
    }
    out
}

fn wkb_polygon(rings: &[Vec<[f64; 2]>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(1);
    out.extend_from_slice(&3u32.to_le_bytes()); // Polygon
    out.extend_from_slice(&(rings.len() as u32).to_le_bytes());
    for ring in rings {
        let closed = ring.len() >= 3 && ring.first() != ring.last();
        let count = ring.len() + usize::from(closed);
        out.extend_from_slice(&(count as u32).to_le_bytes());
        for [lon, lat] in ring {
            out.extend_from_slice(&lon.to_le_bytes());
            out.extend_from_slice(&lat.to_le_bytes());
        }
        if closed {
            out.extend_from_slice(&ring[0][0].to_le_bytes());
            out.extend_from_slice(&ring[0][1].to_le_bytes());
        }
    }
    out
}

// --------------------------------------------------- Thrift Compact Protocol

struct Compact {
    buf: Vec<u8>,
    last_field: Vec<i16>,
}

impl Compact {
    fn new() -> Self {
        Self { buf: Vec::new(), last_field: vec![0] }
    }

    fn uvarint(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.buf.push(((n & 0x7f) as u8) | 0x80);
            n >>= 7;
        }
        self.buf.push(n as u8);
    }

    fn zigzag32(n: i32) -> u32 {
        ((n << 1) ^ (n >> 31)) as u32
    }

    fn zigzag64(n: i64) -> u64 {
        ((n << 1) ^ (n >> 63)) as u64
    }

    fn field_header(&mut self, id: i16, kind: u8) {
        let last = *self.last_field.last().unwrap();
        let delta = id - last;
        if (1..=15).contains(&delta) {
            self.buf.push(((delta as u8) << 4) | (kind & 0x0f));
        } else {
            self.buf.push(kind & 0x0f);
            self.uvarint(Self::zigzag32(i32::from(id)) as u64);
        }
        *self.last_field.last_mut().unwrap() = id;
    }

    fn i32_field(&mut self, id: i16, v: i32) {
        self.field_header(id, 5); // I32
        self.uvarint(Self::zigzag32(v) as u64);
    }

    fn i64_field(&mut self, id: i16, v: i64) {
        self.field_header(id, 6); // I64
        self.uvarint(Self::zigzag64(v));
    }

    fn str_field(&mut self, id: i16, s: &str) {
        self.field_header(id, 8); // BINARY
        self.uvarint(s.len() as u64);
        self.buf.extend_from_slice(s.as_bytes());
    }

    fn begin_struct_field(&mut self, id: i16) {
        self.field_header(id, 12); // STRUCT
        self.last_field.push(0);
    }

    fn begin_struct(&mut self) {
        self.last_field.push(0);
    }

    fn end_struct(&mut self) {
        self.buf.push(0); // STOP
        self.last_field.pop();
    }

    fn list_header(&mut self, id: i16, elem_type: u8, len: usize) {
        self.field_header(id, 9); // LIST
        if len < 15 {
            self.buf.push(((len as u8) << 4) | (elem_type & 0x0f));
        } else {
            self.buf.push(0xf0 | (elem_type & 0x0f));
            self.uvarint(len as u64);
        }
    }

    fn raw_i32(&mut self, v: i32) {
        self.uvarint(Self::zigzag32(v) as u64);
    }

    fn raw_str(&mut self, s: &str) {
        self.uvarint(s.len() as u64);
        self.buf.extend_from_slice(s.as_bytes());
    }
}

// ------------------------------------------------------ Parquet v1 writer

enum ColumnData {
    Bool(Vec<bool>),
    I32(Vec<i32>),
    I64(Vec<i64>),
    F64(Vec<f64>),
    Utf8(Vec<String>),
    Binary(Vec<Vec<u8>>),
}

struct Column {
    name: &'static str,
    data: ColumnData,
}

impl Column {
    fn physical_type(&self) -> i32 {
        match self.data {
            ColumnData::Bool(_) => 0,
            ColumnData::I32(_) => 1,
            ColumnData::I64(_) => 2,
            ColumnData::F64(_) => 5,
            ColumnData::Utf8(_) | ColumnData::Binary(_) => 6,
        }
    }

    fn is_utf8(&self) -> bool {
        matches!(self.data, ColumnData::Utf8(_))
    }

    fn len(&self) -> usize {
        match &self.data {
            ColumnData::Bool(v) => v.len(),
            ColumnData::I32(v) => v.len(),
            ColumnData::I64(v) => v.len(),
            ColumnData::F64(v) => v.len(),
            ColumnData::Utf8(v) => v.len(),
            ColumnData::Binary(v) => v.len(),
        }
    }

    fn encode_plain(&self) -> Vec<u8> {
        match &self.data {
            ColumnData::Bool(vals) => {
                let mut out = vec![0u8; vals.len().div_ceil(8)];
                for (i, &b) in vals.iter().enumerate() {
                    if b {
                        out[i / 8] |= 1 << (i % 8);
                    }
                }
                out
            }
            ColumnData::I32(vals) => {
                let mut out = Vec::with_capacity(vals.len() * 4);
                for &v in vals {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out
            }
            ColumnData::I64(vals) => {
                let mut out = Vec::with_capacity(vals.len() * 8);
                for &v in vals {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out
            }
            ColumnData::F64(vals) => {
                let mut out = Vec::with_capacity(vals.len() * 8);
                for &v in vals {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out
            }
            ColumnData::Utf8(vals) => {
                let mut out = Vec::new();
                for s in vals {
                    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
                    out.extend_from_slice(s.as_bytes());
                }
                out
            }
            ColumnData::Binary(vals) => {
                let mut out = Vec::new();
                for b in vals {
                    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
                    out.extend_from_slice(b);
                }
                out
            }
        }
    }
}

struct ChunkInfo {
    name: &'static str,
    physical_type: i32,
    num_values: i64,
    offset: i64,
    total_uncompressed: i64,
    total_compressed: i64,
}

fn write_parquet(path: &Path, columns: &[Column], geometry_type: &str, bbox: Option<[f64; 4]>) -> Result<(), String> {
    let num_rows = columns.first().map_or(0, Column::len);
    for col in columns {
        if col.len() != num_rows {
            return Err(format!("column {} length mismatch", col.name));
        }
    }

    let mut file = Vec::new();
    file.extend_from_slice(b"PAR1");

    let mut chunks = Vec::with_capacity(columns.len());
    if num_rows > 0 {
        for col in columns {
            let offset = file.len() as i64;
            let raw = col.encode_plain();
            let compressed = zstd::bulk::compress(&raw, 3).map_err(|e| format!("zstd: {e}"))?;

            let mut hdr = Compact::new();
            hdr.i32_field(1, 0); // PageType::DATA_PAGE
            hdr.i32_field(2, raw.len() as i32);
            hdr.i32_field(3, compressed.len() as i32);
            hdr.begin_struct_field(5); // DataPageHeader
            hdr.i32_field(1, num_rows as i32);
            hdr.i32_field(2, 0); // Encoding::PLAIN
            hdr.i32_field(3, 3); // Encoding::RLE (unused for REQUIRED)
            hdr.i32_field(4, 3); // Encoding::RLE (unused for REQUIRED)
            hdr.end_struct();
            hdr.end_struct();

            let hdr_len = hdr.buf.len() as i64;
            file.extend_from_slice(&hdr.buf);
            file.extend_from_slice(&compressed);

            chunks.push(ChunkInfo {
                name: col.name,
                physical_type: col.physical_type(),
                num_values: num_rows as i64,
                offset,
                total_uncompressed: hdr_len + raw.len() as i64,
                total_compressed: hdr_len + compressed.len() as i64,
            });
        }
    }

    let mut geo_col = json!({
        "encoding": "WKB",
        "geometry_types": [geometry_type],
        "edges": "planar"
    });
    if let Some(b) = bbox {
        geo_col["bbox"] = json!(b);
    }
    let geo_meta = json!({
        "version": "1.1.0",
        "primary_column": "geometry",
        "columns": {
            "geometry": geo_col
        }
    })
    .to_string();

    let mut meta = Compact::new();
    meta.i32_field(1, 1); // version = 1

    // 2: schema (root + one element per column)
    meta.list_header(2, 12, 1 + columns.len());
    // root SchemaElement
    meta.begin_struct();
    meta.str_field(4, "schema");
    meta.i32_field(5, columns.len() as i32);
    meta.end_struct();
    for col in columns {
        meta.begin_struct();
        meta.i32_field(1, col.physical_type());
        meta.i32_field(3, 0); // REQUIRED
        meta.str_field(4, col.name);
        if col.is_utf8() {
            meta.i32_field(6, 0); // ConvertedType::UTF8
            meta.begin_struct_field(10); // LogicalType::STRING
            meta.begin_struct_field(1); // StringType {}
            meta.end_struct();
            meta.end_struct();
        }
        meta.end_struct();
    }

    meta.i64_field(3, num_rows as i64);

    // 4: row_groups
    if num_rows > 0 {
        let total_byte_size: i64 = chunks.iter().map(|c| c.total_uncompressed).sum();
        meta.list_header(4, 12, 1);
        meta.begin_struct();
        meta.list_header(1, 12, chunks.len());
        for c in &chunks {
            meta.begin_struct(); // ColumnChunk
            meta.i64_field(2, c.offset); // file_offset
            meta.begin_struct_field(3); // ColumnMetaData
            meta.i32_field(1, c.physical_type);
            meta.list_header(2, 5, 1); // encodings = [PLAIN]
            meta.raw_i32(0);
            meta.list_header(3, 8, 1); // path_in_schema = [name]
            meta.raw_str(c.name);
            meta.i32_field(4, 6); // CompressionCodec::ZSTD
            meta.i64_field(5, c.num_values);
            meta.i64_field(6, c.total_uncompressed);
            meta.i64_field(7, c.total_compressed);
            meta.i64_field(9, c.offset); // data_page_offset
            meta.end_struct();
            meta.end_struct();
        }
        meta.i64_field(2, total_byte_size);
        meta.i64_field(3, num_rows as i64);
        meta.end_struct();
    } else {
        meta.list_header(4, 12, 0);
    }

    // 5: key_value_metadata
    meta.list_header(5, 12, 1);
    meta.begin_struct();
    meta.str_field(1, "geo");
    meta.str_field(2, &geo_meta);
    meta.end_struct();

    meta.str_field(6, "many-town-export");
    meta.end_struct();

    let meta_len = meta.buf.len() as u32;
    file.extend_from_slice(&meta.buf);
    file.extend_from_slice(&meta_len.to_le_bytes());
    file.extend_from_slice(b"PAR1");

    fs::write(path, &file).map_err(|e| format!("{}: {e}", path.display()))
}

// ------------------------------------------------- SemanticTile extraction

fn tile_lonlat(id: TileId, x: i32, y: i32) -> [f64; 2] {
    let (lat, lon) = id.at(f64::from(x) / SEMANTIC_EXTENT, f64::from(y) / SEMANTIC_EXTENT);
    [lon.to_degrees(), lat.to_degrees()]
}

fn extend_bbox(bbox: &mut Option<[f64; 4]>, [lon, lat]: [f64; 2]) {
    *bbox = Some(match *bbox {
        Some([w, s, e, n]) => [w.min(lon), s.min(lat), e.max(lon), n.max(lat)],
        None => [lon, lat, lon, lat],
    });
}

fn evidence_str(e: Evidence) -> &'static str {
    match e {
        Evidence::Unknown => "unknown",
        Evidence::Surveyed => "surveyed",
        Evidence::Measured => "measured",
        Evidence::Mapped => "mapped",
        Evidence::Detected => "detected",
        Evidence::Inferred => "inferred",
        Evidence::Procedural => "procedural",
    }
}

fn structure_str(s: Structure) -> &'static str {
    match s {
        Structure::Ground => "ground",
        Structure::Bridge => "bridge",
        Structure::Tunnel => "tunnel",
    }
}

fn roof_str(r: Roof) -> &'static str {
    match r {
        Roof::Flat => "flat",
        Roof::Gabled => "gabled",
        Roof::Hipped => "hipped",
        Roof::Pyramidal => "pyramidal",
    }
}

fn hex_rgb(rgb: u32) -> String {
    if rgb == 0 {
        String::new()
    } else {
        format!("#{rgb:06x}")
    }
}

/// Writes `roads.parquet`, `buildings.parquet`, `crossings.parquet`, and `props.parquet` into `out_dir`.
pub fn export_geoparquet(tiles: &[SemanticTile], out_dir: &Path) -> Result<GeoParquetSummary, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;

    // Roads
    let (mut r_id, mut r_class, mut r_name, mut r_width, mut r_lanes, mut r_fwd) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let (mut r_oneway, mut r_round, mut r_layer, mut r_struct, mut r_speed, mut r_unpaved, mut r_ev, mut r_geom) =
        (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut r_bbox = None;

    // Buildings
    let (mut b_id, mut b_h, mut b_min_h, mut b_levels, mut b_roof, mut b_roof_h) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let (mut b_wall, mut b_roof_col, mut b_use, mut b_ground, mut b_from, mut b_to, mut b_ev, mut b_geom) =
        (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut b_bbox = None;

    // Crossings
    let (mut c_id, mut c_zebra, mut c_yellow, mut c_sig, mut c_island, mut c_stripes, mut c_ev, mut c_conf, mut c_geom) =
        (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut c_bbox = None;

    // Props
    let (mut p_model, mut p_yaw, mut p_h, mut p_w, mut p_ev, mut p_geom) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut p_bbox = None;

    for tile in tiles {
        let Some(id) = TileId::new(UNIT, tile.x, tile.y) else { continue };

        for road in &tile.roads {
            let Some(line) = &road.line else { continue };
            let pts: Vec<[f64; 2]> = line.points().map(|[x, y]| tile_lonlat(id, x, y)).collect();
            if pts.len() < 2 {
                continue;
            }
            for &p in &pts {
                extend_bbox(&mut r_bbox, p);
            }
            r_id.push(road.id as i64);
            r_class.push(road.class.clone());
            r_name.push(road.name.clone());
            r_width.push(f64::from(road.width_cm) * 0.01);
            r_lanes.push(road.lanes as i32);
            r_fwd.push(road.lanes_forward as i32);
            r_oneway.push(road.oneway);
            r_round.push(road.roundabout);
            r_layer.push(road.layer);
            r_struct.push(structure_str(road.structure()).to_owned());
            r_speed.push(road.speed as i32);
            r_unpaved.push(road.unpaved);
            r_ev.push(evidence_str(road.width_evidence()).to_owned());
            r_geom.push(wkb_linestring(&pts));
        }

        for b in &tile.buildings {
            let Some(poly) = &b.polygon else { continue };
            let rings: Vec<Vec<[f64; 2]>> =
                poly.rings.iter().map(|r| r.points().map(|[x, y]| tile_lonlat(id, x, y)).collect()).collect();
            if rings.is_empty() || rings[0].len() < 3 {
                continue;
            }
            for &p in &rings[0] {
                extend_bbox(&mut b_bbox, p);
            }
            b_id.push(b.id as i64);
            b_h.push(f64::from(b.height_cm) * 0.01);
            b_min_h.push(f64::from(b.min_height_cm) * 0.01);
            b_levels.push(b.levels as i32);
            b_roof.push(roof_str(b.roof()).to_owned());
            b_roof_h.push(f64::from(b.roof_height_cm) * 0.01);
            b_wall.push(hex_rgb(b.wall_rgb));
            b_roof_col.push(hex_rgb(b.roof_rgb));
            b_use.push(b.r#use.clone());
            b_ground.push(b.ground_use.clone());
            b_from.push(b.built_from as i32);
            b_to.push(b.built_to as i32);
            b_ev.push(evidence_str(b.height_evidence()).to_owned());
            b_geom.push(wkb_polygon(&rings));
        }

        for c in &tile.crossings {
            let pt = tile_lonlat(id, c.x, c.y);
            extend_bbox(&mut c_bbox, pt);
            c_id.push(c.id as i64);
            c_zebra.push(c.zebra);
            c_yellow.push(c.yellow);
            c_sig.push(c.signals);
            c_island.push(c.island);
            c_stripes.push(c.stripes as i32);
            c_ev.push(evidence_str(c.evidence()).to_owned());
            c_conf.push(c.confidence as i32);
            c_geom.push(wkb_point(pt[0], pt[1]));
        }

        for p in &tile.props {
            let pt = tile_lonlat(id, p.x, p.y);
            extend_bbox(&mut p_bbox, pt);
            p_model.push(model_slug(p.model()).to_owned());
            p_yaw.push(f64::from(p.yaw) * 0.001_f64.to_degrees());
            p_h.push(f64::from(p.height_mm) * 0.001);
            p_w.push(f64::from(p.width_mm) * 0.001);
            p_ev.push(evidence_str(p.evidence()).to_owned());
            p_geom.push(wkb_point(pt[0], pt[1]));
        }
    }

    let summary =
        GeoParquetSummary { roads: r_id.len(), buildings: b_id.len(), crossings: c_id.len(), props: p_model.len() };

    write_parquet(
        &out_dir.join("roads.parquet"),
        &[
            Column { name: "id", data: ColumnData::I64(r_id) },
            Column { name: "class", data: ColumnData::Utf8(r_class) },
            Column { name: "name", data: ColumnData::Utf8(r_name) },
            Column { name: "width_m", data: ColumnData::F64(r_width) },
            Column { name: "lanes", data: ColumnData::I32(r_lanes) },
            Column { name: "lanes_forward", data: ColumnData::I32(r_fwd) },
            Column { name: "oneway", data: ColumnData::Bool(r_oneway) },
            Column { name: "roundabout", data: ColumnData::Bool(r_round) },
            Column { name: "layer", data: ColumnData::I32(r_layer) },
            Column { name: "structure", data: ColumnData::Utf8(r_struct) },
            Column { name: "speed_kmh", data: ColumnData::I32(r_speed) },
            Column { name: "unpaved", data: ColumnData::Bool(r_unpaved) },
            Column { name: "evidence", data: ColumnData::Utf8(r_ev) },
            Column { name: "geometry", data: ColumnData::Binary(r_geom) },
        ],
        "LineString",
        r_bbox,
    )?;

    write_parquet(
        &out_dir.join("buildings.parquet"),
        &[
            Column { name: "id", data: ColumnData::I64(b_id) },
            Column { name: "height_m", data: ColumnData::F64(b_h) },
            Column { name: "min_height_m", data: ColumnData::F64(b_min_h) },
            Column { name: "levels", data: ColumnData::I32(b_levels) },
            Column { name: "roof", data: ColumnData::Utf8(b_roof) },
            Column { name: "roof_height_m", data: ColumnData::F64(b_roof_h) },
            Column { name: "wall_colour", data: ColumnData::Utf8(b_wall) },
            Column { name: "roof_colour", data: ColumnData::Utf8(b_roof_col) },
            Column { name: "use_kind", data: ColumnData::Utf8(b_use) },
            Column { name: "ground_use", data: ColumnData::Utf8(b_ground) },
            Column { name: "built_from", data: ColumnData::I32(b_from) },
            Column { name: "built_to", data: ColumnData::I32(b_to) },
            Column { name: "height_evidence", data: ColumnData::Utf8(b_ev) },
            Column { name: "geometry", data: ColumnData::Binary(b_geom) },
        ],
        "Polygon",
        b_bbox,
    )?;

    write_parquet(
        &out_dir.join("crossings.parquet"),
        &[
            Column { name: "id", data: ColumnData::I64(c_id) },
            Column { name: "zebra", data: ColumnData::Bool(c_zebra) },
            Column { name: "yellow", data: ColumnData::Bool(c_yellow) },
            Column { name: "signals", data: ColumnData::Bool(c_sig) },
            Column { name: "island", data: ColumnData::Bool(c_island) },
            Column { name: "stripes", data: ColumnData::I32(c_stripes) },
            Column { name: "evidence", data: ColumnData::Utf8(c_ev) },
            Column { name: "confidence", data: ColumnData::I32(c_conf) },
            Column { name: "geometry", data: ColumnData::Binary(c_geom) },
        ],
        "Point",
        c_bbox,
    )?;

    write_parquet(
        &out_dir.join("props.parquet"),
        &[
            Column { name: "model", data: ColumnData::Utf8(p_model) },
            Column { name: "yaw_deg", data: ColumnData::F64(p_yaw) },
            Column { name: "height_m", data: ColumnData::F64(p_h) },
            Column { name: "width_m", data: ColumnData::F64(p_w) },
            Column { name: "evidence", data: ColumnData::Utf8(p_ev) },
            Column { name: "geometry", data: ColumnData::Binary(p_geom) },
        ],
        "Point",
        p_bbox,
    )?;

    Ok(summary)
}
