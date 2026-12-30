use map_package::geo::Plane;
use map_package::rules::{closed, EVIDENCE, KINDS, MATERIALS, PROPERTIES};
use map_package::{check, Report};
use serde_json::{json, Value};
use std::{fs, path::Path};

const AT: [f64; 2] = [47.37, 8.54];
const PROMPT: &str = include_str!("../../../PROMPT.md");

fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = json.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = b"glTF\x02\0\0\0".to_vec();
    out.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
    for (kind, part) in [(b"JSON", &text[..]), (b"BIN\0", bin)] {
        out.extend((part.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(part);
    }
    out
}

/// A box in metres: width east, depth north, height, height of its floor.
/// `change` may spoil its JSON.
fn block([w, d, h, floor]: [f32; 4], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut bin = Vec::new();
    for x in [-w / 2.0, w / 2.0] {
        for y in [floor, floor + h] {
            for z in [-d / 2.0, d / 2.0] {
                bin.extend([x, y, z].iter().flat_map(|v| v.to_le_bytes()));
            }
        }
    }
    for [a, b, c, e] in [[0u16, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]] {
        bin.extend([a, b, c, a, c, e].iter().flat_map(|v| v.to_le_bytes()));
    }
    let mut json = json!({
        "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }], "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 }] }],
        "materials": [{ "name": "brick.red" }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [{ "buffer": 0, "byteLength": 96 }, { "buffer": 0, "byteOffset": 96, "byteLength": 72 }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR" },
        ],
    });
    change(&mut json);
    glb(&json, &bin)
}

fn ring(w: f64, d: f64) -> Value {
    let corners = [[-w, -d], [w, -d], [w, d], [-w, d]];
    json!(corners.map(|[x, y]| Plane::new(AT[0], AT[1]).degrees(x / 2.0, y / 2.0)))
}

struct Package {
    manifest: Value,
    hall: Value,
    more: String,
    model: (&'static str, Vec<u8>),
}

impl Package {
    fn new() -> Self {
        Self {
            manifest: json!({
                "format": 1, "project": { "name": "Test", "credit": "Ada" },
                "confirmed": { "by": "Ada", "date": "2026-12-29", "own_work": true, "licence": "CC-BY-4.0" },
                "sources": [
                    { "id": "me", "name": "Own model", "own": true, "licence": "CC-BY-4.0" },
                    { "id": "osm", "name": "OpenStreetMap", "url": "https://osm.org", "licence": "ODbL-1.0" },
                ],
            }),
            hall: json!({
                "id": "hall", "kind": "building", "at": AT, "outline": ring(40.0, 10.0), "outline_source": "osm", "same": ["osm:way/1"],
                "claims": [{ "property": "height", "value": 12, "evidence": "mapped", "source": "osm", "observed": "2026" }],
                "model": {
                    "file": "models/hall.glb", "at": AT, "heading": 0, "base": "ground", "licence": "CC-BY-4.0",
                    "evidence": "observed", "source": "me", "observed": "2026",
                },
            }),
            more: String::new(),
            model: ("hall.glb", block([40.0, 10.0, 12.0, 0.0], |_| {})),
        }
    }

