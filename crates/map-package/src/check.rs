use crate::geo::{area, bounds, inside, Plane};
use crate::{glb, rules::*, site};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

/// `errors` keep a package out. `warnings` are for a person to look at.
#[derive(Debug, Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub summary: Summary,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub features: usize,
    pub models: usize,
    pub triangles: usize,
    pub claims: usize,
    pub sources: usize,
    pub evidence: BTreeMap<String, usize>,
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { features, models, triangles, claims, sources, evidence } = self;
        let all = json!({
            "features": features, "models": models, "triangles": triangles,
            "claims": claims, "sources": sources, "evidence": evidence,
        });
        write!(f, "{all}")
    }
}

/// The outer ring in metres, then the courtyards.
type Outline = [Vec<[f64; 2]>];

/// Checks the package in a folder.
pub fn check(folder: &Path) -> Report {
    let mut check = Check { folder, ..Check::default() };
    if let Err(stop) = check.run() {
        check.report.errors.push(stop);
    }
    check.report
}

struct Source {
    own: bool,
    method: bool,
    used: bool,
}

struct Check<'a> {
    folder: &'a Path,
    report: Report,
    /// Plain files that belong in a package, and their sizes.
    files: BTreeMap<String, u64>,
    sources: BTreeMap<String, Source>,
    ids: HashSet<String>,
    shown: BTreeSet<String>,
}

impl Default for Check<'_> {
    fn default() -> Self {
        Self {
            folder: Path::new(""),
            report: Report::default(),
            files: BTreeMap::new(),
            sources: BTreeMap::new(),
            ids: HashSet::new(),
            shown: BTreeSet::new(),
        }
    }
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.trim().is_empty())
}

fn is_date(v: &Value) -> bool {
    let Some(parts) = v.as_str().map(|s| s.split('-').collect::<Vec<_>>()) else { return false };
    let part = |i: usize, digits: usize, from: u32, to: u32| {
        parts.get(i).is_none_or(|p: &&str| {
            p.len() == digits
                && p.bytes().all(|b| b.is_ascii_digit())
                && p.parse().is_ok_and(|n: u32| (from..=to).contains(&n))
        })
    };
    parts.len() <= 3 && part(0, 4, 0, 9999) && part(1, 2, 1, 12) && part(2, 2, 1, 31)
}

fn place(v: &Value) -> Option<[f64; 2]> {
    let [lat, lon] = v.as_array()?.as_slice() else { return None };
    let (lat, lon) = (lat.as_f64()?, lon.as_f64()?);
    (lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some([lat, lon])
}

fn is_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn is_model_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("models/").and_then(|n| n.strip_suffix(".glb")) else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    (1..=4).contains(&parts.len()) && parts.iter().all(|p| is_segment(p))
}

/// "osm:way/123": a lower-case register, then its ID without spaces.
fn is_link(v: &Value) -> bool {
    v.as_str().and_then(|s| s.split_once(':')).is_some_and(|(register, id)| {
        register.starts_with(|c: char| c.is_ascii_lowercase())
            && register.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            && !id.is_empty()
            && !id.contains(char::is_whitespace)
    })
}

