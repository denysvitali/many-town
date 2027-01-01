//! Writes the website to `dist/`: `cargo run -p site`.
//!
//! The prompt appears on it in three places, all made from PROMPT.md. What
//! changes with the build lies in a folder named by its content, so that a
//! browser never mixes two versions. `content.rs` has the places and objects.
mod cities;
mod content;
mod home;
mod world;

use content::{escape, fill, filter_live, options, place_options_by_country, places_json, Coverage, Object};
use map_format::object::snapshot_id;
use map_format::proto::{Channel, Snapshot};
use map_format::{Message, FORMAT};
use object_page::catalogue as gallery;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::error::Error;
use std::fs;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Where the browser reads the map: our `maps` release, through worker/.
const MAPS: &str = "https://many-town.denys-358.workers.dev/rolling.fsdmap";
const RELEASE: &str = "https://github.com/many-town/many-town/releases/download/maps";

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
    let pages = root.join("crates/site/pages");
    let read = |name: &str| fs::read_to_string(pages.join(name));
    let join_prompt = prompt(&fs::read_to_string(root.join("PROMPT.md"))?)?;
    let use_prompt = prompt(&fs::read_to_string(root.join("USE.md"))?)?;
    let assets = root.join("target/site");
    empty(&assets)?;

    let pictures = root.join("assets/landscape");
    let binary = bind(&compile(&root, "map-page")?, "page", &assets)?;
    bind(&compile(&root, "globe")?, "globe", &assets)?;
    bind(&compile(&root, "object-page")?, "objects", &assets)?;
    for picture in ["leaves", "bark", "ground", "facades", "lawn", "hills", "relief", "shops"] {
        let name = format!("{picture}.webp");
        fs::copy(pictures.join(&name), assets.join(&name))?;
    }
    for name in ["decoder.js", "map.js", "index.css", "home.css", "earth.jpg", "earth-detail.jpg"] {
        fs::copy(pages.join(name), assets.join(name))?;
    }
    for dir in ["scenes", "covers"] {
        fs::create_dir(assets.join(dir))?;
        for file in fs::read_dir(pages.join(dir))? {
            let file = file?;
            fs::copy(file.path(), assets.join(dir).join(file.file_name()))?;
        }
    }
    catalogue(&root, &assets)?;
    let snapshot = live_snapshot(fetch)?;
    let coverage = Coverage::from_snapshot(&snapshot)?;
    let all_objects: Vec<Object> = serde_json::from_slice(&fs::read(assets.join("objects.json"))?)?;
    let total_objects = all_objects.len();
    let (mut places, objects) = filter_live(serde_json::from_str(&read("places.json")?)?, all_objects, &coverage);
    if places.is_empty() {
        return Err("no places are covered by the live map".into());
    }
    cities::mark(&mut places, &objects)?;
    prune_catalogue(&assets, &objects)?;
    let cards = gallery_assets(&assets, &places, &objects)?;

    // For the progress bar: a compressed download doesn't say its length.
    let size = fs::metadata(&binary)?.len().to_string();
    let folder = hash(&assets)?;
    let dist = root.join("dist");
    empty(&dist)?;
    fs::rename(&assets, dist.join(&folder))?;

    let picker_json = places_json(&places, &objects);
    // `up` leads from a page to the first folder.
    let page = |template: &str, up: &str, start: &str, more: &[(&str, String)]| -> Result<String> {
        let mut values = vec![
            ("maps", MAPS.to_owned()),
            ("wasm", size.clone()),
            ("start", start.to_owned()),
            ("count", gallery::number(objects.len())),
            ("assets", format!("{up}{folder}/")),
            ("places_json", picker_json.clone()),
        ];
        values.extend(more.iter().cloned());
        fill(&read(template)?.replace("{{map}}", &read("map.html")?), &values)
    };
    let assets = format!("{folder}/");
    let show = home::showcase(&places, &objects, &coverage, &assets);
    let (pins, cities) = world::overview(&places);
    let home = [
        ("pins", pins),
        ("coverage", coverage.globe_units()),
        ("cities", cities),
        ("views", show.views),
        ("choices", show.choices),
        ("image", show.image),
        ("tiles", home::gallery(&places, &assets)),
        ("few", home::featured(&places, &objects, &assets)),
        ("options", options(&places, &objects)),
        ("prompt", escape(&join_prompt)),
    ];
    let start = &show.start;
    fs::write(dist.join("index.html"), page("index.html", "", start, &home)?)?;
    for place in &places {
        let values = [
            ("id", escape(&place.id)),
            ("name", escape(&place.name)),
            ("about", escape(&place.about)),
            ("options", options(std::slice::from_ref(place), &objects)),
        ];
        fs::create_dir(dist.join(&place.id))?;
        fs::write(dist.join(&place.id).join("index.html"), page("town.html", "../", &place.start, &values)?)?;
    }
    let assets = format!("../{folder}/");
    let directory = dist.join("objects");
    fs::create_dir(&directory)?;
    let indices: Vec<_> = (0..cards.len()).collect();
    let choices = place_options_by_country(&places);
    for n in 1..=gallery::pages(cards.len()) {
        let listing = gallery::render(&cards, &indices, n, &assets, "");
        let values = [
            ("places", choices.clone()),
            ("cards", listing.cards),
            ("pager", listing.pager),
            ("range", listing.count),
            ("title", listing.title),
        ];
        let file = if n == 1 { "index.html".to_string() } else { gallery::path(n) };
        fs::write(directory.join(file), page("objects.html", "../", start, &values)?)?;
    }
    fs::write(dist.join("join.md"), &join_prompt)?;
    fs::write(dist.join("use.md"), &use_prompt)?;
    fs::write(dist.join("llms.txt"), LLMS)?;
    for name in ["icon.svg", "overpass.woff2"] {
        fs::copy(pages.join(name), dist.join(name))?;
    }
    copy_skate(&root, &dist, &folder)?;
    println!(
        "dist/ is ready, assets in {folder} ({} places, {} of {total_objects} objects on the live map)",
        places.len(),
        objects.len()
    );
    Ok(())
}

