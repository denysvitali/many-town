use flate2::{write::GzEncoder, Compression};
use map_package::blend::{blend, PackageInput};
use map_package::catalogue;
use map_package::compile::{needed_extracts, plan_world};
use map_package::geo::Plane;
use map_package::towns::{discover, parse_decisions, parse_town, unpack_tar_gz, Pin};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

const AT: [f64; 2] = [47.3750000, 8.5400000];

fn make_glb(quads: &[([[f32; 3]; 4], &str)]) -> Vec<u8> {
    let mut bin = Vec::new();
    let mut primitives = Vec::new();
    let mut materials = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();

    for (quad, mat_name) in quads {
        let pos_off = bin.len();
        for p in quad {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let pos_len = bin.len() - pos_off;
        let idx_off = bin.len();
        for i in [0u16, 1, 2, 0, 2, 3] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let idx_len = bin.len() - idx_off;
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }

        let mat_idx = materials.len();
        materials.push(json!({
            "name": mat_name,
            "pbrMetallicRoughness": { "baseColorFactor": [0.5, 0.3, 0.2, 1.0] }
        }));
        let bv_pos = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": pos_off, "byteLength": pos_len }));
        let bv_idx = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": idx_off, "byteLength": idx_len }));
        let acc_pos = accessors.len();
        accessors.push(json!({ "bufferView": bv_pos, "componentType": 5126, "count": 4, "type": "VEC3" }));
        let acc_idx = accessors.len();
        accessors.push(json!({ "bufferView": bv_idx, "componentType": 5123, "count": 6, "type": "SCALAR" }));
        primitives.push(json!({ "attributes": { "POSITION": acc_pos }, "indices": acc_idx, "material": mat_idx }));
    }

    let doc = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": primitives }],
        "materials": materials,
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": buffer_views,
        "accessors": accessors,
    });
    let mut jbytes = doc.to_string().into_bytes();
    jbytes.resize(jbytes.len().next_multiple_of(4), b' ');
    let mut out = b"glTF\x02\0\0\0".to_vec();
    out.extend_from_slice(&(28 + jbytes.len() as u32 + bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&(jbytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&jbytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

#[test]
fn only_the_top_of_a_deck_is_walkable() {
    let dir = tempfile::tempdir().unwrap();
    let top = [[-1., 1., 1.], [1., 1., 1.], [1., 1.5, -1.], [-1., 1.5, -1.]];
    let mut bottom = top.map(|[x, y, z]| [x, y - 0.2, z]);
    bottom.reverse();
    let model = make_glb(&[(top, "paving.deck"), (bottom, "paving.deck")]);
    fs::write(dir.path().join("deck.glb"), model).unwrap();
    let obj = map_package::compile::glb_to_obj(dir.path(), "deck.glb", 0.0).unwrap();
    assert!(obj.contains("usemtl paving_") && obj.contains("usemtl stone_"), "{obj}");
}

#[test]
fn fountain_spray_and_the_pool_below_use_different_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let pool = [[-1., 0., 1.], [1., 0., 1.], [1., 0., -1.], [-1., 0., -1.]];
    // The returning jet has an underside facing down towards the pool.
    let spray = [[0., 2., 0.], [0., 1., -1.], [1., 1., -1.], [1., 2., 0.]];
    for material in ["water.aerated", "water.spray", "water.foam", "water.stream", "water.cascade_93cce6"] {
        let model = make_glb(&[(pool, "water.51accd"), (spray, material)]);
        fs::write(dir.path().join("fountain.glb"), model).unwrap();
        let obj = map_package::compile::glb_to_obj(dir.path(), "fountain.glb", 0.0).unwrap();
        assert!(obj.contains("usemtl cascade_"), "{material}: {obj}");
        assert!(obj.contains("usemtl water_"), "{material}: {obj}");
        assert_eq!(obj.lines().filter(|l| l.starts_with("f ")).count(), 4);
    }
}

/// Asymmetric L-shaped roof + base at height `h`, optionally mirrored on X.
fn l_shape_glb(h: f32, mirror_x: bool) -> Vec<u8> {
    let sx = if mirror_x { -1.0 } else { 1.0 };
    // Horizontal bar: x in [-15, 15], north in [-10, 0] -> glTF z = -north in [0, 10]
    // Vertical leg on west side: x in [-15, -3], north in [0, 14] -> glTF z in [-14, 0]
    let bar = [[-15.0 * sx, h, 10.0], [15.0 * sx, h, 10.0], [15.0 * sx, h, 0.0], [-15.0 * sx, h, 0.0]];
    let leg = [[-15.0 * sx, h, 0.0], [-3.0 * sx, h, 0.0], [-3.0 * sx, h, -14.0], [-15.0 * sx, h, -14.0]];
    let ground_anchor = [[-1.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 0.0, -1.0], [-1.0, 0.0, -1.0]];
    make_glb(&[(bar, "roof-tiles"), (leg, "roof-tiles"), (ground_anchor, "stone.ashlar")])
}

fn l_shape_outline(plane: &Plane) -> Value {
    let pts = [[-15.0, -10.0], [15.0, -10.0], [15.0, 0.0], [-3.0, 0.0], [-3.0, 14.0], [-15.0, 14.0]];
    json!(pts.map(|[e, n]| plane.degrees(e, n)))
}

fn rect_glb(w: f32, d: f32, h: f32) -> Vec<u8> {
    let roof = [[-w / 2.0, h, d / 2.0], [w / 2.0, h, d / 2.0], [w / 2.0, h, -d / 2.0], [-w / 2.0, h, -d / 2.0]];
    let foot = [[-0.5, 0.0, 0.5], [0.5, 0.0, 0.5], [0.5, 0.0, -0.5], [-0.5, 0.0, -0.5]];
    make_glb(&[(roof, "membrane"), (foot, "brick")])
}

fn rect_outline(plane: &Plane, cx: f64, cy: f64, w: f64, d: f64) -> Value {
    let pts = [
        [cx - w / 2.0, cy - d / 2.0],
        [cx + w / 2.0, cy - d / 2.0],
        [cx + w / 2.0, cy + d / 2.0],
        [cx - w / 2.0, cy + d / 2.0],
    ];
    json!(pts.map(|[e, n]| plane.degrees(e, n)))
}

fn write_pkg(root: &Path, name: &str, credit: &str, features: &[Value], models: &[(&str, Vec<u8>)]) -> PackageInput {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    let manifest = json!({
        "format": 1,
        "project": { "name": name, "url": format!("https://example.org/{name}"), "credit": credit },
        "confirmed": { "by": credit, "date": "2026-12-29", "own_work": true, "licence": "CC0-1.0" },
        "sources": [
            { "id": "me", "name": "Own model", "own": true, "licence": "CC0-1.0" },
            { "id": "osm", "name": "OpenStreetMap", "url": "https://www.openstreetmap.org/copyright", "licence": "ODbL-1.0" },
            { "id": "scan", "name": "City LiDAR 2025", "url": "https://example.org/scan", "licence": "CC0-1.0" }
        ]
    });
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let lines: Vec<String> = features.iter().map(Value::to_string).collect();
    fs::write(dir.join("features.jsonl"), lines.join("\n") + "\n").unwrap();
    for (rel, bytes) in models {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
    PackageInput { id: name.to_owned(), folder: dir, ours: true }
}

#[test]
fn committed_towns_directory_is_valid() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let towns = discover(&repo_root).expect("all towns/**/*.toml must be valid");
    assert!(!towns.is_empty(), "expected at least towns/ch.toml");
    assert!(parse_town(
        "bad",
        "repository = \"https://evil.example/a/b\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\""
    )
    .is_err());
    assert!(parse_town(
        "bad",
        "repository = \"https://github.com/a/b/\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\""
    )
    .is_err());
    assert!(parse_town("bad", "repository = \"https://github.com/a/b\"\ncommit = \"main\"").is_err());
}

#[test]
fn published_zurich_covers_uetliberg_and_maagplatz_without_cutting_the_altstetten_bridge() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let regions = map_package::regions::read(&root.join("regions")).unwrap();
    let zurich = regions.iter().find(|r| r.id == "ch-zurich").unwrap();
    assert!(zurich.holds([47.35137291, 8.49023737])); // Fernsehturm Uetliberg
    assert!(zurich.holds([47.38688343, 8.51682236])); // Maag Halle
    assert!(!zurich.overlaps([8578, 5736, 8578, 5736]));
}

#[test]
fn only_our_own_packages_may_follow_a_branch() {
    let town = |repo: &str, rest: &str| parse_town("t", &format!("repository = \"https://github.com/{repo}\"\n{rest}"));
    let ours = "denysvitali/many-town-ch";
    assert_eq!(town(ours, "branch = \"main\"").unwrap().pin, Pin::Branch("main".into()));
    // Anyone else could change what is shown after the review.
    assert!(town("a/b", "branch = \"main\"").is_err());
    assert!(town("denysvitali-x/b", "branch = \"main\"").is_err());
    for bad in ["--upload-pack=x", "a b", "../x", "a//b", "", "refs/*", "$(id)"] {
        assert!(town(ours, &format!("branch = \"{bad}\"")).is_err(), "{bad}");
    }
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert!(town(ours, &format!("branch = \"main\"\ncommit = \"{sha}\"")).is_err());
    assert!(town(ours, "").is_err());
}

fn tar_header(name: &str, size: usize, typeflag: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    let nb = name.as_bytes();
    h[..nb.len().min(100)].copy_from_slice(&nb[..nb.len().min(100)]);
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    let sz = format!("{size:011o}");
    h[124..135].copy_from_slice(sz.as_bytes());
    h[136..147].copy_from_slice(b"00000000000");
    h[148..156].fill(b' ');
    h[156] = typeflag;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    let chk = format!("{sum:06o}\0 ");
    h[148..156].copy_from_slice(chk.as_bytes());
    h
}

fn append_tar_entry(tar: &mut Vec<u8>, path: &str, data: &[u8], typeflag: u8) {
    if path.len() > 99 {
        let rec_body = format!("path={path}\n");
        let mut total_len = rec_body.len() + 3;
        while format!("{total_len} {rec_body}").len() != total_len {
            total_len = format!("{total_len} {rec_body}").len();
        }
        let pax = format!("{total_len} {rec_body}");
        tar.extend_from_slice(&tar_header("PaxHeaders.0/entry", pax.len(), b'x'));
        tar.extend_from_slice(pax.as_bytes());
        tar.resize(tar.len().next_multiple_of(512), 0);
        tar.extend_from_slice(&tar_header("truncated", data.len(), typeflag));
    } else {
        tar.extend_from_slice(&tar_header(path, data.len(), typeflag));
    }
    tar.extend_from_slice(data);
    tar.resize(tar.len().next_multiple_of(512), 0);
}

#[test]
fn unpacker_handles_pax_long_paths_ignores_extras_and_rejects_symlinks() {
    let mut tar = Vec::new();
    let prefix = "many-town-ch-6173f12ac9aa53d2640c57f424359edce22a466c";
    append_tar_entry(&mut tar, &format!("{prefix}/manifest.json"), b"{}", b'0');
    append_tar_entry(&mut tar, &format!("{prefix}/features.jsonl"), b"", b'0');
    append_tar_entry(&mut tar, &format!("{prefix}/README.md"), b"ignored", b'0');
    append_tar_entry(&mut tar, &format!("{prefix}/.env"), b"SECRET=1", b'0');
    let long_glb = format!("{prefix}/models/ch/zh/zurich/letzigraben-entry-south.glb");
    assert!(long_glb.len() > 100);
    append_tar_entry(&mut tar, &long_glb, b"glTF", b'0');
    tar.resize(tar.len() + 1024, 0);

    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&tar).unwrap();
    let bytes = gz.finish().unwrap();

    let out = tempfile::tempdir().unwrap();
    let count = unpack_tar_gz(&bytes, out.path()).unwrap();
    assert_eq!(count, 3);
    assert!(out.path().join("manifest.json").is_file());
    assert!(out.path().join("models/ch/zh/zurich/letzigraben-entry-south.glb").is_file());
    assert!(!out.path().join("README.md").exists());
    assert!(!out.path().join(".env").exists());

    // Symlink at a package path must fail
    let mut bad_tar = Vec::new();
    append_tar_entry(&mut bad_tar, &format!("{prefix}/manifest.json"), b"", b'2');
    bad_tar.resize(bad_tar.len() + 1024, 0);
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&bad_tar).unwrap();
    let bad_out = tempfile::tempdir().unwrap();
    assert!(unpack_tar_gz(&gz.finish().unwrap(), bad_out.path()).is_err());
}

