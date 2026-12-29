use map_package::{check, render, rules::MATERIALS};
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
        _ => {
            println!(
                "many-town check [folder]              checks a package, offline\n\
                 many-town render [folder|glb] [out]   renders city and object PNG previews\n\
                 many-town materials                   lists the shared materials"
            );
            ExitCode::from(u8::from(!args.is_empty()))
        }
    }
}

/// Text of a hostile package must not steer the terminal or a CI log.
fn clean(s: &str) -> String {
    s.replace(|c: char| c.is_control(), "\u{fffd}")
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
        Err(e) => {
            eprintln!("ERROR    {}", clean(&e));
            ExitCode::FAILURE
        }
    }
}