/// Reads the live map channel and snapshot so the site never publishes a town
/// or object whose tiles are not yet on the map.
fn live_snapshot(mut get: impl FnMut(&str) -> Result<Vec<u8>>) -> Result<Snapshot> {
    // Only the browser needs the Worker's CORS headers. After a failed
    // download the site builder can read the same asset from the release.
    let mut download = |url: &str| {
        get(url).or_else(|error| {
            let (_, file) = url.rsplit_once('/').ok_or("missing asset name")?;
            eprintln!("{error}. Trying the maps release directly.");
            get(&format!("{RELEASE}/{file}"))
        })
    };
    let channel = download(MAPS)?;
    let (id, url) = snapshot_url(MAPS, &channel)?;
    let bytes = download(&url)?;
    if snapshot_id(&bytes) != id {
        return Err(format!("{url}: snapshot checksum does not match {id}").into());
    }
    let snapshot = Snapshot::decode(&bytes[..])?;
    if snapshot.format != FORMAT {
        return Err(format!("{url}: snapshot format {}, expected {FORMAT}", snapshot.format).into());
    }
    Ok(snapshot)
}

fn snapshot_url(channel_url: &str, channel_bytes: &[u8]) -> Result<(String, String)> {
    let channel = Channel::decode(channel_bytes)?;
    let id = channel.snapshot;
    if id.len() != 20 || !id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(format!("{channel_url}: invalid snapshot id {id:?}").into());
    }
    let (base, _) = channel_url.rsplit_once('/').ok_or("MAPS URL has no directory")?;
    Ok((id.clone(), format!("{base}/snapshot-{id}.pb")))
}