#[test]
fn synthetic_town_blends_five_authors_splits_decisions_and_shuffled_orders() {
    let tmp = tempfile::tempdir().unwrap();
    let plane = Plane::new(AT[0], AT[1]);
    let outline = l_shape_outline(&plane);

    // 1. Good author: accurate L-shape, 18 m tall, + measured 18 m scan claim
    let pkg_good = write_pkg(
        tmp.path(),
        "author-good",
        "Ada Good",
        &[json!({
            "id": "ch/zh/zurich/church", "kind": "building", "at": AT,
            "outline": outline, "outline_source": "osm", "same": ["osm:way/1"],
            "claims": [{ "property": "height", "value": 18.0, "evidence": "measured", "source": "scan", "observed": "2025" }],
            "model": {
                "file": "models/church.glb", "at": AT, "heading": 0, "base": "ground",
                "licence": "CC0-1.0", "evidence": "observed", "source": "me", "observed": "2026-01"
            }
        })],
        &[("models/church.glb", l_shape_glb(18.0, false))],
    );

    // 2. Shifted author: 5 m east of the true building (with its own shifted outline so check passes)
    let shifted_at = plane.degrees(5.0, 0.0);
    let shifted_plane = Plane::new(shifted_at[0], shifted_at[1]);
    let pkg_shifted = write_pkg(
        tmp.path(),
        "author-shifted",
        "Bob Shifted",
        &[json!({
            "id": "ch/zh/zurich/church", "kind": "building", "at": shifted_at,
            "outline": l_shape_outline(&shifted_plane), "outline_source": "me", "same": ["osm:way/1"],
            "model": {
                "file": "models/church.glb", "at": shifted_at, "heading": 0, "base": "ground",
                "licence": "CC0-1.0", "evidence": "observed", "source": "me", "observed": "2026-01"
            }
        })],
        &[("models/church.glb", l_shape_glb(18.0, false))],
    );

    // 3. Mirrored author: mirrored L-shape (with its own mirrored outline so package check passes)
    let mirrored_pts = [[-15.0, -10.0], [15.0, -10.0], [15.0, 14.0], [3.0, 14.0], [3.0, 0.0], [-15.0, 0.0]];
    let pkg_mirrored = write_pkg(
        tmp.path(),
        "author-mirrored",
        "Carl Mirrored",
        &[json!({
            "id": "ch/zh/zurich/church", "kind": "building", "at": AT,
            "outline": json!(mirrored_pts.map(|[e, n]| plane.degrees(e, n))), "outline_source": "me", "same": ["osm:way/1"],
            "model": {
                "file": "models/church.glb", "at": AT, "heading": 0, "base": "ground",
                "licence": "CC0-1.0", "evidence": "observed", "source": "me", "observed": "2026-01"
            }
        })],
        &[("models/church.glb", l_shape_glb(18.0, true))],
    );

    // 4. Wrong-height author: 36 m tall instead of measured 18 m, Plus a merged 2-part hall
    let hall_at = plane.degrees(80.0, 0.0);
    let hall_plane = Plane::new(hall_at[0], hall_at[1]);
    let pkg_wrong_h = write_pkg(
        tmp.path(),
        "author-wrong-height",
        "Dana Tall",
        &[
            json!({
                "id": "ch/zh/zurich/church", "kind": "building", "at": AT,
                "outline": outline, "outline_source": "osm", "same": ["osm:way/1"],
                "model": {
                    "file": "models/church.glb", "at": AT, "heading": 0, "base": "ground",
                    "licence": "CC0-1.0", "evidence": "observed", "source": "me", "observed": "2026-01"
                }
            }),
            json!({
                "id": "ch/zh/zurich/market-merged", "kind": "building", "at": hall_at,
                "outline": rect_outline(&hall_plane, 0.0, 0.0, 40.0, 16.0), "outline_source": "osm",
                "same": ["osm:way/100", "osm:way/101"],
                "model": {
                    "file": "models/merged.glb", "at": hall_at, "heading": 0, "base": "ground",
                    "licence": "CC0-1.0", "evidence": "inferred", "source": "me", "observed": "2025"
                }
            }),
        ],
        &[("models/church.glb", l_shape_glb(36.0, false)), ("models/merged.glb", rect_glb(40.0, 16.0, 10.0))],
    );

    // Split building author: models way/100 and way/101 separately with stronger `observed` evidence
    let west_at = hall_plane.degrees(-10.0, 0.0);
    let east_at = hall_plane.degrees(10.0, 0.0);
    let pkg_split = write_pkg(
        tmp.path(),
        "author-split",
        "Eve Split",
        &[
            json!({
                "id": "ch/zh/zurich/market-west", "kind": "building", "at": west_at,
                "outline": rect_outline(&hall_plane, -10.0, 0.0, 20.0, 16.0), "outline_source": "osm",
                "same": ["osm:way/100"],
                "model": {
                    "file": "models/west.glb", "at": west_at, "heading": 0, "base": "ground",
                    "licence": "CC0-1.0", "evidence": "observed", "source": "me", "observed": "2026"
                }
            }),
            json!({
                "id": "ch/zh/zurich/market-east", "kind": "building", "at": east_at,
                "outline": rect_outline(&hall_plane, 10.0, 0.0, 20.0, 16.0), "outline_source": "osm",
                "same": ["osm:way/101"],
                "model": {
                    "file": "models/east.glb", "at": east_at, "heading": 0, "base": "ground",
                    "licence": "CC0-1.0", "evidence": "observed", "source": "me", "observed": "2026"
                }
            }),
        ],
        &[("models/west.glb", rect_glb(20.0, 16.0, 10.0)), ("models/east.glb", rect_glb(20.0, 16.0, 10.0))],
    );

    // A) Standing competition across 4 church authors + split market, tested across shuffled orders!
    let orders = [
        vec![pkg_good.clone(), pkg_shifted.clone(), pkg_mirrored.clone(), pkg_wrong_h.clone(), pkg_split.clone()],
        vec![pkg_split.clone(), pkg_wrong_h.clone(), pkg_mirrored.clone(), pkg_shifted.clone(), pkg_good.clone()],
        vec![pkg_mirrored.clone(), pkg_good.clone(), pkg_split.clone(), pkg_shifted.clone(), pkg_wrong_h.clone()],
    ];
    let baseline = blend(&orders[0], &BTreeMap::new()).unwrap();
    for order in &orders[1..] {
        let again = blend(order, &BTreeMap::new()).unwrap();
        assert_eq!(baseline, again, "shuffled package order must produce identical BlendResult");
    }

    let church = baseline.features.iter().find(|f| f.same.contains(&"osm:way/1".to_owned())).unwrap();
    assert!(!church.gone);
    assert_eq!(church.model.as_ref().unwrap().package, "author-good");
    assert_eq!(church.alternatives.len(), 3);
    assert_eq!(baseline.ambiguous.len(), 1, "split vs merged market must be reported as ambiguous");
    assert_eq!(
        baseline.features.iter().filter(|f| f.id.contains("market-")).count(),
        2,
        "split wings won cleanly without duplicate merged model"
    );

    // B) Human decision override (`decisions.toml`) picks `author-shifted`
    let decisions = parse_decisions("\"osm:way/1\" = \"author-shifted\"\n").unwrap();
    let overruled = blend(&orders[1], &decisions).unwrap();
    let overruled_church = overruled.features.iter().find(|f| f.same.contains(&"osm:way/1".to_owned())).unwrap();
    assert_eq!(overruled_church.model.as_ref().unwrap().package, "author-shifted");

    // C) 5th author reports newer demolition (`gone: true` in 2026-11) -> building is demolished!
    let pkg_demolished = write_pkg(
        tmp.path(),
        "author-demolished",
        "Frank Inspector",
        &[json!({
            "id": "ch/zh/zurich/church", "kind": "building", "at": AT,
            "outline": outline, "outline_source": "osm", "same": ["osm:way/1"],
            "claims": [{ "property": "gone", "value": true, "evidence": "observed", "source": "me", "observed": "2026-11" }]
        })],
        &[],
    );
    let mut all_five = orders[2].clone();
    all_five.push(pkg_demolished);
    let after_demo = blend(&all_five, &BTreeMap::new()).unwrap();
    let demo_church = after_demo.features.iter().find(|f| f.same.contains(&"osm:way/1".to_owned())).unwrap();
    assert!(demo_church.gone);
    assert!(demo_church.model.is_none());
    assert_eq!(demo_church.alternatives.len(), 4);

    // D) Plan world regions, landmark OBJs, catalog.textproto, and overlay PBF!
    let geofabrik = json!({
        "type": "FeatureCollection",
        "features": [{
            "type": "Feature",
            "properties": {
                "id": "switzerland",
                "name": "Switzerland",
                "iso3166-1:alpha2": ["CH"],
                "urls": { "pbf": "https://download.geofabrik.de/europe/switzerland-latest.osm.pbf" }
            },
            "geometry": {
                "type": "Polygon",
                "coordinates": [[[5.9, 45.8], [10.6, 45.8], [10.6, 47.9], [5.9, 47.9], [5.9, 45.8]]]
            }
        }]
    });
    let md5s = BTreeMap::from([(
        "https://download.geofabrik.de/europe/switzerland-latest.osm.pbf".to_owned(),
        "0123456789abcdef0123456789abcdef".to_owned(),
    )]);
    let plan_dir = tmp.path().join("world-plan");
    let plan = plan_world(&baseline, &geofabrik, &md5s, &BTreeMap::new(), &[], &BTreeMap::new(), &plan_dir).unwrap();
    assert_eq!(plan.regions.len(), 1);
    assert_eq!(plan.regions[0].id, "ch-zh");
    assert_eq!(plan.landmarks, 3);
    assert!(plan_dir.join("regions/ch/zh.toml").is_file());
    assert!(plan_dir.join("assets/landmarks/catalog.textproto").is_file());
    assert!(plan_dir.join("osm/overlay-ch-zh.osm.pbf").is_file());
}

