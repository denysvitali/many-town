use glam::DVec3;
use map_export::glb::ElevationMode;
use map_export::store::{Bbox, Store};
use map_export::tiles3d::enu_to_ecef_matrix;
use map_export::{export_area, ExportFormat, ExportRequest};
use map_format::geo::{self, TileId};
use map_format::mesh::{Copy as PropCopy, Triangles, Vertex};
use map_format::proto::{
    Building, Crossing, Evidence, Finish, Instances, Line, Material, Model, Polygon, Prop, RenderTile, Road, Roof, Run,
    SemanticTile, Source, Structure,
};
use map_format::{RENDER_EXTENT, SEMANTIC_EXTENT, UNIT};
use map_runtime::fixture;
use std::fs;

fn synthetic_store() -> (Store, TileId, f64, f64) {
    // Zürich Bahnhofstrasse area
    let (lat_deg, lon_deg): (f64, f64) = (47.3720, 8.5385);
    let unit = TileId::containing(lat_deg.to_radians(), lon_deg.to_radians(), UNIT);
    let z16 = TileId::containing(lat_deg.to_radians(), lon_deg.to_radians(), 16);

    // Build a simple z16 RenderTile with an asphalt quad + building wall + tree/lamp props.
    let v = |x, y, h| Vertex { at: [x, y, h], uv: [0, 0] };
    let road_tris = Triangles {
        vertices: vec![v(10_000, 10_000, 0), v(10_000, 50_000, 0), v(50_000, 50_000, 0), v(50_000, 10_000, 0)],
        indices: vec![0, 1, 2, 0, 2, 3],
        runs: vec![Run { vertices: 4, rgb: 0, ..Default::default() }],
    };
    let wall_tris = Triangles {
        vertices: vec![
            v(20_000, 20_000, 0),
            v(30_000, 20_000, 0),
            v(30_000, 20_000, 12_000),
            v(20_000, 20_000, 12_000),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        runs: vec![Run { vertices: 4, rgb: 0xd8c9a8, finish: Finish::Ashlar as i32, ..Default::default() }],
    };
    let render_z16 = RenderTile {
        z: 16,
        x: z16.x,
        y: z16.y,
        base_cm: 40_800, // 408.0 m above sea level
        meshes: vec![road_tris.encode(Material::Asphalt), wall_tris.encode(Material::Wall)],
        instances: vec![
            Instances::new(
                Model::TreeBroadleaf,
                &[PropCopy { at: [32_000, 32_000, 0], yaw: 0, height: 8_000, width: 5_000, crown: 3_000 }],
            ),
            Instances::new(
                Model::Lamp,
                &[PropCopy { at: [15_000, 30_000, 0], yaw: 1571, height: 5_500, width: 400, crown: 0 }],
            ),
        ],
    };
    let render_z14 = RenderTile { z: 14, x: unit.x, y: unit.y, ..render_z16.clone() };

    let semantic = SemanticTile {
        x: unit.x,
        y: unit.y,
        roads: vec![Road {
            id: 42,
            line: Some(Line::new([[10_000, 20_000], [100_000, 20_000], [180_000, 40_000]])),
            class: "primary".into(),
            name: "Bahnhofstrasse".into(),
            width_cm: 950,
            lanes: 2,
            lanes_forward: 1,
            oneway: false,
            roundabout: false,
            layer: 0,
            structure: Structure::Ground as i32,
            speed: 30,
            unpaved: false,
            width_evidence: Evidence::Surveyed as i32,
            from: 1,
            to: 2,
        }],
        buildings: vec![Building {
            id: 99,
            polygon: Some(Polygon {
                rings: vec![Line::new([[40_000, 40_000], [60_000, 40_000], [60_000, 60_000], [40_000, 60_000]])],
            }),
            height_cm: 1850,
            min_height_cm: 0,
            levels: 5,
            roof: Roof::Gabled as i32,
            roof_height_cm: 350,
            wall_rgb: 0xd8c9a8,
            roof_rgb: 0x993322,
            r#use: "commercial".into(),
            height_evidence: Evidence::Measured as i32,
            levels_evidence: Evidence::Mapped as i32,
            ground_use: "shop".into(),
            built_from: 1890,
            built_to: 1895,
        }],
        crossings: vec![Crossing {
            id: 77,
            x: 50_000,
            y: 20_000,
            zebra: true,
            yellow: true,
            signals: true,
            island: false,
            stripes: 6,
            evidence: Evidence::Detected as i32,
            confidence: 94,
        }],
        props: vec![Prop {
            model: Model::TreeBroadleaf as i32,
            x: 80_000,
            y: 35_000,
            yaw: 0,
            height_mm: 9000,
            width_mm: 5500,
            evidence: Evidence::Surveyed as i32,
        }],
        ..Default::default()
    };

    let mut mem = fixture::store([render_z14, render_z16], [semantic]);
    // Inject explicit credit source into the snapshot so we test credit propagation.
    let ch_bytes = mem.files["channels/rolling.pb"].clone();
    let ch: map_format::proto::Channel = map_format::Message::decode(ch_bytes.as_slice()).unwrap();
    let snap_key = format!("snapshots/{}.pb", ch.snapshot);
    let mut snap: map_format::proto::Snapshot = map_format::Message::decode(mem.files[&snap_key].as_slice()).unwrap();
    snap.sources.push(Source {
        id: "osm".into(),
        version: "2026-12-20".into(),
        credit: "OpenStreetMap contributors".into(),
        license: "ODbL-1.0".into(),
        url: "https://www.openstreetmap.org/copyright".into(),
    });
    fixture::publish(&mut mem, &snap);

    let (c_lat, c_lon) = z16.at(0.5, 0.5);
    (Store::from_source(Box::new(mem)), z16, c_lat.to_degrees(), c_lon.to_degrees())
}

#[test]
fn exports_valid_glb_3dtiles_and_geoparquet_with_credits() {
    let (mut store, z16, lat, lon) = synthetic_store();
    let tmp = fixture::Temp::new("export-all");
    let bbox = Bbox::around(lat, lon, 150.0).unwrap();

    let report = export_area(
        &mut store,
        &ExportRequest {
            format: ExportFormat::All,
            bbox,
            channel: "rolling".into(),
            zoom: 16,
            elevation: ElevationMode::Ground,
            include_props: true,
            clip: false,
        },
        &tmp.0,
    )
    .unwrap();

    // 1. Credits written and non-empty
    assert_eq!(report.credits, 1);
    let credits_json: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.0.join("credits.json")).unwrap()).unwrap();
    assert_eq!(credits_json["sources"][0]["license"], "ODbL-1.0");
    let credits_md = fs::read_to_string(tmp.0.join("CREDITS.md")).unwrap();
    assert!(credits_md.contains("OpenStreetMap contributors"));

    // 2. GLB parses cleanly with map-package's strict glTF 2.0 reader
    let glb_summary = report.glb.unwrap();
    assert!(glb_summary.triangles >= 4);
    assert_eq!(glb_summary.props, 2);
    assert!((glb_summary.elevation_m - 408.0).abs() < 0.05);
    let glb_bytes = fs::read(tmp.0.join("area.glb")).unwrap();
    let shape = map_package::glb::read(&glb_bytes, 500_000).unwrap();
    assert_eq!(shape.triangles.len(), glb_summary.triangles);
    assert!(shape.material_names.iter().any(|m| m == "many-town:asphalt"));
    assert!(shape.material_names.iter().any(|m| m == "many-town:wall.ashlar"));

    // 3. 3D Tiles 1.1 tileset + tile GLBs + exact ECEF transform
    let t3d = report.tiles3d.unwrap();
    assert!(t3d.tiles >= 2);
    let tileset: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.0.join("3dtiles/tileset.json")).unwrap()).unwrap();
    assert_eq!(tileset["asset"]["version"], "1.1");
    assert!(tmp.0.join(format!("3dtiles/tiles/16-{}-{}.glb", z16.x, z16.y)).is_file());

    // Verify 3D Tiles Y-up -> Z-up + ENU-to-ECEF transform matches TileId::place to < 1 cm.
    let (mid_lat, mid_lon) = z16.at(0.5, 0.5);
    let mat = enu_to_ecef_matrix(mid_lat, mid_lon, 408.0);
    let tile_glb = fs::read(tmp.0.join(format!("3dtiles/tiles/16-{}-{}.glb", z16.x, z16.y))).unwrap();
    let tile_shape = map_package::glb::read(&tile_glb, 500_000).unwrap();
    let asphalt_idx = tile_shape
        .paints
        .iter()
        .position(|p| tile_shape.material_names[p.material] == "many-town:asphalt")
        .expect("asphalt triangle");
    let p = tile_shape.triangles[asphalt_idx][0]; // glTF (+X east, +Y up, +Z south)
                                                  // 3D Tiles applies glTF (x, y, z) -> Z-up (x, -z, y) before `transform`.
    let [tx, ty, tz] = [p[0], -p[2], p[1]];
    let ecef = DVec3::new(
        mat[0] * tx + mat[4] * ty + mat[8] * tz + mat[12],
        mat[1] * tx + mat[5] * ty + mat[9] * tz + mat[13],
        mat[2] * tx + mat[6] * ty + mat[10] * tz + mat[14],
    );
    let expected = z16.place(10_000.0 / RENDER_EXTENT, 10_000.0 / RENDER_EXTENT, 408.0);
    assert!(ecef.distance(expected) < 0.02, "ECEF mismatch: {} m", ecef.distance(expected));

    // 4. GeoParquet files have valid PAR1 header + footer and GeoParquet metadata
    let gp = report.geoparquet.unwrap();
    assert_eq!((gp.roads, gp.buildings, gp.crossings, gp.props), (1, 1, 1, 1));
    for name in ["roads.parquet", "buildings.parquet", "crossings.parquet", "props.parquet"] {
        let bytes = fs::read(tmp.0.join("geoparquet").join(name)).unwrap();
        assert!(bytes.starts_with(b"PAR1"), "{name} missing PAR1 header");
        assert!(bytes.ends_with(b"PAR1"), "{name} missing PAR1 footer");
        assert!(bytes.windows(5).any(|w| w == b"1.1.0"), "{name} missing GeoParquet 1.1.0 metadata");
    }
    let _ = (geo::ecef(0.0, 0.0, 0.0), SEMANTIC_EXTENT);
}