impl Check<'_> {
    fn error(&mut self, text: impl Into<String>) {
        self.report.errors.push(text.into());
    }

    fn warn(&mut self, text: impl Into<String>) {
        self.report.warnings.push(text.into());
    }

    /// An error of its own ends the check: nothing after it could be trusted.
    fn run(&mut self) -> Result<(), String> {
        self.list("", 0).map_err(|_| format!("{}: no such folder", self.folder.display()))?;
        if self.files.values().sum::<u64>() > MAX_TOTAL {
            return Err("the package is over 500 MB. Split it by district".into());
        }
        self.manifest()?;
        self.features()?;
        if self.report.summary.features == 0 {
            self.error("features.jsonl: empty");
        }
        let unused: Vec<String> =
            self.files.keys().filter(|f| f.starts_with("models/") && !self.shown.contains(*f)).cloned().collect();
        for f in unused {
            self.warn(format!("{f}: no feature uses it"));
        }
        let idle: Vec<String> = self.sources.iter().filter(|(_, s)| !s.used).map(|(id, _)| id.clone()).collect();
        self.report.summary.sources = self.sources.len() - idle.len();
        for id in idle {
            self.warn(format!("manifest.json: source \"{id}\" is never used"));
        }
        Ok(())
    }

    fn list(&mut self, inside: &str, depth: usize) -> std::io::Result<usize> {
        let mut found = 0usize;
        for entry in fs::read_dir(self.folder.join(inside))? {
            let entry = entry?;
            let seg = entry.file_name().to_string_lossy().into_owned();
            let name = format!("{inside}{seg}");
            // Neither follows links.
            let (kind, size) = (entry.file_type()?, entry.metadata()?.len());
            if kind.is_dir()
                && ((inside.is_empty() && seg == "models")
                    || (inside.starts_with("models/") && depth < 4 && is_segment(&seg)))
            {
                let sub = self.list(&format!("{name}/"), depth + 1)?;
                if sub == 0 && inside.starts_with("models/") {
                    self.error(format!(
                        "{name}: only manifest.json, features.jsonl and models/**/*.glb belong in a package"
                    ));
                }
                found += sub;
            } else if kind.is_file() && (name == "manifest.json" || name == "features.jsonl" || is_model_name(&name)) {
                self.files.insert(name, size);
                found += 1;
            } else {
                self.error(format!(
                    "{name}: only manifest.json, features.jsonl and models/**/*.glb belong in a package"
                ));
            }
        }
        Ok(found)
    }

    fn manifest(&mut self) -> Result<(), String> {
        let size = self.files.get("manifest.json").ok_or("manifest.json: missing")?;
        if *size > MAX_MANIFEST {
            return Err("manifest.json: over 1 MB".into());
        }
        let bytes = fs::read(self.folder.join("manifest.json")).map_err(|e| format!("manifest.json: {e}"))?;
        let manifest: Value = serde_json::from_slice(&bytes).map_err(|e| format!("manifest.json: not JSON: {e}"))?;
        if !manifest.is_object() {
            return Err("manifest.json: not an object".into());
        }
        if manifest["format"] != FORMAT {
            self.error(format!("manifest.json: \"format\" must be {FORMAT}"));
        }
        if text(&manifest["project"]["name"]).is_none() {
            self.error("manifest.json: \"project.name\" is missing");
        }
        if text(&manifest["project"]["credit"]).is_none() {
            self.error("manifest.json: \"project.credit\" is missing. Ask the author under which name they want to be credited");
        }
        let yes = &manifest["confirmed"];
        let licensed = yes["licence"].as_str().is_some_and(|l| MODEL_LICENCES.contains(&l));
        if text(&yes["by"]).is_none() || !is_date(&yes["date"]) || yes["own_work"] != true || !licensed {
            self.error(format!(
                "manifest.json: \"confirmed\" needs {{\"by\", \"date\", \"own_work\": true, \"licence\": \"{}\"}}. \
                 Only the author can say this. Ask them, never fill it in yourself",
                MODEL_LICENCES.join("\" or \"")
            ));
        }
        let sources = manifest["sources"].as_array().map_or(&[][..], Vec::as_slice);
        if sources.is_empty() {
            self.error("manifest.json: \"sources\" is empty. List where every fact and model comes from, also the author's own work");
        }
        for (i, source) in sources.iter().enumerate() {
            self.source(i, source);
        }
        Ok(())
    }

    fn source(&mut self, i: usize, s: &Value) {
        let (Some(id), Some(name)) = (text(&s["id"]), text(&s["name"])) else {
            return self.error(format!("manifest.json: source {i}: needs \"id\" and \"name\""));
        };
        let at = format!("manifest.json: source \"{id}\"");
        let own = s["own"] == true;
        let source = Source { own, method: text(&s["method"]).is_some(), used: false };
        if self.sources.insert(id.into(), source).is_some() {
            self.error(format!("{at}: listed twice"));
        }
        if let Some(why) = closed(&format!("{name} {}", s["url"].as_str().unwrap_or_default())) {
            self.error(format!("{at}: {why}. Leave out what came from it"));
        }
        let licence = s["licence"].as_str().unwrap_or_default();
        if is_other_licence(licence) {
            self.warn(format!("{at}: a person will read its terms"));
            if text(&s["licence_url"]).is_none() {
                self.error(format!("{at}: \"licence_url\" is missing"));
            }
        } else if !CLAIM_LICENCES.contains(&licence) {
            self.error(format!(
                "{at}: licence \"{licence}\" can't be merged. Known: {}, or \"LicenseRef-...\" with \"licence_url\" for open terms of a public office",
                CLAIM_LICENCES.join(", ")
            ));
        }
        if !own && text(&s["url"]).is_none() {
            self.error(format!("{at}: \"url\" is missing. For the author's own work set \"own\": true"));
        }
    }

    fn features(&mut self) -> Result<(), String> {
        if !self.files.contains_key("features.jsonl") {
            return Err("features.jsonl: missing".into());
        }
        let broken = |e| format!("features.jsonl: {e}");
        let mut file = BufReader::new(File::open(self.folder.join("features.jsonl")).map_err(broken)?);
        let mut line = Vec::new();
        for row in 1.. {
            line.clear();
            let size = file.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line).map_err(broken)?;
            if size == 0 {
                break;
            }
            if size > MAX_LINE {
                return Err(format!("features.jsonl:{row}: over 1 MB in one line"));
            }
            if line.trim_ascii().is_empty() {
                continue;
            }
            if self.report.errors.len() > 200 {
                return Err("stopped after 200 errors".into());
            }
            if self.report.summary.features == MAX_FEATURES {
                return Err("more than 200,000 features. Split the package by district".into());
            }
            self.report.summary.features += 1;
            match serde_json::from_slice::<Value>(&line) {
                Ok(f) if f.is_object() => self.feature(row, &f),
                _ => self.error(format!("features.jsonl:{row}: not a JSON object")),
            }
        }
        Ok(())
    }

    fn feature(&mut self, row: usize, f: &Value) {
        let at = match text(&f["id"]) {
            Some(id) => format!("features.jsonl:{row} \"{id}\""),
            None => format!("features.jsonl:{row}"),
        };
        match text(&f["id"]) {
            None => self.error(format!("{at}: \"id\" is missing. Any text that stays the same in later uploads")),
            Some(id) if !self.ids.insert(id.into()) => self.error(format!("{at}: this id is used twice")),
            _ => {}
        }
        if !f["kind"].as_str().is_some_and(|k| KINDS.contains(&k)) {
            self.error(format!("{at}: \"kind\" must be one of {}", KINDS.join(", ")));
        }
        let Some([lat, lon]) = place(&f["at"]) else {
            return self.error(format!("{at}: \"at\" must be [latitude, longitude] in degrees"));
        };
        if lat == 0.0 && lon == 0.0 {
            self.error(format!("{at}: lies at 0, 0 in the Atlantic. The project's own frame was not converted"));
        }
        let plane = Plane::new(lat, lon);
        let ring = self.outline(&at, f, &plane);
        let same = f.get("same").map(|s| s.as_array().filter(|s| s.iter().all(is_link)));
        if same == Some(None) {
            self.error(format!("{at}: \"same\" lists IDs such as \"osm:way/123\" or \"gers:...\""));
        }
        if f["kind"] == "building" && same.flatten().is_none_or(|s| s.is_empty()) {
            self.warn(format!("{at}: no ID in \"same\", so it is matched by its outline alone"));
        }
        if let Some(site) = f.get("site") {
            self.site(&at, site);
        }
        let height = self.claims(&at, f);
        match f.get("model") {
            Some(model) => self.model(&at, model, &plane, ring.as_deref(), height),
            None if f["claims"].as_array().is_none_or(|c| c.is_empty()) && f.get("site").is_none() => {
                self.error(format!("{at}: says nothing: no claims and no model"));
            }
            None => {}
        }
    }

    fn site(&mut self, at: &str, site: &Value) {
        let files = match site::check(site) {
            Ok(files) => files,
            Err(e) => return self.error(format!("{at}: {e}")),
        };
        for file in files {
            // Read each just once, however often it is placed.
            if self.shown.contains(&file) {
                continue;
            }
            let Some(&size) = self.files.get(&file).filter(|_| is_model_name(&file)) else {
                self.error(format!("{at}: \"site\": {file} is not in the package"));
                continue;
            };
            self.shown.insert(file.clone());
            let bytes = if size > MAX_MODEL {
                Err("over 20 MB".into())
            } else {
                fs::read(self.folder.join(&file)).map_err(|e| e.to_string())
            };
            let shape = bytes.and_then(|bytes| glb::read(&bytes, MAX_TRIANGLES));
            match shape {
                Ok(shape) => {
                    self.report.summary.models += 1;
                    self.report.summary.triangles += shape.triangles.len();
                }
                Err(e) => self.error(format!("{file}: {e}")),
            }
        }
    }

    fn outline(&mut self, at: &str, f: &Value, plane: &Plane) -> Option<Vec<Vec<[f64; 2]>>> {
        let Some(outline) = f.get("outline") else {
            if f["kind"] == "building" {
                self.error(format!("{at}: a building needs its \"outline\", from the project's map data"));
            }
            return None;
        };
        match f["outline_source"].as_str() {
            Some(id) => self.cite(at, "outline", id),
            None => self.error(format!("{at}: \"outline_source\" is missing: which source the outline is from")),
        }
        let mut rings = vec![self.ring(at, "outline", outline, plane)?];
        if let Some(holes) = f.get("holes") {
            let Some(holes) = holes.as_array() else {
                self.error(format!("{at}: \"holes\" is a list of rings"));
                return None;
            };
            for hole in holes {
                rings.push(self.ring(at, "holes", hole, plane)?);
            }
        }
        Some(rings)
    }

    fn ring(&mut self, at: &str, name: &str, ring: &Value, plane: &Plane) -> Option<Vec<[f64; 2]>> {
        let places: Option<Vec<_>> = ring.as_array().and_then(|o| o.iter().map(place).collect());
        let Some(places) = places.filter(|p| p.len() >= 3) else {
            self.error(format!("{at}: \"{name}\" needs three or more [latitude, longitude]"));
            return None;
        };
        let ring: Vec<_> = places.iter().map(|[lat, lon]| plane.metres(*lat, *lon)).collect();
        let far = ring.iter().map(|[x, y]| x.hypot(*y)).fold(0.0, f64::max);
        if far > 3000.0 {
            self.error(format!("{at}: its {name} reaches {far:.0} m from \"at\". Are latitude and longitude swapped?"));
            None
        } else if area(&ring).abs() < 0.5 {
            self.error(format!("{at}: its {name} has no area"));
            None
        } else {
            Some(ring)
        }
    }

    /// Marks a source as used, or says that it is unknown.
    fn cite(&mut self, at: &str, what: &str, id: &str) {
        match self.sources.get_mut(id) {
            Some(source) => source.used = true,
            None => self.error(format!("{at}: {what}: source \"{id}\" is not in the manifest")),
        }
    }

    /// Checks all claims and returns the height, if one is claimed.
    fn claims(&mut self, at: &str, f: &Value) -> Option<f64> {
        let claims = f.get("claims")?;
        let Some(claims) = claims.as_array() else {
            self.error(format!("{at}: \"claims\" is a list"));
            return None;
        };
        let mut height = None;
        for c in claims {
            self.report.summary.claims += 1;
            let property = c["property"].as_str().unwrap_or_default();
            let Some((_, words, good)) = PROPERTIES.iter().find(|(name, ..)| *name == property) else {
                let known = PROPERTIES.map(|(name, ..)| name).join(", ");
                self.error(format!("{at}: property \"{property}\" is unknown. Known: {known}"));
                continue;
            };
            if !good.accepts(&c["value"]) {
                self.error(format!("{at}: {property}: {} should be {words}", c["value"]));
            } else if property == "height" {
                height = c["value"].as_f64();
            }
            self.proof(at, property, c);
        }
        height
    }

    fn proof(&mut self, at: &str, what: &str, c: &Value) {
        let evidence = c["evidence"].as_str().unwrap_or_default();
        if EVIDENCE.contains(&evidence) {
            *self.report.summary.evidence.entry(evidence.into()).or_default() += 1;
        } else {
            self.error(format!("{at}: {what}: \"evidence\" must be one of {}", EVIDENCE.join(", ")));
        }
        let id = c["source"].as_str().unwrap_or_default();
        self.cite(at, what, id);
        if let Some(source) = self.sources.get(id) {
            if source.own && !source.method && ["surveyed", "measured", "mapped"].contains(&evidence) {
                self.error(format!(
                    "{at}: {what}: \"{evidence}\" from own work needs a \"method\" at its source, or call it observed, inferred or invented"
                ));
            }
        }
        match c.get("observed") {
            Some(date) if !is_date(date) => {
                self.error(format!("{at}: {what}: \"observed\" is a date such as 2024 or 2024-05-31"));
            }
            None if evidence != "invented" => {
                self.warn(format!("{at}: {what}: no \"observed\" date, so any dated claim wins over it"));
            }
            _ => {}
        }
    }

    fn model(&mut self, at: &str, m: &Value, plane: &Plane, ring: Option<&Outline>, height: Option<f64>) {
        let Some(file) = m["file"].as_str().filter(|f| is_model_name(f)) else {
            return self.error(format!(
                "{at}: \"model.file\" must be models/<name>.glb or models/<country>/<region>/<location>/<poi>.glb"
            ));
        };
        self.report.summary.models += 1;
        self.proof(at, "model", m);
        match m.get("basis").map(|b| b.as_array().map(|b| b.iter().map(Value::as_str).collect::<Option<Vec<_>>>())) {
            None => {}
            Some(Some(Some(ids))) => ids.into_iter().for_each(|id| self.cite(at, "model.basis", id)),
            Some(_) => self.error(format!("{at}: \"model.basis\" is a list of sources")),
        }
        let licence = m["licence"].as_str().unwrap_or_default();
        if !MODEL_LICENCES.contains(&licence) {
            self.error(format!(
                "{at}: model: licence \"{licence}\" can't be used. Models need {}",
                MODEL_LICENCES.join(" or ")
            ));
        }
        let Some([lat, lon]) = place(&m["at"]) else {
            return self.error(format!("{at}: \"model.at\" must be [latitude, longitude] of the model's origin"));
        };
        if !m["heading"].is_number() {
            self.error(format!("{at}: \"model.heading\" is missing: degrees clockwise from north to which the model's -Z points, 0 if it is already aligned"));
        }
        let ground = m["base"] == "ground";
        let above_sea = m["base"]["height"].is_number() && text(&m["base"]["datum"]).is_some();
        if !(ground || above_sea) {
            self.error(format!("{at}: \"model.base\" is \"ground\" if y = 0 is the ground, or {{\"height\", \"datum\"}} for the height of y = 0 above the sea, such as {{\"height\": 408.1, \"datum\": \"LN02\"}}"));
        }
        match self.files.get(file) {
            None => return self.error(format!("{at}: {file} is missing")),
            Some(size) => {
                self.shown.insert(file.into());
                if *size > MAX_MODEL {
                    return self.error(format!("{at}: {file} is over 20 MB"));
                }
            }
        }
        let shape = fs::read(self.folder.join(file))
            .map_err(|e| e.to_string())
            .and_then(|bytes| glb::read(&bytes, MAX_TRIANGLES));
        let shape = match shape {
            Ok(shape) => shape,
            Err(e) => return self.error(format!("{at}: {file}: {e}")),
        };
        self.report.summary.triangles += shape.triangles.len();
        let strange: Vec<_> = shape
            .materials
            .iter()
            .filter(|name| !is_material(name.split('.').next().unwrap_or_default()))
            .map(|name| format!("\"{name}\""))
            .collect();
        if !strange.is_empty() {
            self.error(format!(
                "{at}: {file}: materials {} are not shared ones. Name each after what it is, such as brick or \"brick.red\". See: many-town materials",
                strange.join(", ")
            ));
        }

        // Model axes: x east, y up, z south at heading 0.
        let [ox, oy] = plane.metres(lat, lon);
        let (sin, cos) = m["heading"].as_f64().unwrap_or(0.0).to_radians().sin_cos();
        let flat: Vec<[[f64; 2]; 3]> = shape
            .triangles
            .iter()
            .map(|t| t.map(|[x, _, z]| [ox + x * cos - z * sin, oy - x * sin - z * cos]))
            .collect();
        let heights = shape.triangles.iter().flatten().map(|p| p[1]);
        let (low, high) = heights.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), y| (low.min(y), high.max(y)));
        // What lies below y = 0 is foundation, whatever the base.
        if !(-30.0..=1.0).contains(&low) {
            self.error(format!("{at}: {file}: its lowest point is {low:.1} m from the ground, which is y = 0"));
        }
        if let Some(height) = height.filter(|h| (high - h).abs() > (h * 0.1).max(2.0)) {
            self.error(format!(
                "{at}: {file}: {high:.1} m tall, but \"height\" says {height}. Wrong unit, wrong axis up, or a wrong claim"
            ));
        }
        if let Some(ring) = ring {
            self.fit(at, file, &flat, ring);
        }
    }

    fn fit(&mut self, at: &str, file: &str, model: &[[[f64; 2]; 3]], ring: &Outline) {
        let (outline, own) = overlap(model, ring);
        let [covered, within] = [outline, own].map(|share| (share * 100.0).round());
        if outline < 0.5 {
            let [w, s, e, n] = bounds(model.iter().flatten().copied());
            let [rw, rs, re, rn] = bounds(ring[0].iter().copied());
            self.error(format!(
                "{at}: {file}: covers {covered}% of the outline. Its middle lies {:.1} m east and {:.1} m north of the outline's, \
                 its size is {:.1} × {:.1} m. Check origin, heading, mirrored axes and unit",
                (w + e - rw - re) / 2.0,
                (s + n - rs - rn) / 2.0,
                e - w,
                n - s
            ));
        } else if outline < 0.85 || own < 0.7 {
            self.warn(format!("{at}: {file} covers {covered}% of the outline, and {within}% of it lies inside"));
        }
    }
}