const SWITZERLAND: &str = "https://download.geofabrik.de/europe/switzerland-latest.osm.pbf";

/// The index of extracts, with one that is large enough for the tests.
fn geofabrik() -> Value {
    json!({ "type": "FeatureCollection", "features": [{
        "type": "Feature",
        "properties": { "id": "switzerland", "name": "Switzerland", "iso3166-1:alpha2": ["CH"], "urls": { "pbf": SWITZERLAND } },
        "geometry": { "type": "Polygon", "coordinates": [[[5.9, 45.8], [10.6, 45.8], [10.6, 47.9], [5.9, 47.9], [5.9, 45.8]]] }
    }] })
}

#[test]
fn standing_and_package_regions_share_one_indexed_extract() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("regions/ch");
    fs::create_dir_all(&dir).unwrap();
    let pinned = SWITZERLAND.replace("-latest", "-261226");
    fs::write(
        dir.join("bern.toml"),
        format!("id = \"ch-bern\"\npublish = true\nbbox = [7.4, 46.9, 7.5, 47.0]\n[[osm]]\nurl = \"{pinned}\"\n"),
    )
    .unwrap();
    let standing = map_package::regions::read(&tmp.path().join("regions")).unwrap();
    let feature = json!({
        "id": "ch/zh/zurich/hall", "kind": "building", "at": AT,
        "outline": rect_outline(&Plane::new(AT[0], AT[1]), 0.0, 0.0, 20.0, 10.0), "outline_source": "osm",
        "model": {
            "file": "models/hall.glb", "at": AT, "heading": 0, "base": "ground",
            "licence": "CC0-1.0", "evidence": "inferred", "source": "me"
        }
    });
    let pkg = write_pkg(tmp.path(), "ch", "Ada", &[feature], &[("models/hall.glb", rect_glb(20.0, 10.0, 7.0))]);
    let blended = blend(&[pkg], &BTreeMap::new()).unwrap();
    let mut index = geofabrik();
    let url = "https://download.geofabrik.de/europe/switzerland/switzerland-latest.osm.pbf";
    index["features"][0]["properties"]["urls"]["pbf"] = json!(url);
    assert_eq!(needed_extracts(&blended, &index, &standing).unwrap(), [url]);
    let md5s = BTreeMap::from([(url.to_owned(), "0".repeat(32))]);
    let out = tmp.path().join("plan");
    let plan = plan_world(&blended, &index, &md5s, &BTreeMap::new(), &standing, &BTreeMap::new(), &out).unwrap();
    assert_eq!(plan.regions.len(), 2);
    assert_eq!(plan.extracts.len(), 1);
    for name in ["bern", "zh"] {
        let file = fs::read_to_string(out.join(format!("regions/ch/{name}.toml"))).unwrap();
        assert!(file.contains(url), "{file}");
    }

    // Different directories can also name genuinely different extracts (e.g. the two Georgias).
    index["features"][0]["properties"]["urls"]["pbf"] = json!(url.replace("europe", "other"));
    assert!(needed_extracts(&blended, &index, &standing).unwrap_err().contains("switzerland-latest.osm.pbf"));
}

