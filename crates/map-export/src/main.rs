use map_export::glb::ElevationMode;
use map_export::store::{Bbox, Store, StoreSpec, DEFAULT_URL};
use map_export::{export_area, ExportFormat, ExportRequest};
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() {
    eprintln!(
        "many-town-export <glb|tiles3d|geoparquet|all> [options]\n\
         \n\
         Area (required, choose one):\n\
           --lat <deg> --lon <deg> --radius <m>     square area around a point (default radius 250 m)\n\
           --bbox <south,west,north,east>           WGS84 bounding box in degrees\n\
         \n\
         Source (default: {DEFAULT_URL}):\n\
           --store <dir>                            local map store folder (channels/, snapshots/, objects/)\n\
           --url <https://...>                      remote map store or .fsdmap channel URL\n\
           --cache <dir>                            optional disk cache for remote downloads\n\
           --channel <name>                         channel name (default: rolling)\n\
         \n\
         Output:\n\
           --out <dir>                              output directory (default: many-town-export)\n\
           --elevation <ground|sea>                 vertical zero for GLB (default: ground)\n\
           --zoom <14|16>                           render tile zoom for GLB (default: 16)\n\
           --no-clip                                keep full tiles instead of clipping to the area\n\
           --no-props                               omit stylized prop proxy geometry in GLB"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) || args[0] == "help" {
        usage();
        return ExitCode::from(u8::from(args.is_empty()));
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let format = match args[0].as_str() {
        "glb" | "gltf" => ExportFormat::Glb,
        "tiles3d" | "3dtiles" => ExportFormat::Tiles3d,
        "geoparquet" | "parquet" => ExportFormat::GeoParquet,
        "all" => ExportFormat::All,
        other => return Err(format!("unknown export format '{other}' (expected glb, tiles3d, geoparquet, or all)")),
    };

    let mut lat: Option<f64> = None;
    let mut lon: Option<f64> = None;
    let mut radius: f64 = 250.0;
    let mut bbox_arg: Option<String> = None;
    let mut store_dir: Option<PathBuf> = None;
    let mut url: Option<String> = None;
    let mut cache: Option<PathBuf> = None;
    let mut channel = String::from("rolling");
    let mut out_dir = PathBuf::from("many-town-export");
    let mut elevation = ElevationMode::Ground;
    let mut zoom: u8 = 16;
    let mut clip = true;
    let mut include_props = true;

    let mut i = 1;
    let next = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i).cloned().ok_or_else(|| format!("{flag} requires a value"))
    };
    while i < args.len() {
        match args[i].as_str() {
            "--lat" => lat = Some(next(&mut i, "--lat")?.parse().map_err(|_| "invalid --lat")?),
            "--lon" => lon = Some(next(&mut i, "--lon")?.parse().map_err(|_| "invalid --lon")?),
            "--radius" => radius = next(&mut i, "--radius")?.parse().map_err(|_| "invalid --radius")?,
            "--bbox" => bbox_arg = Some(next(&mut i, "--bbox")?),
            "--store" => store_dir = Some(PathBuf::from(next(&mut i, "--store")?)),
            "--url" => url = Some(next(&mut i, "--url")?),
            "--cache" => cache = Some(PathBuf::from(next(&mut i, "--cache")?)),
            "--channel" => channel = next(&mut i, "--channel")?,
            "--out" => out_dir = PathBuf::from(next(&mut i, "--out")?),
            "--elevation" => {
                elevation = match next(&mut i, "--elevation")?.as_str() {
                    "ground" => ElevationMode::Ground,
                    "sea" => ElevationMode::Sea,
                    v => return Err(format!("invalid --elevation '{v}' (expected ground or sea)")),
                }
            }
            "--zoom" => {
                zoom = next(&mut i, "--zoom")?.parse().map_err(|_| "invalid --zoom")?;
                if zoom != 14 && zoom != 16 {
                    return Err(format!("--zoom must be 14 or 16, got {zoom}"));
                }
            }
            "--no-clip" => clip = false,
            "--no-props" => include_props = false,
            flag => return Err(format!("unknown argument '{flag}'")),
        }
        i += 1;
    }

    let bbox = if let Some(b) = bbox_arg {
        let parts: Vec<f64> =
            b.split(',').map(|s| s.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|_| "invalid --bbox")?;
        let [s, w, n, e] = parts.as_slice() else { return Err("--bbox needs 4 numbers: south,west,north,east".into()) };
        Bbox::from_swne(*s, *w, *n, *e)?
    } else if let (Some(lat), Some(lon)) = (lat, lon) {
        Bbox::around(lat, lon, radius)?
    } else {
        return Err("specify either --lat/--lon or --bbox".into());
    };

    let spec = match store_dir {
        Some(dir) => StoreSpec::Folder(dir),
        None => StoreSpec::Remote { url: url.unwrap_or_else(|| DEFAULT_URL.to_owned()), cache },
    };
    let mut store = Store::open(&spec)?;
    let report = export_area(
        &mut store,
        &ExportRequest { format, bbox, channel, zoom, elevation, include_props, clip },
        &out_dir,
    )?;
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    Ok(())
}