fn fetch(url: &str) -> Result<Vec<u8>> {
    let output = Command::new("curl")
        .args(["-fsSL", "--retry", "4", "--retry-all-errors", "--max-time", "30", url])
        .output()
        .map_err(|e| format!("curl {url}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("curl {url} failed: {}", stderr.trim()).into());
    }
    Ok(output.stdout)
}

/// Assign indices after live coverage filtering, in the same place/name
/// order used by the HTML pages. The assets hash versions all three together.
fn gallery_assets(assets: &Path, places: &[content::Place], objects: &[Object]) -> Result<Vec<gallery::Card>> {
    let mut cards = Vec::with_capacity(objects.len());
    let dir = assets.join("objects");
    for place in places {
        for object in objects.iter().filter(|o| o.place == place.id) {
            let (card, detail) = object.listing(place);
            fs::write(dir.join(format!("{}.json", cards.len())), serde_json::to_vec(&detail)?)?;
            cards.push(card);
        }
    }
    fs::write(dir.join("search.json"), serde_json::to_vec(&cards)?)?;
    Ok(cards)
}

/// Drops portraits and `objects.json` entries for objects that are not on the live map.
fn prune_catalogue(assets: &Path, kept: &[Object]) -> Result<()> {
    let kept_ids: HashSet<&str> = kept.iter().map(|o| o.id.as_str()).collect();
    let path = assets.join("objects.json");
    let entries: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path)?)?;
    let filtered: Vec<serde_json::Value> = entries
        .into_iter()
        .filter(|e| e.get("id").and_then(serde_json::Value::as_str).is_some_and(|id| kept_ids.contains(id)))
        .collect();
    fs::write(&path, serde_json::to_string_pretty(&filtered)?)?;
    let kept_pictures: HashSet<&str> = kept.iter().map(|o| o.picture.as_str()).collect();
    let pictures = assets.join("objects");
    if pictures.is_dir() {
        for entry in fs::read_dir(&pictures)? {
            let entry = entry?;
            let path = entry.path();
            let keep = path.file_stem().and_then(|s| s.to_str()).is_some_and(|name| kept_pictures.contains(name));
            if !keep && path.is_file() {
                fs::remove_file(&path)?;
            }
        }
    }
    Ok(())
}

/// Copies the live Three.js skating demo to `dist/skate/` (wired to the site's
/// compiled `map-page` WebAssembly assets) and the Three.js SDK to `dist/sdk/three/`.
fn copy_skate(root: &Path, dist: &Path, folder: &str) -> Result<()> {
    let sdk_src = root.join("sdk/three/materials.js");
    let sdk_dst = dist.join("sdk/three");
    fs::create_dir_all(&sdk_dst)?;
    fs::copy(&sdk_src, sdk_dst.join("materials.js"))?;

    let src = root.join("examples/skate");
    let dst = dist.join("skate");
    fs::create_dir_all(&dst)?;
    fs::copy(&sdk_src, dst.join("materials.js"))?;
    let html = fill(
        &fs::read_to_string(src.join("index.html"))?,
        &[("maps", MAPS.to_owned()), ("assets", format!("../{folder}/"))],
    )?;
    fs::write(dst.join("index.html"), html)?;
    for name in ["audio.js", "geo.js", "movement.js"] {
        fs::copy(src.join(name), dst.join(name))?;
    }
    let game = fs::read_to_string(src.join("game.js"))?.replace("../../sdk/three/materials.js", "./materials.js");
    fs::write(dst.join("game.js"), game)?;
    Ok(())
}

const LLMS: &str = "\
# many.town

> One 3D copy of the real world that games, simulations and other software may use freely, merged from towns that \
many people rebuilt with their own AI agents.

To bring the project you are working in to the map, follow join.md. It is written for you. Only your user can state \
authorship, licence and consent, and nothing may be published before they agree.