    fn write(&self, folder: &Path) {
        fs::create_dir(folder.join("models")).unwrap();
        fs::write(folder.join("manifest.json"), self.manifest.to_string()).unwrap();
        fs::write(folder.join("features.jsonl"), format!("{}\n{}", self.hall, self.more)).unwrap();
        fs::write(folder.join("models").join(self.model.0), &self.model.1).unwrap();
    }
}

fn run(change: impl FnOnce(&mut Package), after: impl FnOnce(&Path)) -> Report {
    let folder = tempfile::tempdir().unwrap();
    let mut package = Package::new();
    change(&mut package);
    package.write(folder.path());
    after(folder.path());
    check(folder.path())
}

#[track_caller]
fn refuses(part: &str, change: impl FnOnce(&mut Package)) {
    refuses_after(part, change, |_| {});
}

#[track_caller]
fn refuses_after(part: &str, change: impl FnOnce(&mut Package), after: impl FnOnce(&Path)) {
    let errors = run(change, after).errors;
    assert!(errors.iter().any(|e| e.contains(part)), "expected {part:?}, got {errors:#?}");
}

#[test]
fn a_good_package_passes() {
    let r = run(|_| {}, |_| {});
    assert!(r.errors.is_empty() && r.warnings.is_empty(), "{r:#?}");
    assert_eq!((r.summary.models, r.summary.triangles, r.summary.claims), (1, 12, 1));
}

#[test]
fn a_heading_turns_the_model_clockwise() {
    let errors = |heading: i32| {
        run(
            |p| {
                let corners = [[-18.0, -6.0], [-12.0, -14.0], [18.0, 6.0], [12.0, 14.0]];
                p.hall["outline"] = json!(corners.map(|[x, y]| Plane::new(AT[0], AT[1]).degrees(x, y)));
                p.hall["model"]["heading"] = heading.into();
            },
            |_| {},
        )
        .errors
    };
    // The long side points to 56 degrees from north, so 90 - 56 = 34 anticlockwise.
    assert!(errors(-34).is_empty(), "{:?}", errors(-34));
    assert!(!errors(34).is_empty());
}

#[test]
fn a_courtyard_is_not_part_of_the_building() {
    let run = |holes: Option<Value>| {
        run(
            |p| {
                p.hall["outline"] = ring(40.0, 40.0);
                p.hall["holes"] = holes.unwrap_or(json!([]));
                // One wing of the four alone covers a quarter.
                p.model.1 = block([40.0, 10.0, 12.0, 0.0], |_| {});
                p.hall["model"]["at"] = json!(Plane::new(AT[0], AT[1]).degrees(0.0, 15.0));
            },
            |_| {},
        )
    };
    assert!(run(None).errors[0].contains("covers 25%"));
    // Without the courtyard 536 square metres are left, 400 of them under the wing.
    let yard = [[-19.0, -19.0], [19.0, -19.0], [19.0, 9.0], [-19.0, 9.0]];
    let r = run(Some(json!([yard.map(|[x, y]| Plane::new(AT[0], AT[1]).degrees(x, y))])));
    assert!(r.errors.is_empty() && r.warnings[0].contains("covers 7"), "{r:#?}");
}

#[test]
fn foundations_do_not_make_a_building_taller() {
    for base in [json!("ground"), json!({ "height": 408.1, "datum": "LN02" })] {
        let r = run(
            |p| {
                p.hall["model"]["base"] = base;
                p.model.1 = block([40.0, 10.0, 17.0, -5.0], |_| {});
            },
            |_| {},
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
    }
}

#[test]
fn node_transforms_count() {
    // Centimetres, z up, put right by the node.
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let node = |j: &mut Value| {
        j["nodes"][0] =
            json!({ "mesh": 0, "scale": [0.01, 0.01, 0.01], "rotation": [-h, 0, 0, h], "translation": [0, 6, 0] })
    };
    let r = run(|p| p.model.1 = block([4000.0, 1200.0, 1000.0, -500.0], node), |_| {});
    assert!(r.errors.is_empty(), "{:?}", r.errors);
}

#[test]
fn the_example_in_the_prompt_is_valid() {
    let mut examples =
        PROMPT.split("```json\n").skip(1).map(|e| serde_json::from_str(e.split("```").next().unwrap()).unwrap());
    let (manifest, hall) = (examples.next().unwrap(), examples.next().unwrap());
    let r = run(
        |p| {
            (p.manifest, p.hall) = (manifest, hall);
            p.model = ("town-hall.glb", block([15.1, 22.2, 21.5, 0.0], |_| {}));
        },
        |_| {},
    );
    assert!(r.errors.is_empty(), "{:?}", r.errors);
}

#[test]
fn the_prompt_names_every_word() {
    let words = MATERIALS.iter().map(|m| m.0).chain(PROPERTIES.iter().map(|p| p.0)).chain(KINDS).chain(EVIDENCE);
    for word in words {
        assert!(PROMPT.contains(&format!("`{word}`")), "{word}");
    }
}

#[test]
fn closed_sources_are_known_by_name() {
    for name in ["Google Street View", "google maps", "StreetView", "Bing aerial", "Yandex", "https://sketchfab.com/x"]
    {
        assert!(closed(name).is_some(), "{name}");
    }
    assert!(closed("Google Open Buildings v3").is_none());
    assert!(closed("Google Open Buildings and Google Maps").is_some());
    assert!(closed("Bingen am Rhein, city survey").is_none());
}

#[test]
fn refuses_what_may_not_be_shared() {
    refuses("Ask them", |p| p.manifest["confirmed"] = Value::Null);
    refuses("Ask them", |p| p.manifest["confirmed"]["date"] = "2026-13-01".into());
    refuses("may not be used", |p| p.manifest["sources"][0]["name"] = "Google Street View".into());
    refuses("can't be merged", |p| p.manifest["sources"][0]["licence"] = "CC-BY-NC-4.0".into());
    refuses("can't be used", |p| p.hall["model"]["licence"] = "CC-BY-SA-4.0".into());
}

#[test]
fn refuses_wrong_places_and_sizes() {
    refuses("4000.0 × 1000.0", |p| p.model.1 = block([4000.0, 1000.0, 1200.0, 0.0], |_| {}));
    refuses("covers 25%", |p| p.model.1 = block([10.0, 40.0, 12.0, 0.0], |_| {}));
    refuses("30.0 m east", |p| p.hall["model"]["at"] = json!(Plane::new(AT[0], AT[1]).degrees(30.0, 0.0)));
    refuses("swapped", |p| p.hall["outline"] = json!([[8.54, 47.37], [8.55, 47.37], [8.55, 47.38]]));
    refuses("Atlantic", |p| p.hall["at"] = json!([0, 0]));
    refuses("12.0 m tall", |p| p.hall["claims"][0]["value"] = 30.into());
    refuses("from the ground", |p| p.model.1 = block([40.0, 10.0, 12.0, 408.0], |_| {}));
}

#[test]
fn imports_colour_named_wood_as_the_shared_timber_finish() {
    let model = |name: &str| {
        block([40.0, 10.0, 12.0, 0.0], |j| {
            j["materials"][0] =
                json!({"name": name, "pbrMetallicRoughness": {"baseColorFactor": [0.5, 0.25, 0.0, 1.0]}});
        })
    };
    let folder = tempfile::tempdir().unwrap();
    let mut package = Package::new();
    package.model.1 = model("wood.5b3628");
    package.write(folder.path());
    let report = check(folder.path());
    assert!(report.errors.is_empty(), "{report:#?}");
    let obj = map_package::compile::glb_to_obj(folder.path(), "models/hall.glb", 0.0).unwrap();
    assert!(obj.contains("usemtl wood_bc8900"), "{obj}");
    for name in ["wood.nothex", "woodland.5b3628", "wood.1234567"] {
        refuses("not shared ones", |p| p.model.1 = model(name));
    }
}

#[test]
fn refuses_unknown_words() {
    refuses("not shared ones", |p| {
        p.model.1 = block([40.0, 10.0, 12.0, 0.0], |j| j["materials"][0]["name"] = "Material.001".into())
    });
    refuses("needs a \"method\"", |p| p.hall["model"]["evidence"] = "measured".into());
    refuses("\"outline_source\" is missing", |p| p.hall["outline_source"] = Value::Null);
    refuses("not in the manifest", |p| p.hall["model"]["basis"] = json!(["scan"]));
    refuses("list of sources", |p| p.hall["model"]["basis"] = "osm".into());
    refuses("is unknown", |p| p.hall["claims"][0]["property"] = "colour".into());
    refuses("not a JSON object", |p| p.more = "{".into());
    refuses("used twice", |p| p.more = p.hall.to_string());
}

#[test]
fn refuses_hostile_models() {
    let model = |change: fn(&mut Value)| move |p: &mut Package| p.model.1 = block([40.0, 10.0, 12.0, 0.0], change);
    refuses("outside", model(|j| j["images"] = json!([{ "uri": "http://10.0.0.1/" }])));
    refuses("KHR_draco", model(|j| j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"])));
    refuses("outside of the file", model(|j| j["bufferViews"][0]["byteOffset"] = 9_000_000.into()));
    refuses("outside of the file", model(|j| j["accessors"][0]["count"] = u64::MAX.into()));
    refuses("points nowhere", model(|j| j["accessors"][0]["count"] = 7.into()));
    refuses("node tree", model(|j| j["nodes"][0]["children"] = json!([0])));
    refuses("node tree", model(|j| j["nodes"] = json!([{ "children": [1, 1] }, { "mesh": 0 }])));
    refuses(
        "more than 260000",
        model(|j| {
            j["nodes"] = vec![json!({ "mesh": 0 }); 21_667].into();
            j["scenes"][0]["nodes"] = (0..21_667).collect::<Vec<_>>().into();
        }),
    );
    refuses("length in the header", |p| p.model.1.truncate(200));
    // Any single flipped byte may be refused, but never panics.
    let good = Package::new().model.1;
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0xff;
        let _ = map_package::glb::read(&bad, 1000);
    }
}

#[test]
fn refuses_foreign_files() {
    refuses("must be models", |p| p.hall["model"]["file"] = "../../etc/passwd".into());
    refuses_after("only manifest.json", |_| {}, |f| fs::write(f.join("build.js"), "").unwrap());
    refuses_after("only manifest.json", |_| {}, |f| fs::create_dir_all(f.join("models/more")).unwrap());
    #[cfg(unix)]
    refuses_after(
        "only manifest.json",
        |_| {},
        |f| std::os::unix::fs::symlink("/etc/passwd", f.join("models/x.glb")).unwrap(),
    );
}

#[test]
fn renders_package_and_standalone_glb_to_png() {
    let pkg = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    Package::new().write(pkg.path());

    let summary = map_package::render(pkg.path(), out.path()).unwrap();
    assert_eq!((summary.objects, summary.cities, summary.skipped), (1, 1, 0));
    for rel in ["city.png", "objects.png", "objects/hall.png"] {
        let bytes = fs::read(out.path().join(rel)).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{rel} is not a PNG");
        assert!(bytes.len() > 1000, "{rel} looks empty ({} bytes)", bytes.len());
    }

    // Standalone GLB rendering
    let single = out.path().join("single.png");
    let one = map_package::render(&pkg.path().join("models/hall.glb"), &single).unwrap();
    assert_eq!((one.objects, one.cities), (1, 0));
    assert!(fs::read(&single).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn splits_distant_towns_into_separate_city_views() {
    let pkg = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut p = Package::new();
    let lugano = [46.005, 8.952];
    let second_ring = [[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0]]
        .map(|[x, y]| Plane::new(lugano[0], lugano[1]).degrees(x, y));
    p.more = json!({
        "id": "lugano-box", "kind": "building", "at": lugano,
        "outline": second_ring, "outline_source": "osm",
        "claims": [{ "property": "name", "value": "Lugano", "evidence": "mapped", "source": "osm" }],
    })
    .to_string();
    p.write(pkg.path());

    let summary = map_package::render(pkg.path(), out.path()).unwrap();
    assert_eq!((summary.objects, summary.cities), (1, 2));
    assert!(out.path().join("city-1.png").is_file());
    assert!(out.path().join("city-2.png").is_file());
}

#[cfg(unix)]
#[test]
fn render_refuses_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("evil.glb");
    std::os::unix::fs::symlink("/etc/passwd", &link).unwrap();
    let err = map_package::render(&link, dir.path()).unwrap_err();
    assert!(err.contains("symlink"), "{err}");
}

#[test]
fn supports_country_region_location_poi_hierarchy() {
    let pkg = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut p = Package::new();
    p.hall["id"] = "ch/zh/zurich/hall".into();
    p.hall["model"]["file"] = "models/ch/zh/zurich/hall.glb".into();
    fs::create_dir_all(pkg.path().join("models/ch/zh/zurich")).unwrap();
    fs::write(pkg.path().join("manifest.json"), p.manifest.to_string()).unwrap();
    fs::write(pkg.path().join("features.jsonl"), format!("{}\n", p.hall)).unwrap();
    fs::write(pkg.path().join("models/ch/zh/zurich/hall.glb"), &p.model.1).unwrap();

    let report = check(pkg.path());
    assert!(report.errors.is_empty() && report.warnings.is_empty(), "{report:#?}");

    let summary = map_package::render(pkg.path(), out.path()).unwrap();
    assert_eq!((summary.objects, summary.cities), (1, 1));
    assert!(out.path().join("city-ch-zh-zurich.png").is_file());
    assert!(out.path().join("objects/ch/zh/zurich/hall.png").is_file());
}
