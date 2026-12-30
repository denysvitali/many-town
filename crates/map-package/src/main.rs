use map_package::blend::{blend, PackageInput};
use map_package::compile::{needed_extracts, plan_world};
use map_package::rules::MATERIALS;
use map_package::towns::{discover, parse_decisions, unpack_tar_gz, Pin};
use map_package::{catalogue, check, render};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::{path::Path, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["materials"] => {
            for (name, about) in MATERIALS {
                println!("{name:<12} {about}");
            }
            ExitCode::SUCCESS
        }
        ["check"] => run_check("map-package"),
        ["check", folder] => run_check(folder),
        ["render"] => run_render("map-package", "render"),
        ["render", input] => run_render(input, "render"),
        ["render", input, out] => run_render(input, out),
        ["towns"] => run_towns("."),
        ["towns", root] => run_towns(root),
        ["unpack", archive, out] => run_unpack(archive, out),
        ["extracts", packages_dir, geofabrik_json] => run_extracts(packages_dir, geofabrik_json),
        ["plan", packages_dir, geofabrik_json, md5s_json, out_dir] => {
            run_plan(packages_dir, geofabrik_json, md5s_json, None, out_dir)
        }
        ["plan", packages_dir, geofabrik_json, md5s_json, "--decisions", decisions_toml, out_dir] => {
            run_plan(packages_dir, geofabrik_json, md5s_json, Some(decisions_toml), out_dir)
        }
        ["catalogue", packages_dir, towns_json, decisions_toml, out_dir] => {
            run_catalogue(packages_dir, towns_json, decisions_toml, out_dir)
        }
        _ => {
            println!(
                "many-town check [folder]              checks a package, offline\n\
                 many-town render [folder|glb] [out]   renders city and object PNG previews\n\
                 many-town materials                   lists the shared materials\n\
                 many-town towns [root]                discovers and checks towns/**/*.toml\n\
                 many-town unpack <tar.gz> <out>       unpacks a package archive safely\n\
                 many-town extracts <pkgs> <index.json>  lists the OSM extracts a plan needs\n\
                 many-town plan <pkgs> <index.json> <md5.json> [--decisions <file>] <out>\n\
                 many-town catalogue <pkgs> <towns.json> <decisions> <out>  lists and draws the map's objects"
            );
            ExitCode::from(u8::from(!args.is_empty()))
        }
    }
}

/// Text of a hostile package must not steer the terminal or a CI log.
fn clean(s: &str) -> String {
    s.replace(|c: char| c.is_control(), "\u{fffd}")
}

fn fail(msg: &str) -> ExitCode {
    eprintln!("ERROR    {}", clean(msg));
    ExitCode::FAILURE
}

fn run_check(folder: &str) -> ExitCode {
    let report = check(Path::new(folder));
    for w in &report.warnings {
        println!("warning  {}", clean(w));
    }
    for e in &report.errors {
        println!("ERROR    {}", clean(e));
    }
    println!("{}", report.summary);
    if report.errors.is_empty() {
        println!("Ready. Nothing has been uploaded.");
        ExitCode::SUCCESS
    } else {
        println!("{} to repair, then run this again.", report.errors.len());
        ExitCode::FAILURE
    }
}