/// A bridge names the tracks it carries. The map builder must not look for a building there.
#[test]
fn a_bridge_gets_a_footprint_of_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let feature = json!({
        "id": "ch/zh/zurich/bridge", "kind": "bridge", "at": AT, "same": ["osm:way/77"],
        "outline": rect_outline(&Plane::new(AT[0], AT[1]), 0.0, 0.0, 10.0, 40.0), "outline_source": "scan",
        "model": {
            "file": "models/bridge.glb", "at": AT, "heading": 0, "base": { "height": 414.0, "datum": "LN02" },
            "licence": "CC0-1.0", "evidence": "inferred", "source": "me", "observed": "2024"
        }
    });
    let pkg = write_pkg(tmp.path(), "rail", "Ada", &[feature], &[("models/bridge.glb", rect_glb(10.0, 40.0, 7.0))]);
    let blended = blend(&[pkg], &BTreeMap::new()).unwrap();
    let geofabrik = geofabrik();
    let out = tmp.path().join("plan");
    let md5s = BTreeMap::from([(SWITZERLAND.to_owned(), "0".repeat(32))]);
    let with_bounds = |bounds: &str| {
        let decisions = BTreeMap::from([("bbox:ch-zh".to_owned(), bounds.to_owned())]);
        plan_world(&blended, &geofabrik, &md5s, &decisions, &[], &BTreeMap::new(), &out)
    };
    // Bounds of our own replace the planned 3 × 3 tiles, but may not lose anything.
    assert_eq!(with_bounds("8.53, 47.37, 8.55, 47.38").unwrap().regions[0].units, 2);
    assert!(with_bounds("8.60, 47.37, 8.61, 47.38").unwrap_err().contains("leaves out \"ch/zh/zurich/bridge\""));
    assert!(with_bounds("47.37, 8.53, 47.38").is_err());
    let plan = plan_world(&blended, &geofabrik, &md5s, &BTreeMap::new(), &[], &BTreeMap::new(), &out).unwrap();
    assert_eq!(plan.regions[0].units, 9);
    // One way for its footprint, and one that takes the place of the tracks.
    assert_eq!((plan.landmarks, plan.overlays), (1, 2));
    let catalog = fs::read_to_string(out.join("assets/landmarks/catalog.textproto")).unwrap();
    assert!(catalog.contains("way: [9000000000000]"), "{catalog}");
    assert!(!catalog.contains("way: [77]"), "{catalog}");
}

