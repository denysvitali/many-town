//! The objects the map shows, for the site: `objects.json` and a picture of each.
//!
//! The models themselves stay where their authors published them. The list
//! names each at the commit that was checked.
use crate::blend::{BlendResult, ModelBase, ResolvedFeature, ResolvedModel};
use crate::geo::Plane;
use crate::glb;
use crate::render::{portrait, PORTRAIT_FROM};
use crate::rules::MAX_TRIANGLES;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Where a package came from: `https://github.com/<owner>/<name>` and the commit.
pub struct Origin {
    pub repository: String,
    pub commit: String,
}

/// Reads the `towns.json` of `.github/fetch-towns.sh`.
pub fn origins(towns: &Value) -> Result<BTreeMap<String, Origin>, String> {
    let all = towns.as_array().ok_or("towns.json: not a list")?;
    all.iter()
        .map(|t| {
            let text = |key| t[key].as_str().map(str::to_owned).ok_or(format!("towns.json: a town without \"{key}\""));
            Ok((text("id")?, Origin { repository: text("repository")?, commit: text("commit")? }))
        })
        .collect()
}

/// Writes `objects.json` and a picture of each into `out/objects`. Returns how many there are.
///
/// An object's id is that of its feature, which stays the same in later
/// uploads: links to the object rely on it. It may be any text, so the
/// picture is named after the file.
pub fn write(blended: &BlendResult, origins: &BTreeMap<String, Origin>, out: &Path) -> Result<usize, String> {
    let pictures = out.join("objects");
    fs::create_dir_all(&pictures).map_err(|e| format!("{}: {e}", pictures.display()))?;
    let mut taken = BTreeSet::new();
    let mut work = Vec::new();
    for feature in &blended.features {
        let Some(model) = feature.model.as_ref().filter(|_| !feature.gone) else { continue };
        let origin = origins.get(&model.package).ok_or(format!("towns.json lacks \"{}\"", model.package))?;
        let (place, stem) = place_of(model);
        let mut picture = stem.clone();
        for n in 2.. {
            if taken.insert(picture.clone()) {
                break;
            }
            picture = format!("{stem}-{n}");
        }
        work.push((feature, model, origin, place, stem, picture));
    }
    let list = spread(&work, |(feature, model, origin, place, stem, picture)| {
        let path = model.package_folder.join(&model.file);
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (shape, maps) =
            glb::read_for_viewer(&bytes, MAX_TRIANGLES).map_err(|e| format!("{}: {e}", path.display()))?;
        portrait(&shape, &maps, model.heading, &pictures.join(format!("{picture}.png")))?;
        let size = Size::of(&shape, model.heading);
        let ground = ground(blended, feature, model);
        Ok(json!({
            "id": feature.id,
            "picture": picture,
            "name": feature.claims.get("name").and_then(|c| c.value.as_str()).map_or_else(|| title(stem), str::to_owned),
            "kind": feature.kind,
            "place": place,
            "at": feature.at,
            "size": size.metres().map(|m| (m * 10.0).round() / 10.0),
            "link": size.link(model.at, ground),
            "model": format!("{}/{}/{}", origin.repository.replace("://github.com/", "://raw.githubusercontent.com/"), origin.commit, model.file),
            "heading": model.heading,
            "bytes": bytes.len(),
            "triangles": shape.triangles.len(),
            "credit": model.credit,
            "url": model.project_url,
            "licence": model.licence,
            "evidence": model.evidence,
            "observed": model.observed,
        }))
    })?;
    let path = out.join("objects.json");
    fs::write(&path, serde_json::to_string_pretty(&list).expect("JSON"))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(list.len())
}

