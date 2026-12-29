use map_package::{check, rules::MATERIALS};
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
        ["check"] => run("map-package"),
        ["check", folder] => run(folder),
        _ => {
            println!(
                "many-town check [folder]   checks a package, offline\n\
                 many-town materials        lists the shared materials"
            );
            ExitCode::from(u8::from(!args.is_empty()))
        }
    }
}

fn run(folder: &str) -> ExitCode {
    let report = check(Path::new(folder));
    // Text of a hostile package must not steer the terminal or a CI log.
    let clean = |s: &str| s.replace(|c: char| c.is_control(), "�");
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