#[test]
fn a_ground_model_keeps_its_relation_and_a_freestanding_model_needs_no_fake_walls() {
    let tmp = tempfile::tempdir().unwrap();
    let plane = Plane::new(AT[0], AT[1]);
    let fountain = plane.degrees(90., 0.);
    let model = |file: &str, at: [f64; 2]| {
        json!({
            "file": file, "at": at, "heading": 0, "base": "ground",
            "licence": "CC0-1.0", "evidence": "inferred", "source": "me", "observed": "2024"
        })
    };
    let features = [
        json!({
            "id": "tower", "kind": "building", "at": AT, "same": ["osm:relation/12"],
            "outline": rect_outline(&plane, 0., 0., 20., 40.), "outline_source": "osm",
            "model": model("models/tower.glb", AT)
        }),
        json!({
            "id": "jet", "kind": "other", "at": fountain, "same": ["osm:node/42"],
            "model": model("models/jet.glb", fountain)
        }),
    ];
    let models = [("models/tower.glb", rect_glb(20., 40., 30.)), ("models/jet.glb", rect_glb(20., 10., 40.))];
    let pkg = write_pkg(tmp.path(), "lake", "Ada", &features, &models);
    let blended = blend(&[pkg], &BTreeMap::new()).unwrap();
    let out = tmp.path().join("plan");
    let md5s = BTreeMap::from([(SWITZERLAND.to_owned(), "0".repeat(32))]);
    let plan = plan_world(&blended, &geofabrik(), &md5s, &BTreeMap::new(), &[], &BTreeMap::new(), &out).unwrap();
    let catalog = fs::read_to_string(out.join("assets/landmarks/catalog.textproto")).unwrap();
    assert_eq!((plan.landmarks, plan.overlays), (2, 0));
    assert!(catalog.contains("relation: [12]") && !catalog.contains("way:"), "{catalog}");
    assert_eq!(catalog.matches("footprint { xy:").count(), 1);
    assert_eq!(catalog.matches("freestanding: true").count(), 1);
}