/// Shares of the outline under the model and of the model over the outline, on a grid.
fn overlap(model: &[[[f64; 2]; 3]], rings: &Outline) -> (f64, f64) {
    const N: usize = 96;
    let [x0, y0, x1, y1] = bounds(rings[0].iter().chain(model.iter().flatten()).copied());
    let step = (x1 - x0).max(y1 - y0) / N as f64;
    // A cast saturates below zero.
    let cell = |v: f64, from: f64| (((v - from) / step) as usize).min(N - 1);
    let middle = |i: usize, j: usize| [x0 + (i as f64 + 0.5) * step, y0 + (j as f64 + 0.5) * step];
    let mut roof = vec![false; N * N];
    for t in model.iter().filter(|t| area(*t).abs() > 1e-9) {
        let [w, s, e, n] = bounds(*t);
        for j in cell(s, y0)..=cell(n, y0) {
            for i in cell(w, x0)..=cell(e, x0) {
                roof[j * N + i] = roof[j * N + i] || inside(middle(i, j), t);
            }
        }
    }
    let (mut both, mut outline, mut own) = (0, 0, 0);
    for (k, under) in roof.into_iter().enumerate() {
        let at = middle(k % N, k / N);
        let wanted = inside(at, &rings[0]) && !rings[1..].iter().any(|hole| inside(at, hole));
        outline += usize::from(wanted);
        own += usize::from(under);
        both += usize::from(wanted && under);
    }
    let share = |of: usize| if of == 0 { 0.0 } else { both as f64 / of as f64 };
    (share(outline), share(own))
}