fn run_render(input: &str, out: &str) -> ExitCode {
    match render(Path::new(input), Path::new(out)) {
        Ok(summary) => {
            for img in &summary.images {
                println!("wrote {}", clean(&img.display().to_string()));
            }
            println!(
                "Rendered {} object(s) and {} city view(s){}.",
                summary.objects,
                summary.cities,
                if summary.skipped > 0 { format!(" ({} skipped)", summary.skipped) } else { String::new() }
            );
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

fn run_towns(root: &str) -> ExitCode {
    match discover(Path::new(root)) {
        Ok(towns) => {
            let out: Vec<_> = towns
                .iter()
                .map(|t| {
                    let (key, pin) = match &t.pin {
                        Pin::Commit(sha) => ("commit", sha),
                        Pin::Branch(name) => ("branch", name),
                    };
                    json!({ "id": t.id, "repository": t.repository, key: pin })
                })
                .collect();
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

fn run_unpack(archive: &str, out: &str) -> ExitCode {
    let bytes = match fs::read(archive) {
        Ok(b) => b,
        Err(e) => return fail(&format!("{archive}: {e}")),
    };
    match unpack_tar_gz(&bytes, Path::new(out)) {
        Ok(n) => {
            println!("Unpacked {n} package file(s) into {}", clean(out));
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

fn collect_package_dirs(base: &Path, prefix: &str, out: &mut Vec<PackageInput>) -> Result<(), String> {
    if !base.exists() {
        return Ok(());
    }
    if base.join("manifest.json").is_file() {
        let id = if prefix.is_empty() {
            base.file_name().unwrap_or_default().to_string_lossy().into_owned()
        } else {
            prefix.trim_end_matches('/').to_owned()
        };
        out.push(PackageInput { id, folder: base.to_path_buf() });
        return Ok(());
    }
    for entry in fs::read_dir(base).map_err(|e| format!("{}: {e}", base.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", base.display()))?;
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            collect_package_dirs(&entry.path(), &format!("{prefix}{name}/"), out)?;
        }
    }
    Ok(())
}

fn run_extracts(packages_dir: &str, geofabrik_json: &str) -> ExitCode {
    let mut pkgs = Vec::new();
    if let Err(e) = collect_package_dirs(Path::new(packages_dir), "", &mut pkgs) {
        return fail(&e);
    }
    let index: Value = match fs::read(geofabrik_json)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(e) => return fail(&format!("{geofabrik_json}: {e}")),
    };
    match blend(&pkgs, &BTreeMap::new()).and_then(|b| needed_extracts(&b, &index)) {
        Ok(urls) => {
            for url in urls {
                println!("{url}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

fn read_decisions(file: Option<&str>) -> Result<BTreeMap<String, String>, String> {
    match file.filter(|path| Path::new(path).is_file()) {
        Some(path) => parse_decisions(&fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?),
        None => Ok(BTreeMap::new()),
    }
}

fn run_catalogue(packages_dir: &str, towns_json: &str, decisions_toml: &str, out_dir: &str) -> ExitCode {
    let write = || {
        let mut pkgs = Vec::new();
        collect_package_dirs(Path::new(packages_dir), "", &mut pkgs)?;
        let blended = blend(&pkgs, &read_decisions(Some(decisions_toml))?)?;
        let towns = fs::read(towns_json).map_err(|e| e.to_string());
        let towns = towns.and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()));
        let towns = towns.map_err(|e| format!("{towns_json}: {e}"))?;
        catalogue::write(&blended, &catalogue::origins(&towns)?, Path::new(out_dir))
    };
    match write() {
        Ok(n) => {
            println!("{n} objects in {}", clean(out_dir));
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

fn run_plan(
    packages_dir: &str,
    geofabrik_json: &str,
    md5s_json: &str,
    decisions_file: Option<&str>,
    out_dir: &str,
) -> ExitCode {
    let mut pkgs = Vec::new();
    if let Err(e) = collect_package_dirs(Path::new(packages_dir), "", &mut pkgs) {
        return fail(&e);
    }
    let decisions = match read_decisions(decisions_file) {
        Ok(d) => d,
        Err(e) => return fail(&e),
    };
    let geo_val: Value = match fs::read(geofabrik_json)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(e) => return fail(&format!("{geofabrik_json}: {e}")),
    };
    let md5_map: BTreeMap<String, String> = match fs::read(md5s_json)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(m) => m,
        Err(e) => return fail(&format!("{md5s_json}: {e}")),
    };
    let blended = match blend(&pkgs, &decisions) {
        Ok(b) => b,
        Err(e) => return fail(&e),
    };
    match plan_world(&blended, &geo_val, &md5_map, &decisions, Path::new(out_dir)) {
        Ok(plan) => {
            println!("{}", plan.to_json());
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}