- [join.md](join.md): the prompt to contribute a project's buildings, with the package format
- [use.md](use.md): the prompt to bring an area of the map into any 3D project (glTF, 3D Tiles 1.1, GeoParquet, Three.js materials)
- [skate](skate/): live Three.js street-skating demo streaming the real many.town 3D world
- [objects](objects/): every object on the map, with its place, licence and a link to its model as GLB
- [Source](https://github.com/many-town/many-town): the checker, the exporter, the plan and the design
";

/// What authors paste: PROMPT.md below its first line.
fn prompt(file: &str) -> Result<String> {
    let (_, prompt) = file.split_once("\n---\n").ok_or("PROMPT.md has no line that starts the prompt")?;
    Ok(format!("{}\n", prompt.trim()))
}

/// Builds one of our pages and returns its WebAssembly binary.
fn compile(root: &Path, page: &str) -> Result<PathBuf> {
    let target = "wasm32-unknown-unknown";
    run(Command::new("cargo").current_dir(root).args(["rustc", "--locked", "--release", "-p", page, "--lib"]).args([
        "--crate-type",
        "cdylib",
        "--target",
        target,
    ]))?;
    let out = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
        .stderr(std::process::Stdio::inherit())
        .output()?;
    let all: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let target_folder = Path::new(all["target_directory"].as_str().ok_or("cargo has no target folder")?);
    Ok(target_folder.join(target).join(format!("release/{}.wasm", page.replace('-', "_"))))
}

/// Lists and draws the objects of every package in towns/ into `assets`.
fn catalogue(root: &Path, assets: &Path) -> Result<()> {
    run(Command::new("cargo").current_dir(root).args([
        "build",
        "--locked",
        "--release",
        "-p",
        "map-package",
        "--bin",
        "many-town",
    ]))?;
    let many = root.join("target/release/many-town");
    let packages = root.join("target/towns");
    empty(&packages)?;
    run(Command::new("bash").current_dir(root).arg(".github/fetch-towns.sh").args([&many, &packages]))?;
    let towns = root.join("target/towns.json");
    fs::rename(root.join("towns.json"), &towns)?;
    run(Command::new(&many).current_dir(root).arg("catalogue").args([&packages, &towns]).arg(assets))
}

/// Makes `name.js` and its WebAssembly, whose path it returns.
fn bind(wasm: &Path, name: &str, assets: &Path) -> Result<PathBuf> {
    run(Command::new("wasm-bindgen")
        .args(["--target", "web", "--no-typescript", "--out-name", name, "--out-dir"])
        .args([assets, wasm]))?;
    let binary = assets.join(format!("{name}_bg.wasm"));
    run(Command::new("wasm-opt").args(["-O3", "--all-features"]).arg(&binary).arg("-o").arg(&binary))?;
    Ok(binary)
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status().map_err(|e| format!("{command:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?} failed").into())
    }
}

fn empty(folder: &Path) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    Ok(fs::create_dir_all(folder)?)
}

