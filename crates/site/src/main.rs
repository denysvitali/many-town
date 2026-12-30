//! Writes the website to `dist/`: `cargo run -p site`.
//!
//! The prompt appears on it in three places, all made from PROMPT.md. What
//! changes with the build lies in a folder named by its content, so that a
//! browser never mixes two versions. `content.rs` has the places and objects.
mod content;

use content::{escape, fill, options, places, Object};
use std::collections::hash_map::DefaultHasher;
use std::error::Error;
use std::fs;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Where the browser reads the map: our `maps` release, through worker/.
const MAPS: &str = "https://many-town.denys-358.workers.dev/rolling.fsdmap";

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
    bind(&compile(&root, "object-page")?, "objects", &assets)?;
    for picture in ["leaves", "bark", "ground", "facades", "lawn", "hills", "relief", "shops"] {
        let name = format!("{picture}.webp");
        fs::copy(pictures.join(&name), assets.join(&name))?;
    }
    for name in ["decoder.js", "map.js", "index.css", "zurich.webp"] {
        fs::copy(pages.join(name), assets.join(name))?;
    }
    fs::create_dir(assets.join("scenes"))?;
    for scene in fs::read_dir(pages.join("scenes"))? {
        let scene = scene?;
        fs::copy(scene.path(), assets.join("scenes").join(scene.file_name()))?;
    }
    catalogue(&root, &assets)?;
    let objects: Vec<Object> = serde_json::from_slice(&fs::read(assets.join("objects.json"))?)?;
    let places = places(serde_json::from_str(&read("places.json")?)?, &objects);

    // For the progress bar: a compressed download doesn't say its length.
    let size = fs::metadata(&binary)?.len().to_string();
    let folder = hash(&assets)?;
    let dist = root.join("dist");
    empty(&dist)?;
    fs::rename(&assets, dist.join(&folder))?;

    // `up` leads from a page to the first folder.
    let page = |template: &str, up: &str, start: &str, more: &[(&str, String)]| -> Result<String> {
        let mut values = vec![
            ("maps", MAPS.to_owned()),
            ("wasm", size.clone()),
            ("start", start.to_owned()),
            ("count", objects.len().to_string()),
            ("assets", format!("{up}{folder}/")),
        ];
        values.extend(more.iter().cloned());
        fill(&read(template)?.replace("{{map}}", &read("map.html")?), &values)
    };
    let assets = format!("{folder}/");
    let few: String = ["grossmuenster", "opernhaus", "lido-pavilion", "landesmuseum"]
        .iter()
        .filter_map(|id| objects.iter().find(|o| o.id == *id))
        .map(|o| o.small(&assets))
        .collect();
    let home = [
        ("tiles", places.iter().flat_map(|p| p.scenes.iter().map(|s| s.tile(p, &assets))).collect()),
        ("towns", places.iter().map(|p| p.entry(&objects)).collect()),
        ("few", few),
        ("options", options(&places, &objects)),
        ("prompt", escape(&join_prompt)),
    ];
    let start = &places.first().ok_or("places.json is empty")?.start;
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
    let list = [
        (
            "places",
            places
                .iter()
                .map(|p| format!("<option value=\"{}\">{}</option>", escape(&p.id), escape(&p.name)))
                .collect(),
        ),
        (
            "cards",
            places
                .iter()
                .flat_map(|p| objects.iter().filter(|o| o.place == p.id).map(|o| o.card(p, &assets)))
                .collect(),
        ),
    ];
    fs::create_dir(dist.join("objects"))?;
    fs::write(dist.join("objects/index.html"), page("objects.html", "../", start, &list)?)?;
    fs::write(dist.join("join.md"), &join_prompt)?;
    fs::write(dist.join("use.md"), &use_prompt)?;
    fs::write(dist.join("llms.txt"), LLMS)?;
    for name in ["icon.svg", "overpass.woff2"] {
        fs::copy(pages.join(name), dist.join(name))?;
    }
    copy_skate(&root, &dist, &folder)?;
    println!("dist/ is ready, assets in {folder}");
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
- [Source](https://github.com/denysvitali/many-town): the checker, the exporter, the plan and the design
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
}
