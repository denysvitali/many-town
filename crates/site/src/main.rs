//! Writes the website to `dist/`: `cargo run -p site`.
//!
//! The prompt appears on it in three places, all made from PROMPT.md. What
//! changes with the build lies in a folder named by its content, so that a
//! browser never mixes two versions.
use std::collections::hash_map::DefaultHasher;
use std::error::Error;
use std::fs;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
    let pages = root.join("crates/site/pages");
    let prompt = prompt(&fs::read_to_string(root.join("PROMPT.md"))?)?;
    let assets = root.join("target/site");
    empty(&assets)?;

    let (wasm, pictures) = compile(&root)?;
    run(Command::new("wasm-bindgen")
        .args(["--target", "web", "--no-typescript", "--out-name", "page", "--out-dir"])
        .args([&assets, &wasm]))?;
    let binary = assets.join("page_bg.wasm");
    run(Command::new("wasm-opt").args(["-O3", "--all-features"]).arg(&binary).arg("-o").arg(&binary))?;
    for picture in ["leaves", "bark", "ground", "facades", "lawn", "hills", "relief", "shops"] {
        let name = format!("{picture}.webp");
        fs::copy(pictures.join(&name), assets.join(&name))?;
    }
    for name in ["decoder.js", "index.css", "zurich.webp"] {
        fs::copy(pages.join(name), assets.join(name))?;
    }

    // For the progress bar: a compressed download doesn't say its length.
    let size = fs::metadata(&binary)?.len();
    let folder = hash(&assets)?;
    let dist = root.join("dist");
    empty(&dist)?;
    fs::rename(&assets, dist.join(&folder))?;
    let page = fs::read_to_string(pages.join("index.html"))?;
    let page = page.replace("{{wasm}}", &size.to_string());
    fs::write(dist.join("index.html"), page.replace("{{assets}}", &folder).replace("{{prompt}}", &escape(&prompt)))?;
    fs::write(dist.join("join.md"), &prompt)?;
    fs::write(dist.join("llms.txt"), LLMS)?;
    for name in ["icon.svg", "overpass.woff2"] {
        fs::copy(pages.join(name), dist.join(name))?;
    }
    println!("dist/ is ready, assets in {folder}");
    Ok(())
}

const LLMS: &str = "\
# many.town

> One 3D copy of the real world that games, simulations and other software may use freely, merged from towns that \
many people rebuilt with their own AI agents.

To bring the project you are working in to the map, follow join.md. It is written for you. Only your user can state \
authorship, licence and consent, and nothing may be published before they agree.

- [join.md](join.md): the prompt, with the package format
- [Source](https://github.com/denysvitali/many-town): the checker, the plan and the design
";

/// What authors paste: PROMPT.md below its first line.
fn prompt(file: &str) -> Result<String> {
    let (_, prompt) = file.split_once("\n---\n").ok_or("PROMPT.md has no line that starts the prompt")?;
    Ok(format!("{}\n", prompt.trim()))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Builds the map page. Returns its WebAssembly and fsdviz's folder of
/// pictures, from the same checkout Cargo built it from.
fn compile(root: &Path) -> Result<(PathBuf, PathBuf)> {
    let target = "wasm32-unknown-unknown";
    run(Command::new("cargo")
        .current_dir(root)
        .args(["rustc", "--locked", "--release", "-p", "map-page", "--lib"])
        .args(["--crate-type", "cdylib", "--target", target]))?;
    let out = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--locked", "--format-version", "1", "--filter-platform", target])
        .stderr(std::process::Stdio::inherit())
        .output()?;
    let all: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let explorer = all["packages"]
        .as_array()
        .and_then(|p| p.iter().find(|p| p["name"] == "map-explorer"))
        .and_then(|p| p["manifest_path"].as_str())
        .ok_or("cargo doesn't know map-explorer")?;
    let target_folder = Path::new(all["target_directory"].as_str().ok_or("cargo has no target folder")?);
    // <fsdviz>/crates/map-explorer/Cargo.toml
    let fsdviz = Path::new(explorer).ancestors().nth(3).ok_or("map-explorer lies elsewhere")?;
    Ok((target_folder.join(target).join("release/map_page.wasm"), fsdviz.join("assets/landscape")))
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
    let mut files: Vec<PathBuf> = fs::read_dir(folder)?.map(|e| Ok(e?.path())).collect::<Result<_>>()?;
    files.sort();
    let mut hasher = DefaultHasher::new();
    for file in files {
        hasher.write(file.file_name().unwrap_or_default().as_encoded_bytes());
        hasher.write(&fs::read(&file)?);
    }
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
    fn the_prompt_cannot_end_its_page() {
        assert_eq!(escape("</pre> & <name>"), "&lt;/pre&gt; &amp; &lt;name&gt;");
    }
}