fn hash(folder: &Path) -> Result<String> {
    fn add(folder: &Path, hasher: &mut DefaultHasher) -> Result<()> {
        let mut entries: Vec<PathBuf> = fs::read_dir(folder)?.map(|e| Ok(e?.path())).collect::<Result<_>>()?;
        entries.sort();
        for entry in entries {
            hasher.write(entry.file_name().unwrap_or_default().as_encoded_bytes());
            if entry.is_dir() {
                add(&entry, hasher)?;
            } else {
                hasher.write(&fs::read(&entry)?);
            }
        }
        Ok(())
    }
    let mut hasher = DefaultHasher::new();
    add(folder, &mut hasher)?;
    Ok(format!("a-{:016x}", hasher.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_starts_below_the_line() {
        let prompt = prompt(include_str!("../../../PROMPT.md")).unwrap();
        assert!(prompt.starts_with("# Bring this project's real places"), "{}", &prompt[..80]);
        // It is read far from this repository.
        assert!(!prompt.contains("](docs/") && !prompt.contains("](../"));
    }

    #[test]
    fn the_use_prompt_starts_below_the_line() {
        let use_prompt = prompt(include_str!("../../../USE.md")).unwrap();
        assert!(use_prompt.starts_with("# Bring an area of many.town"), "{}", &use_prompt[..80]);
        assert!(!use_prompt.contains("](docs/") && !use_prompt.contains("](../"));
    }

    #[test]
    fn skate_demo_copies_with_local_materials_import() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let tmp = std::env::temp_dir().join(format!("many-town-site-skate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        copy_skate(&root, &tmp, "a-test").unwrap();
        assert!(tmp.join("skate/index.html").is_file());
        assert!(tmp.join("skate/geo.js").is_file());
        assert!(tmp.join("skate/movement.js").is_file());
        assert!(tmp.join("skate/materials.js").is_file());
        assert!(tmp.join("sdk/three/materials.js").is_file());
        let html = fs::read_to_string(tmp.join("skate/index.html")).unwrap();
        assert!(html.contains(MAPS) && html.contains("../a-test/") && !html.contains("{{"));
        let game = fs::read_to_string(tmp.join("skate/game.js")).unwrap();
        assert!(game.contains("./materials.js") && !game.contains("../../sdk/three/materials.js"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_prompt_cannot_end_its_page() {
        assert_eq!(escape("</pre> & <name>"), "&lt;/pre&gt; &amp; &lt;name&gt;");
    }

    #[test]
    fn a_worker_outage_still_loads_the_exact_published_snapshot() {
        let bytes = Snapshot { format: FORMAT, ..Default::default() }.encode_to_vec();
        let id = snapshot_id(&bytes);
        let channel = Channel { snapshot: id.clone(), previous: vec![] }.encode_to_vec();
        let read = |url: &str| -> Result<Vec<u8>> {
            if url == format!("{RELEASE}/rolling.fsdmap") {
                Ok(channel.clone())
            } else if url == format!("{RELEASE}/snapshot-{id}.pb") {
                Ok(bytes.clone())
            } else {
                Err("HTTP 502".into())
            }
        };
        assert_eq!(live_snapshot(read).unwrap().format, FORMAT);
        let wrong =
            live_snapshot(|url| if url.starts_with(RELEASE) && url.ends_with(".pb") { Ok(vec![]) } else { read(url) });
        assert!(wrong.unwrap_err().to_string().contains("checksum"));
        // A corrupt channel must not trigger a second lookup.
        assert!(live_snapshot(|url| {
            assert_eq!(url, MAPS);
            Ok(vec![])
        })
        .is_err());
    }

    #[test]
    fn snapshot_url_validates_channel_ids() {
        let valid = Channel { snapshot: "496c868d0fa08dc207b1".into(), previous: vec![] }.encode_to_vec();
        assert_eq!(
            snapshot_url(MAPS, &valid).unwrap(),
            (
                "496c868d0fa08dc207b1".into(),
                "https://many-town.denys-358.workers.dev/snapshot-496c868d0fa08dc207b1.pb".into()
            )
        );
        for bad in ["", "496c", "496C868D0FA08DC207B1", "../etc/passwd1234567"] {
            let bytes = Channel { snapshot: bad.into(), previous: vec![] }.encode_to_vec();
            assert!(snapshot_url(MAPS, &bytes).is_err(), "{bad}");
        }
    }

    #[test]
    fn prune_catalogue_drops_unmapped_entries_and_portraits() {
        let tmp = std::env::temp_dir().join(format!("many-town-site-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("objects")).unwrap();
        let entry = |id: &str| {
            serde_json::json!({
                "id": format!("ch/{id}"), "picture": id, "name": id, "place": "zurich", "link": "#47.37,8.54,450,0,0",
                "kind": "building", "at": [47.37, 8.54], "size": [1, 2, 3],
                "model": "https://raw.githubusercontent.com/a/b/c/models/x.glb",
                "heading": 12.5, "bytes": 5, "triangles": 6, "credit": "c",
                "url": "https://example.com", "licence": "CC0-1.0", "evidence": "mapped", "observed": null
            })
        };
        let raw = vec![entry("kept"), entry("dropped")];
        fs::write(tmp.join("objects.json"), serde_json::to_vec(&raw).unwrap()).unwrap();
        fs::write(tmp.join("objects/kept.png"), b"png1").unwrap();
        fs::write(tmp.join("objects/dropped.png"), b"png2").unwrap();

        let kept: Vec<Object> = vec![serde_json::from_value(entry("kept")).unwrap()];
        prune_catalogue(&tmp, &kept).unwrap();

        let remaining: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(tmp.join("objects.json")).unwrap()).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0]["id"], "ch/kept");
        assert_eq!(remaining[0]["heading"], 12.5);
        assert!(tmp.join("objects/kept.png").is_file());
        assert!(!tmp.join("objects/dropped.png").exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