/// OSM has a church as an outline and parts, which hide it. The map builder shows only some of
/// them as buildings, and would leave out a model that names the others.
#[test]
fn a_building_in_several_ways_gets_one_footprint() {
    let tmp = tempfile::tempdir().unwrap();
    let feature = |id: &str, same: Value| {
        json!({
            "id": id, "kind": "building", "at": AT, "same": same,
            "outline": rect_outline(&Plane::new(AT[0], AT[1]), 0.0, 0.0, 20.0, 40.0), "outline_source": "osm",
            "model": {
                "file": "models/church.glb", "at": AT, "heading": 0, "base": { "height": 414.0, "datum": "LN02" },
                "licence": "CC0-1.0", "evidence": "inferred", "source": "me", "observed": "2024"
            }
        })
    };
    let catalog = |name: &str, same: Value| {
        let models = [("models/church.glb", rect_glb(20.0, 40.0, 30.0))];
        let pkg = write_pkg(tmp.path(), name, "Ada", &[feature("church", same)], &models);
        let out = tmp.path().join(format!("{name}-plan"));
        let blended = blend(&[pkg], &BTreeMap::new()).unwrap();
        let md5s = BTreeMap::from([(SWITZERLAND.to_owned(), "0".repeat(32))]);
        let plan = plan_world(&blended, &geofabrik(), &md5s, &BTreeMap::new(), &[], &BTreeMap::new(), &out).unwrap();
        (plan.overlays, fs::read_to_string(out.join("assets/landmarks/catalog.textproto")).unwrap())
    };
    // The outline and the tower make way for one footprint.
    let (overlays, text) = catalog("parts", json!(["osm:way/77", "osm:way/78"]));
    assert_eq!(overlays, 3);
    assert!(text.contains("way: [9000000000000]") && !text.contains("77"), "{text}");
    // A single way stays, and so does what a relation holds together.
    let (overlays, text) = catalog("whole", json!(["osm:way/77"]));
    assert!(overlays == 0 && text.contains("way: [77]"), "{text}");
    let (overlays, text) = catalog("relation", json!(["osm:relation/5", "osm:way/77", "osm:way/78"]));
    assert!(overlays == 0 && text.contains("relation: [5] way: [77, 78]"), "{text}");
}

#[test]
fn the_catalogue_names_each_object_and_where_to_see_it() {
    let tmp = tempfile::tempdir().unwrap();
    let plane = Plane::new(AT[0], AT[1]);
    let feature = |id: &str, file: &str, cx: f64, base: Value| {
        let at = plane.degrees(cx, 0.0);
        json!({
            "id": id, "kind": "building", "at": at, "outline": rect_outline(&plane, cx, 0.0, 20.0, 10.0), "outline_source": "osm",
            "model": { "file": file, "at": at, "heading": 0, "base": base, "licence": "CC0-1.0", "evidence": "inferred", "source": "me" },
        })
    };
    let files = ["models/ch/zh/zurich/town-hall.glb", "models/ch/ti/lugano/town-hall.glb"];
    let features = [
        feature("a", files[0], 0.0, json!({ "height": 410.0, "datum": "LN02" })),
        feature("b/../b", files[1], 60.0, json!("ground")),
    ];
    let models = files.map(|f| (f, rect_glb(20.0, 10.0, 12.0)));
    let pkg = write_pkg(tmp.path(), "ch", "Ann", &features, &models);
    let blended = blend(&[pkg], &BTreeMap::new()).unwrap();

    let out = tmp.path().join("out");
    assert!(catalogue::write(&blended, &BTreeMap::new(), &out).is_err(), "nobody knows where the package came from");
    let towns = json!([{ "id": "ch", "repository": "https://github.com/ann/town", "commit": "abc" }]);
    assert_eq!(catalogue::write(&blended, &catalogue::origins(&towns).unwrap(), &out).unwrap(), 2);

    let list: Value = serde_json::from_slice(&fs::read(out.join("objects.json")).unwrap()).unwrap();
    let ids: Vec<_> = [0, 1].map(|i| list[i]["id"].as_str().unwrap()).into();
    assert_eq!(ids, ["a", "b/../b"], "the ids of the features, whatever they are");
    assert_eq!([&list[0]["picture"], &list[1]["picture"]], ["town-hall", "town-hall-2"]);
    let first = list.as_array().unwrap().iter().find(|o| o["place"] == "zurich").unwrap();
    assert_eq!(first["name"], "Town hall");
    assert_eq!(first["size"], json!([20.0, 10.0, 12.0]));
    assert_eq!(first["model"], "https://raw.githubusercontent.com/ann/town/abc/models/ch/zh/zurich/town-hall.glb");
    let png = fs::read(out.join("objects/town-hall.png")).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    assert_eq!((info.width, info.height, info.color_type), (480, 320, png::ColorType::Rgba));
    let alpha = |a| data.chunks_exact(4).any(|px| px[3] == a);
    assert!(alpha(0) && alpha(255) && alpha(127), "transparent background, solid roof and smooth edges");
    for object in list.as_array().unwrap() {
        assert!(out.join(format!("objects/{}.png", object["picture"].as_str().unwrap())).is_file());
        // South-east of it, looking down at it. The one without a height stands on its neighbour's.
        let link: Vec<f64> =
            object["link"].as_str().unwrap()[1..].split(',').map(|n| n.parse().unwrap()).collect::<Vec<_>>();
        let [e, n] =
            Plane::new(object["at"][0].as_f64().unwrap(), object["at"][1].as_f64().unwrap()).metres(link[0], link[1]);
        assert!(e > 10.0 && n < -10.0 && link[2] > 422.0 && link[2] < 460.0, "{link:?}");
        assert_eq!(link[3..], [326.0, -26.0]);
    }
}