/// Draws on all processors. Results keep the order of the list, and of several errors the first counts.
fn spread<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> Result<R, String> + Sync) -> Result<Vec<R>, String> {
    let next = AtomicUsize::new(0);
    let run = || {
        let mut done = Vec::new();
        while let Some((i, item)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, items.get(i)?))) {
            done.push((i, work(item)));
        }
        done
    };
    let threads = thread::available_parallelism().map_or(1, usize::from).min(items.len());
    let mut all: Vec<_> = thread::scope(|scope| {
        let started: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
        started.into_iter().flat_map(|t| t.join().expect("drawing a portrait")).collect()
    });
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, result)| result).collect()
}

/// The place and the name in `models/<country>/<region>/<location>/<poi>.glb`
/// or `models/<country>/<location>/<poi>.glb`, else the package's place.
fn place_of(model: &ResolvedModel) -> (String, String) {
    let parts: Vec<&str> = model.file.trim_end_matches(".glb").split('/').collect();
    let place = match parts.as_slice() {
        ["models", _, _, loc, _] => *loc,
        ["models", _, loc, _] => *loc,
        _ => model.package.rsplit('/').next().unwrap_or_default(),
    };
    (place.to_ascii_lowercase(), parts.last().unwrap_or(&"object").to_ascii_lowercase())
}

fn title(slug: &str) -> String {
    let text = slug.replace(['-', '_'], " ");
    let mut letters = text.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The height of the ground a model stands on, or that of the nearest one that says so.
fn ground(blended: &BlendResult, feature: &ResolvedFeature, model: &ResolvedModel) -> Option<f64> {
    if let ModelBase::SeaLevel { height, .. } = model.base {
        return Some(height);
    }
    let plane = Plane::new(feature.at[0], feature.at[1]);
    let near = blended.features.iter().filter_map(|f| match f.model.as_ref()?.base {
        ModelBase::SeaLevel { height, .. } => {
            let [e, n] = plane.metres(f.at[0], f.at[1]);
            Some((e.hypot(n), height)).filter(|(far, _)| *far < 1000.0)
        }
        ModelBase::Ground => None,
    });
    near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, height)| height)
}

/// A model's box: least and most metres east, up and south of its place.
struct Size([[f64; 2]; 3]);

impl Size {
    fn of(shape: &glb::Shape, heading: f64) -> Self {
        let (sin, cos) = heading.to_radians().sin_cos();
        let mut size = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
        for [x, y, z] in shape.triangles.iter().flatten() {
            for (range, v) in size.iter_mut().zip([x * cos - z * sin, *y, x * sin + z * cos]) {
                *range = [range[0].min(v), range[1].max(v)];
            }
        }
        Self(size)
    }

    /// West to east, south to north, and up from the ground.
    fn metres(&self) -> [f64; 3] {
        let [x, y, z] = self.0;
        [x[1] - x[0], z[1] - z[0], y[1] - y[0].max(0.0)]
    }

    /// A camera on the map that sees all of it from where [`portrait`] does.
    fn link(&self, at: [f64; 2], ground: Option<f64>) -> String {
        let [x, y, z] = self.0;
        let [w, d, h] = self.metres();
        let far = 1.3 * w.hypot(d).hypot(h) + 15.0;
        let ([sa, ca], [se, ce]) = (
            [PORTRAIT_FROM[0].to_radians().sin(), PORTRAIT_FROM[0].to_radians().cos()],
            [PORTRAIT_FROM[1].to_radians().sin(), PORTRAIT_FROM[1].to_radians().cos()],
        );
        let east = (x[0] + x[1]) / 2.0 + far * ce * sa;
        let south = (z[0] + z[1]) / 2.0 + far * ce * ca;
        let [lat, lon] = Plane::new(at[0], at[1]).degrees(east, -south);
        let (heading, pitch) = (360.0 - PORTRAIT_FROM[0], -PORTRAIT_FROM[1]);
        // Without a height the map puts the camera on the street.
        let up = ground.map_or("-".to_owned(), |g| format!("{:.1}", g + (y[0].max(0.0) + y[1]) / 2.0 + far * se));
        let pitch = if ground.is_some() { pitch } else { 5.0 };
        format!("#{lat:.7},{lon:.7},{up},{heading:.1},{pitch:.1}")
    }
}
