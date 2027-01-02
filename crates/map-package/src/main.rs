use map_package::blend::{blend, PackageInput};
use map_package::compile::{needed_extracts, plan_world};
use map_package::rules::MATERIALS;
use map_package::towns::{discover, parse_decisions, unpack_tar_gz, Pin};
use map_package::{catalogue, check, regions, render};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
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
        ["extracts", packages, index] => done(run_extracts(packages, index)),
        ["plan", packages, index, md5s, times, out] => done(run_plan(packages, index, md5s, times, out)),
        ["catalogue", packages, towns, out] => done(run_catalogue(packages, towns, out)),
        _ => {
            println!(
                "many-town check [folder]              checks a package, offline\n\
                 many-town render [folder|glb] [out]   renders city and object PNG previews\n\
                 many-town materials                   lists the shared materials\n\
                 many-town towns [root]                discovers and checks towns/**/*.toml\n\
                 many-town unpack <tar.gz> <out>       unpacks a package archive safely\n\
                 \n\
                 In a checkout of many-town, with its towns/, regions/ and decisions.toml:\n\
                 many-town extracts <pkgs> <index.json>  lists the OSM extracts a plan needs\n\
                 many-town plan <pkgs> <index.json> <md5.json> <times.json> <out>\n\
                 many-town catalogue <pkgs> <towns.json> <out>  lists and draws the map's objects"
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

fn done(result: Result<(), String>) -> ExitCode {
    result.map_or_else(|e| fail(&e), |()| ExitCode::SUCCESS)
}

/// Our own towns are those that may follow a branch.
fn packages(base: &str) -> Result<Vec<PackageInput>, String> {
    let ours =
        discover(Path::new("."))?.into_iter().filter(|t| matches!(t.pin, Pin::Branch(_))).map(|t| t.id).collect();
    let mut out = Vec::new();
    collect(Path::new(base), "", &ours, &mut out)?;
    Ok(out)
}

fn collect(base: &Path, prefix: &str, ours: &BTreeSet<String>, out: &mut Vec<PackageInput>) -> Result<(), String> {
    if base.join("manifest.json").is_file() {
        let id = match prefix.trim_end_matches('/') {
            "" => base.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            id => id.to_owned(),
        };
        out.push(PackageInput { ours: ours.contains(&id), id, folder: base.to_path_buf() });
        return Ok(());
    }
    for entry in fs::read_dir(base).map_err(|e| format!("{}: {e}", base.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", base.display()))?;
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            collect(&entry.path(), &format!("{prefix}{name}/"), ours, out)?;
        }
    }
    Ok(())
}

fn load<T: serde::de::DeserializeOwned>(file: &str) -> Result<T, String> {
    let bytes = fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{file}: {e}"))
}

fn run_extracts(packages_dir: &str, index: &str) -> Result<(), String> {
    let blended = blend(&packages(packages_dir)?, &BTreeMap::new())?;
    for url in needed_extracts(&blended, &load(index)?, &regions::read(Path::new("regions"))?)? {
        println!("{url}");
    }
    Ok(())
}

/// What a person decided.
fn decisions() -> Result<BTreeMap<String, String>, String> {
    parse_decisions(&fs::read_to_string("decisions.toml").map_err(|e| format!("decisions.toml: {e}"))?)
}

fn run_catalogue(packages_dir: &str, towns: &str, out: &str) -> Result<(), String> {
    let blended = blend(&packages(packages_dir)?, &decisions()?)?;
    let n = catalogue::write(&blended, &catalogue::origins(&load(towns)?)?, Path::new(out))?;
    println!("{n} objects in {}", clean(out));
    Ok(())
}

fn run_plan(packages_dir: &str, index: &str, md5s: &str, times: &str, out: &str) -> Result<(), String> {
    let decisions = decisions()?;
    let blended = blend(&packages(packages_dir)?, &decisions)?;
    let standing = regions::read(Path::new("regions"))?;
    let plan = plan_world(&blended, &load(index)?, &load(md5s)?, &decisions, &standing, &load(times)?, Path::new(out))?;
    println!("{}", plan.to_json());
    Ok(())
}