#[test]
fn auto_cluster_halo_carves_around_standing_region() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("regions/ch");
    fs::create_dir_all(&dir).unwrap();
    // Place a standing region covering one z14 tile just west of `AT`.
    let [ax, ay] = map_package::geo::unit(AT[0], AT[1]);
    fs::write(
        dir.join("city.toml"),
        format!(
            "id = \"ch-city\"\nname = \"City\"\ncountry = \"CH\"\npublish = true\n\
             start = [{}, {}, 60.0]\ncolumns = [[{}, {}, {}]]\n[[osm]]\nurl = \"{SWITZERLAND}\"\n",
            AT[0],
            AT[1] - 0.02,
            ax - 1,
            ay,
            ay
        ),
    )
    .unwrap();
    let standing = map_package::regions::read(&tmp.path().join("regions")).unwrap();

    // A motorway landmark 1 tile east of `ch-city`: its ±1 halo touches `(ax - 1, ay)`.
    let feature = json!({
        "id": "ch/motorways/autogrill", "kind": "building", "at": AT,
        "outline": rect_outline(&Plane::new(AT[0], AT[1]), 0.0, 0.0, 20.0, 10.0), "outline_source": "osm",
        "model": {
            "file": "models/autogrill.glb", "at": AT, "heading": 0, "base": "ground",
            "licence": "CC0-1.0", "evidence": "inferred", "source": "me"
        }
    });
    let pkg = write_pkg(tmp.path(), "ch", "Ada", &[feature], &[("models/autogrill.glb", rect_glb(20.0, 10.0, 7.0))]);
    let blended = blend(&[pkg], &BTreeMap::new()).unwrap();
    let index = geofabrik();
    let md5s = BTreeMap::from([(SWITZERLAND.to_owned(), "0".repeat(32))]);
    let out = tmp.path().join("plan");

    let plan = plan_world(&blended, &index, &md5s, &BTreeMap::new(), &standing, &BTreeMap::new(), &out).unwrap();
    let motorway = plan.regions.iter().find(|r| r.id == "ch-switzerland").unwrap();
    // 3×3 halo minus the 1 standing tile = 8 carved units, emitted as columns.
    assert_eq!(motorway.units, 8);
    assert_eq!(motorway.parts, 1);
    let toml = fs::read_to_string(out.join("regions/ch/switzerland.toml")).unwrap();
    assert!(toml.contains("columns = ["), "{toml}");
    assert!(!toml.contains("bbox = ["), "{toml}");

    // An explicit bbox in decisions.toml that overlaps a standing region is still refused.
    let bad = BTreeMap::from([("bbox:ch-switzerland".to_owned(), "8.50, 47.36, 8.56, 47.39".to_owned())]);
    assert!(plan_world(&blended, &index, &md5s, &bad, &standing, &BTreeMap::new(), &out)
        .unwrap_err()
        .contains("shares tiles with ch-city"));
}

#[test]
fn thematic_maps_merge_by_features_across_shared_tiles_and_standing_cities() {
    let tmp = tempfile::tempdir().unwrap();
    let it_nw = "https://download.geofabrik.de/europe/italy/nord-ovest-latest.osm.pbf";
    let it_centro = "https://download.geofabrik.de/europe/italy/centro-latest.osm.pbf";
    let index = json!({
        "type": "FeatureCollection",
        "features": [
            {
                "type": "Feature",
                "properties": { "id": "italy/nord-ovest", "name": "Nord Ovest", "iso3166-1:alpha2": ["IT"], "urls": { "pbf": it_nw } },
                "geometry": { "type": "Polygon", "coordinates": [[[6.5, 43.5], [10.5, 43.5], [10.5, 46.5], [6.5, 46.5], [6.5, 43.5]]] }
            },
            {
                "type": "Feature",
                "properties": { "id": "italy/centro", "name": "Centro", "iso3166-1:alpha2": ["IT"], "urls": { "pbf": it_centro } },
                "geometry": { "type": "Polygon", "coordinates": [[[10.5, 41.0], [14.0, 41.0], [14.0, 44.0], [10.5, 44.0], [10.5, 41.0]]] }
            }
        ]
    });

    // Standing regions for Genova (in NW) and Roma (in Centro).
    let reg_dir = tmp.path().join("regions/it");
    fs::create_dir_all(&reg_dir).unwrap();
    let genova_at = [44.4071, 8.9340];
    let roma_at = [41.8902, 12.4922];
    let [gx, gy] = map_package::geo::unit(genova_at[0], genova_at[1]);
    let [rx, ry] = map_package::geo::unit(roma_at[0], roma_at[1]);
    fs::write(
        reg_dir.join("genova.toml"),
        format!(
            "id = \"it-genova\"\nname = \"Genova\"\ncountry = \"IT\"\npublish = true\n\
             start = [{}, {}, 60.0]\ncolumns = [[{gx}, {gy}, {gy}]]\n[[osm]]\nurl = \"{it_nw}\"\n",
            genova_at[0], genova_at[1]
        ),
    )
    .unwrap();
    fs::write(
        reg_dir.join("roma.toml"),
        format!(
            "id = \"it-roma\"\nname = \"Roma\"\ncountry = \"IT\"\npublish = true\n\
             start = [{}, {}, 60.0]\ncolumns = [[{rx}, {ry}, {ry}]]\n[[osm]]\nurl = \"{it_centro}\"\n",
            roma_at[0], roma_at[1]
        ),
    )
    .unwrap();
    let standing = map_package::regions::read(&tmp.path().join("regions")).unwrap();

    // Outside standing cities: one spot 1 tile east of Genova (halo touches it-genova)
    // and one distant rural NW Italy spot (Villoresi / Milan motorway).
    let near_genova = [44.4071, 8.9580];
    assert_eq!(map_package::geo::unit(near_genova[0], near_genova[1]), [gx + 1, gy]);
    let rural_a = [45.5500, 9.0200];
    let rural_b = Plane::new(rural_a[0], rural_a[1]).degrees(80.0, 0.0);
    assert_eq!(map_package::geo::unit(rural_a[0], rural_a[1]), map_package::geo::unit(rural_b[0], rural_b[1]));
    let distant_nw = [45.0500, 7.6500];

    let mk = |id: &str, at: [f64; 2], file: &str, way: u64| {
        json!({
            "id": id, "kind": "building", "at": at, "same": [format!("osm:way/{way}")],
            "outline": rect_outline(&Plane::new(at[0], at[1]), 0.0, 0.0, 20.0, 12.0),
            "outline_source": "osm",
            "model": {
                "file": file, "at": at, "heading": 0, "base": "ground",
                "licence": "CC0-1.0", "evidence": "observed", "source": "me", "observed": "2026-04"
            }
        })
    };

    // Package 1: Churches of Italy (Roma, Genova, and rural NW Italy)
    let churches = write_pkg(
        tmp.path(),
        "italy-churches",
        "Churches Author",
        &[
            mk("it/rm/roma/san-pietro", roma_at, "models/it/rm/roma/san-pietro.glb", 1001),
            mk("it/ge/genova/san-lorenzo", genova_at, "models/it/ge/genova/san-lorenzo.glb", 1002),
            mk("it/mi/lainate/chiesa", rural_a, "models/it/mi/lainate/chiesa.glb", 1003),
        ],
        &[
            ("models/it/rm/roma/san-pietro.glb", rect_glb(20.0, 12.0, 25.0)),
            ("models/it/ge/genova/san-lorenzo.glb", rect_glb(20.0, 12.0, 20.0)),
            ("models/it/mi/lainate/chiesa.glb", rect_glb(20.0, 12.0, 16.0)),
        ],
    );

    // Package 2: Post offices of Italy (same tiles as churches in Roma, Genova, and rural NW)
    let post_offices = write_pkg(
        tmp.path(),
        "italy-post-offices",
        "Poste Author",
        &[
            mk(
                "it/rm/roma/poste-centrali",
                Plane::new(roma_at[0], roma_at[1]).degrees(60.0, 0.0),
                "models/it/rm/roma/poste-centrali.glb",
                2001,
            ),
            mk("it/mi/lainate/poste", rural_b, "models/it/mi/lainate/poste.glb", 2002),
            mk("it/to/torino/poste", distant_nw, "models/it/to/torino/poste.glb", 2003),
        ],
        &[
            ("models/it/rm/roma/poste-centrali.glb", rect_glb(20.0, 12.0, 12.0)),
            ("models/it/mi/lainate/poste.glb", rect_glb(20.0, 12.0, 10.0)),
            ("models/it/to/torino/poste.glb", rect_glb(20.0, 12.0, 11.0)),
        ],
    );

    // Package 3: Autogrills of Italy (one right next to Genova, one in the same rural tile)
    let autogrills = write_pkg(
        tmp.path(),
        "italy-autogrills",
        "Autogrill Author",
        &[
            mk("it/motorways/autogrill-genova-est", near_genova, "models/it/motorways/autogrill-genova-est.glb", 3001),
            mk(
                "it/motorways/autogrill-villoresi",
                Plane::new(rural_a[0], rural_a[1]).degrees(0.0, 70.0),
                "models/it/motorways/autogrill-villoresi.glb",
                3002,
            ),
        ],
        &[
            ("models/it/motorways/autogrill-genova-est.glb", rect_glb(20.0, 12.0, 9.0)),
            ("models/it/motorways/autogrill-villoresi.glb", rect_glb(20.0, 12.0, 14.0)),
        ],
    );

    // Order-independent feature blending across all 3 thematic packages.
    let a = blend(&[churches.clone(), post_offices.clone(), autogrills.clone()], &BTreeMap::new()).unwrap();
    let b = blend(&[autogrills, churches, post_offices], &BTreeMap::new()).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.features.len(), 8);

    let md5s = BTreeMap::from([(it_nw.to_owned(), "a".repeat(32)), (it_centro.to_owned(), "b".repeat(32))]);
    let out = tmp.path().join("plan");
    let plan = plan_world(&a, &index, &md5s, &BTreeMap::new(), &standing, &BTreeMap::new(), &out).unwrap();

    // Only 3 regions total: the 2 standing cities + ONE merged `it-nord-ovest` region
    // containing the rural church, both post offices, and both Autogrills.
    let ids: Vec<&str> = plan.regions.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["it-genova", "it-nord-ovest", "it-roma"]);
    assert_eq!(plan.landmarks, 8);

    let nw = plan.regions.iter().find(|r| r.id == "it-nord-ovest").unwrap();
    // 3 separate 3×3 halos (27) minus 1 tile carved out for standing `it-genova` = 26 units.
    assert_eq!(nw.units, 26);
    let nw_toml = fs::read_to_string(out.join("regions/it/nord-ovest.toml")).unwrap();
    assert!(nw_toml.contains("columns = ["), "{nw_toml}");
    assert!(nw_toml.contains(it_nw), "{nw_toml}");

    // Every landmark across all 3 thematic packages is in the merged catalog.
    let catalog = fs::read_to_string(out.join("assets/landmarks/catalog.textproto")).unwrap();
    for id in [
        "san-pietro",
        "san-lorenzo",
        "chiesa",
        "poste-centrali",
        "poste",
        "autogrill-genova-est",
        "autogrill-villoresi",
    ] {
        assert!(catalog.contains(id), "missing {id} from catalog:\n{catalog}");
    }

    // 4-segment motorway models get place "motorways" rather than bogus "it".
    let cat_out = tmp.path().join("cat");
    let towns = json!([
        { "id": "italy-churches", "repository": "https://github.com/a/c", "commit": "111" },
        { "id": "italy-post-offices", "repository": "https://github.com/a/p", "commit": "222" },
        { "id": "italy-autogrills", "repository": "https://github.com/a/a", "commit": "333" }
    ]);
    assert_eq!(catalogue::write(&a, &catalogue::origins(&towns).unwrap(), &cat_out).unwrap(), 8);
    let objs: Value = serde_json::from_slice(&fs::read(cat_out.join("objects.json")).unwrap()).unwrap();
    let villoresi = objs.as_array().unwrap().iter().find(|o| o["id"] == "it/motorways/autogrill-villoresi").unwrap();
    assert_eq!(villoresi["place"], "motorways");
}
