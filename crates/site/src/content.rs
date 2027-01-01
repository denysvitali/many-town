//! What the pages say about places and objects, as HTML.
//!
//! The names and credits come from packages, which anyone may write: all of
//! it is escaped, and addresses must be of the web.
use map_format::proto::Snapshot;
use map_format::{TileId, UNIT};
pub use object_page::catalogue::escape;
use object_page::catalogue::{Card, Detail};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

/// The z14 map units that exist in the live published snapshot.
pub struct Coverage {
    units: HashSet<(u32, u32)>,
}

impl Coverage {
    pub fn from_snapshot(snapshot: &Snapshot) -> Result<Self, String> {
        let mut units = HashSet::new();
        for region in &snapshot.regions {
            for pair in region.units.chunks_exact(2) {
                units.insert((pair[0], pair[1]));
            }
        }
        if units.is_empty() {
            return Err("live map snapshot has no published units".into());
        }
        Ok(Self { units })
    }

    pub fn globe_units(&self) -> String {
        let mut ids: Vec<_> = self.units.iter().map(|&(x, y)| (y << UNIT) | x).collect();
        ids.sort_unstable();
        ids.iter().map(u32::to_string).collect::<Vec<_>>().join(" ")
    }

    pub fn has_point(&self, lat: f64, lon: f64) -> bool {
        unit_of(lat, lon).is_some_and(|u| self.units.contains(&u))
    }

    pub fn has_link(&self, link: &str) -> bool {
        link_coords(link).is_some_and(|[lat, lon]| self.has_point(lat, lon))
    }

    pub fn has_object(&self, object: &Object) -> bool {
        self.has_point(object.at[0], object.at[1]) && self.has_link(&object.link)
    }
}

fn unit_of(lat: f64, lon: f64) -> Option<(u32, u32)> {
    (lat.is_finite() && lon.is_finite() && lat.abs() <= 85.0 && lon.abs() <= 180.0).then(|| {
        let id = TileId::containing(lat.to_radians(), lon.to_radians(), UNIT);
        (id.x, id.y)
    })
}

fn link_coords(link: &str) -> Option<[f64; 2]> {
    let mut parts = link.trim().trim_start_matches('#').split(',');
    let lat: f64 = parts.next()?.trim().parse().ok()?;
    let lon: f64 = parts.next()?.trim().parse().ok()?;
    (lat.is_finite() && lon.is_finite() && lat.abs() <= 85.0 && lon.abs() <= 180.0).then_some([lat, lon])
}

/// A place with a page of its own, `many.town/<id>/`.
#[derive(Deserialize)]
pub struct Place {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub country: String,
    /// Listed on the home page, see `cities.rs`.
    #[serde(skip)]
    pub city: bool,
    #[serde(default)]
    pub about: String,
    pub start: String,
    #[serde(default)]
    pub scenes: Vec<Scene>,
    #[serde(skip)]
    pub landmark: String,
}

/// A picture in the gallery, which becomes the live map at `link`.
#[derive(Deserialize)]
pub struct Scene {
    /// `scenes/<id>.webp`
    pub id: String,
    name: String,
    link: String,
}

/// An entry of objects.json, see `map_package::catalogue`.
#[derive(Deserialize)]
pub struct Object {
    pub id: String,
    /// `objects/<picture>.png`
    pub picture: String,
    pub name: String,
    pub place: String,
    pub link: String,
    kind: String,
    pub at: [f64; 2],
    size: [f64; 3],
    model: String,
    bytes: f64,
    triangles: u32,
    credit: String,
    url: String,
    licence: String,
    evidence: String,
    observed: Option<String>,
}

/// ASCII case- and diacritic-folded sort key (`Zürich` -> `zurich`).
pub fn sort_key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let folded = match ch {
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'Ç' | 'ç' => 'c',
            'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => 'e',
            'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
            'Ñ' | 'ñ' => 'n',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => 'u',
            'Ý' | 'Ÿ' | 'ý' | 'ÿ' => 'y',
            'ß' => {
                out.push_str("ss");
                continue;
            }
            c => c.to_ascii_lowercase(),
        };
        out.push(folded);
    }
    out
}

pub fn country_name(code: &str) -> String {
    match code.to_ascii_uppercase().as_str() {
        "AT" => "Austria".into(),
        "AU" => "Australia".into(),
        "BE" => "Belgium".into(),
        "BR" => "Brazil".into(),
        "CA" => "Canada".into(),
        "CH" => "Switzerland".into(),
        "CN" => "China".into(),
        "CZ" => "Czechia".into(),
        "DE" => "Germany".into(),
        "DK" => "Denmark".into(),
        "ES" => "Spain".into(),
        "FI" => "Finland".into(),
        "FR" => "France".into(),
        "GB" | "UK" => "United Kingdom".into(),
        "GR" => "Greece".into(),
        "HR" => "Croatia".into(),
        "HU" => "Hungary".into(),
        "IE" => "Ireland".into(),
        "IT" => "Italy".into(),
        "JP" => "Japan".into(),
        "KR" => "South Korea".into(),
        "LI" => "Liechtenstein".into(),
        "LU" => "Luxembourg".into(),
        "NL" => "Netherlands".into(),
        "NO" => "Norway".into(),
        "NZ" => "New Zealand".into(),
        "PL" => "Poland".into(),
        "PT" => "Portugal".into(),
        "SE" => "Sweden".into(),
        "SI" => "Slovenia".into(),
        "SK" => "Slovakia".into(),
        "US" => "United States".into(),
        "" => "Other".into(),
        other => other.to_owned(),
    }
}

fn country_from_model(model: &str) -> String {
    if let Some((_, rest)) = model.split_once("/models/") {
        if let Some((cc, _)) = rest.split_once('/') {
            if cc.len() == 2 && cc.bytes().all(|b| b.is_ascii_alphabetic()) {
                return cc.to_ascii_uppercase();
            }
        }
    }
    String::new()
}

fn place_name(slug: &str) -> String {
    const LOWER: &[&str] = &["im", "am", "de", "la", "di", "del", "della", "des", "du", "sur", "au", "en", "le", "les"];
    slug.split('-')
        .enumerate()
        .map(|(i, word)| {
            if i == 0 && word.eq_ignore_ascii_case("st") {
                return "St.".to_owned();
            }
            if i > 0 && LOWER.contains(&word) {
                return word.to_owned();
            }
            let mut chars = word.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Frame the target from about 200 m back, staying in its published tile.
/// The viewer resolves "above" against local terrain, including mountain towns.
pub fn overview_link([lat, lon]: [f64; 2]) -> String {
    let tile = unit_of(lat, lon);
    for (offset, heading) in [(-0.0018, 0), (0.0018, 180)] {
        if unit_of(lat + offset, lon) == tile {
            return format!("#{:.7},{lon},above,{heading},-30", lat + offset);
        }
    }
    format!("#{lat},{lon},above,0,-75")
}

fn link_has_altitude(link: &str) -> bool {
    link.trim().trim_start_matches('#').split(',').nth(2).is_some_and(|h| !h.is_empty() && h.trim() != "-")
}

/// Keeps only places, gallery scenes and objects whose coordinates exist in the
/// live map snapshot. Every place that has live objects gets a page, landing at
/// its highest-detail landmark when not curated in places.json. Both lists are
/// returned sorted alphabetically.
pub fn filter_live(known: Vec<Place>, objects: Vec<Object>, coverage: &Coverage) -> (Vec<Place>, Vec<Object>) {
    let mut live_places: Vec<Place> = known
        .into_iter()
        .filter(|p| coverage.has_link(&p.start))
        .map(|mut p| {
            p.scenes.retain(|s| coverage.has_link(&s.link));
            p
        })
        .collect();

    let mut live_objects: Vec<Object> = objects
        .into_iter()
        .filter(|o| coverage.has_object(o) && (live_places.iter().any(|p| p.id == o.place) || valid_place_id(&o.place)))
        .collect();

    let mut by_place: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, o) in live_objects.iter().enumerate() {
        by_place.entry(o.place.clone()).or_default().push(i);
    }

    for (place_id, indices) in by_place {
        let best = indices
            .iter()
            .copied()
            .max_by_key(|&i| (live_objects[i].triangles, link_has_altitude(&live_objects[i].link)))
            .unwrap();
        let best_obj = &live_objects[best];
        let cc = country_from_model(&best_obj.model);
        if let Some(existing) = live_places.iter_mut().find(|p| p.id == place_id) {
            if existing.country.is_empty() {
                existing.country = cc;
            }
            if existing.landmark.is_empty() {
                existing.landmark = best_obj.name.clone();
            }
        } else {
            let name = place_name(&place_id);
            live_places.push(Place {
                id: place_id,
                name,
                country: cc,
                city: false,
                about: String::new(),
                start: overview_link(best_obj.at),
                scenes: vec![],
                landmark: best_obj.name.clone(),
            });
        }
    }

    for p in &mut live_places {
        if p.about.is_empty() {
            p.about = format!("{} in 3D, built from open data and by people who live there.", p.name);
        }
    }
    live_places.sort_by(|a, b| sort_key(&a.name).cmp(&sort_key(&b.name)).then_with(|| a.id.cmp(&b.id)));
    live_objects.sort_by(|a, b| sort_key(&a.name).cmp(&sort_key(&b.name)).then_with(|| a.id.cmp(&b.id)));
    (live_places, live_objects)
}

fn valid_place_id(id: &str) -> bool {
    // Not in the way of our own folders.
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !matches!(id, "objects" | "skate" | "sdk")
}

impl Place {
    pub fn at(&self) -> Option<[f64; 2]> {
        link_coords(&self.start)
    }
}

impl Scene {
    pub fn tile(&self, place: &Place, assets: &str) -> String {
        format!(
            "<figure class=\"tile\"><a href=\"{}\"><img src=\"{assets}scenes/{}.webp\" width=\"720\" height=\"480\" loading=\"lazy\" alt=\"\"><span>{}</span></a><figcaption>{}</figcaption><button class=\"whole\" type=\"button\">Whole window</button></figure>\n",
            escape(&self.link),
            escape(&self.id),
            escape(&self.name),
            escape(&place.name)
        )
    }
}

impl Object {
    fn picture(&self, assets: &str) -> String {
        format!(
            "<img src=\"{assets}objects/{}.png\" width=\"480\" height=\"320\" loading=\"lazy\" alt=\"\">",
            escape(&self.picture)
        )
    }

    /// The id in an address. It may be any text.
    pub fn anchor(&self) -> String {
        escape(&self.id.replace('%', "%25"))
    }

    /// For the home page.
    pub fn small(&self, place: &Place, assets: &str) -> String {
        let [w, d, h] = self.size;
        let shape = if w.max(d) > 2.0 * h { "wide" } else { "tall" };
        format!(
            r##"<a href="objects/#{}">
  <div class="portrait {shape}">{}<svg aria-hidden="true"><use href="#orbit"/></svg></div>
  <h3>{}</h3><span>{}, {}</span>
</a>"##,
            self.anchor(),
            self.picture(assets),
            escape(&self.name),
            escape(&place.name),
            escape(&country_name(&place.country))
        )
    }

    /// Keep the facts and model URL out of the listing and its search index.
    pub fn listing(&self, place: &Place) -> (Card, Detail) {
        let [w, d, h] = self.size;
        let known = match self.evidence.as_str() {
            "surveyed" => "Surveyed",
            "measured" => "Measured",
            "mapped" => "Mapped",
            "observed" => "Observed",
            "invented" => "Invented",
            _ => "Partly guessed, from what is known",
        };
        let as_of = self.observed.as_deref().map(|o| format!(", as of {o}")).unwrap_or_default();
        let location = format!("{}, {:.5}, {:.5}", place.name, self.at[0], self.at[1]);
        let size = format!("{w:.0} × {d:.0} m, {h:.0} m high");
        let model = format!("{} triangles, {:.1} MB", self.triangles, self.bytes / 1e6);
        let card = Card {
            id: self.id.clone(),
            name: self.name.clone(),
            place: place.id.clone(),
            picture: self.picture.clone(),
            link: self.link.clone(),
            location: location.clone(),
            keywords: format!("{} {size} {known}{as_of} {} {} {model}", self.kind, self.credit, self.licence),
        };
        let map = format!("../{}/{}", escape(&place.id), escape(&self.link));
        let by = if self.url.starts_with("https://") {
            format!("<a href=\"{}\" rel=\"nofollow\">{}</a>", escape(&self.url), escape(&self.credit))
        } else {
            escape(&self.credit)
        };
        let facts = format!(
            r#"<h3>{}</h3><dl><dt>Place</dt><dd><a href="{map}">{}</a></dd>
<dt>Kind</dt><dd>{}</dd><dt>Size</dt><dd>{size}</dd><dt>Known</dt><dd>{known}{}</dd>
<dt>By</dt><dd>{by}, {}</dd><dt>Model</dt><dd>{model}</dd></dl>
<p class="actions"><a class="button" href="{map}">See it on the map</a><a class="button" href="{}" download>Download GLB</a></p>"#,
            escape(&self.name),
            escape(&location),
            escape(&self.kind),
            escape(&as_of),
            escape(&self.licence),
            escape(&self.model)
        );
        (card, Detail { model: self.model.clone(), facts })
    }
}

/// The entries of the map's list of objects, under their places.
pub fn options(places: &[Place], objects: &[Object]) -> String {
    let mut out = String::new();
    for place in places {
        let _ = write!(out, "<optgroup label=\"{}\">", escape(&place.name));
        for o in objects.iter().filter(|o| o.place == place.id) {
            let _ = write!(out, "<option value=\"{}\">{}</option>", escape(&o.link), escape(&o.name));
        }
        out += "</optgroup>";
    }
    out
}

/// Place `<option>` groups by country for `/objects/`.
pub fn place_options_by_country(places: &[Place]) -> String {
    let mut groups: BTreeMap<(String, String), Vec<&Place>> = BTreeMap::new();
    for p in places {
        let cname = country_name(&p.country);
        groups.entry((sort_key(&cname), cname)).or_default().push(p);
    }
    let mut out = String::new();
    for ((_, cname), list) in groups {
        let _ = write!(out, "<optgroup label=\"{}\">", escape(&cname));
        for p in list {
            let _ = write!(out, "<option value=\"{}\">{}</option>", escape(&p.id), escape(&p.name));
        }
        out += "</optgroup>";
    }
    out
}

/// JSON data embedded in `map.html` for the interactive Places picker.
/// Escapes `</` and `<!--` so package strings can never break out of `<script>`.
pub fn places_json(places: &[Place], objects: &[Object]) -> String {
    let list: Vec<_> = places
        .iter()
        .map(|p| {
            let count = objects.iter().filter(|o| o.place == p.id).count();
            serde_json::json!({
                "id": p.id,
                "name": p.name,
                "country": p.country,
                "link": p.start,
                "landmark": p.landmark,
                "objects": count,
            })
        })
        .collect();
    serde_json::to_string(&list).expect("JSON").replace("</", "<\\/").replace("<!--", "<\\!--")
}

/// Puts values where a template says `{{name}}`. What a value contains is never
/// taken for a template.
pub fn fill(template: &str, values: &[(&str, String)]) -> Result<String, Box<dyn std::error::Error>> {
    let mut parts = template.split("{{");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (name, rest) = part.split_once("}}").ok_or("a template has an open {{")?;
        let value = values.iter().find(|(n, _)| *n == name).ok_or_else(|| format!("nothing for {{{{{name}}}}}"))?;
        out += &value.1;
        out += rest;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_format::proto::Region;

    fn object_at(place: &str, at: [f64; 2], link: &str) -> Object {
        serde_json::from_value(serde_json::json!({
            "id": "a\"b", "picture": "a\"b", "name": "<script>", "place": place, "link": link, "kind": "building", "at": at,
            "size": [1, 2, 3], "model": "https://raw.githubusercontent.com/a/b/c/models/x.glb", "bytes": 5, "triangles": 6,
            "credit": "\"><img>", "url": "javascript:alert(1)", "licence": "CC0-1.0", "evidence": "inferred", "observed": null,
        }))
        .unwrap()
    }

    fn coverage_of(points: &[[f64; 2]]) -> Coverage {
        let mut units = Vec::new();
        for &[lat, lon] in points {
            let (x, y) = unit_of(lat, lon).unwrap();
            units.extend([x, y]);
        }
        Coverage::from_snapshot(&Snapshot {
            regions: vec![Region { units, ..Default::default() }],
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn globe_coverage_is_sorted_and_unique() {
        let cov = coverage_of(&[[0., 0.], [45., 10.], [0., 0.]]);
        let ids: Vec<u32> = cov.globe_units().split_whitespace().map(|s| s.parse().unwrap()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids[0] < ids[1]);
        assert_eq!(ids[1], (8192 << UNIT) | 8192);
    }

    #[test]
    fn a_package_cannot_write_our_pages() {
        let cov = coverage_of(&[[1.0, 2.0]]);
        let o = object_at("rome", [1.0, 2.0], "#1,2,3");
        let (places, objects) = filter_live(
            vec![],
            vec![
                object_at("rome", [1.0, 2.0], "#1,2,3"),
                object_at("objects", [1.0, 2.0], "#1,2,3"),
                object_at("skate", [1.0, 2.0], "#1,2,3"),
                object_at("sdk", [1.0, 2.0], "#1,2,3"),
                object_at("../x", [1.0, 2.0], "#1,2,3"),
                object_at("", [1.0, 2.0], "#1,2,3"),
            ],
            &cov,
        );
        assert_eq!(places.iter().map(|p| &p.name[..]).collect::<Vec<_>>(), ["Rome"]);
        assert_eq!(objects.len(), 1);
        let (card, detail) = o.listing(&places[0]);
        for html in
            [card.html(0, ""), detail.facts, o.small(&places[0], ""), options(&places, std::slice::from_ref(&o))]
        {
            assert!(!html.contains("<script>") && !html.contains("<img>") && !html.contains("javascript:"), "{html}");
            assert!(!html.contains("a\"b"), "{html}");
        }
    }

    #[test]
    fn unmapped_places_and_objects_stay_off_the_site() {
        let zurich = [47.3700, 8.5440];
        let interlaken = [46.6880448, 7.8550116];
        let lugano = [45.9975, 8.9570];
        let cov = coverage_of(&[zurich]);
        let known = vec![
            Place {
                id: "zurich".into(),
                name: "Zürich".into(),
                country: "CH".into(),
                city: false,
                about: "Zürich".into(),
                start: "#47.3700,8.5440,500,345,-22".into(),
                scenes: vec![
                    Scene { id: "in".into(), name: "In".into(), link: "#47.3700,8.5440,450,0,-5".into() },
                    Scene { id: "out".into(), name: "Out".into(), link: "#46.6880,7.8550,450,0,-5".into() },
                ],
                landmark: String::new(),
            },
            Place {
                id: "lugano".into(),
                name: "Lugano".into(),
                country: "CH".into(),
                city: false,
                about: "Lugano".into(),
                start: format!("#{},{},420,345,-14", lugano[0], lugano[1]),
                scenes: vec![],
                landmark: String::new(),
            },
        ];
        let (places, objects) = filter_live(
            known,
            vec![
                object_at("zurich", zurich, "#47.3700,8.5440,450,326,-18"),
                object_at("interlaken", interlaken, "#46.6880448,7.8550116,-,326.0,5.0"),
                // Object inside, camera outside -> excluded.
                object_at("zurich", zurich, "#46.6880448,7.8550116,-,326.0,5.0"),
                // Object outside, camera inside -> excluded.
                object_at("interlaken", interlaken, "#47.3700,8.5440,450,326,-18"),
            ],
            &cov,
        );
        assert_eq!(places.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["zurich"]);
        assert_eq!(places[0].scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["in"]);
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].place, "zurich");
    }

    #[test]
    fn empty_snapshot_is_rejected() {
        assert!(Coverage::from_snapshot(&Snapshot::default()).is_err());
    }

    #[test]
    fn places_are_sorted_grouped_by_country_and_pick_best_landmark() {
        let cov = coverage_of(&[[46.02, 7.75], [41.89, 12.49]]);
        let mut small = object_at("zermatt", [46.02, 7.75], "#46.02,7.75,-,326,5");
        small.name = "Small barn".into();
        small.triangles = 500;
        small.model = "https://raw.githubusercontent.com/a/b/c/models/ch/vs/zermatt/small.glb".into();

        let mut big = object_at("zermatt", [46.02, 7.75], "#46.02,7.75,1626.9,326,-26");
        big.name = "Hinterdorfstrasse 7".into();
        big.triangles = 12912;
        big.model = "https://raw.githubusercontent.com/a/b/c/models/ch/vs/zermatt/big.glb".into();

        let mut rome = object_at("roma", [41.89, 12.49], "#41.89,12.49,-,326,5");
        rome.name = "Colosseo".into();
        rome.triangles = 108502;
        rome.model = "https://raw.githubusercontent.com/a/b/c/models/it/lazio/roma/colosseo.glb".into();

        let (places, objects) = filter_live(vec![], vec![small, big, rome], &cov);
        assert_eq!(places.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["roma", "zermatt"]);
        assert_eq!(places[0].country, "IT");
        assert_eq!(places[1].country, "CH");
        assert!(places[1].start.contains(",above,") && cov.has_link(&places[1].start));
        assert_eq!(places[1].landmark, "Hinterdorfstrasse 7");

        let grouped = place_options_by_country(&places);
        assert!(grouped.find("Italy").unwrap() < grouped.find("Switzerland").unwrap(), "{grouped}");
        let json = places_json(&places, &objects);
        assert!(!json.contains("</") && json.contains("Colosseo") && json.contains("Hinterdorfstrasse 7"));
    }

    #[test]
    fn values_are_not_templates() {
        let values = [("a", "{{b}}".to_owned()), ("b", "x".to_owned())];
        assert_eq!(fill("1{{a}}2{{b}}3", &values).unwrap(), "1{{b}}2x3");
        assert!(fill("{{c}}", &values).is_err());
    }

    #[test]
    fn curated_towns_open_with_a_downward_view() {
        let places: Vec<Place> = serde_json::from_str(include_str!("../pages/places.json")).unwrap();
        let mut ids = HashSet::new();
        for p in places {
            assert!(ids.insert(p.id.clone()), "duplicate town {}", p.id);
            let pose: Vec<f64> = p.start.strip_prefix('#').unwrap().split(',').map(|v| v.parse().unwrap()).collect();
            assert!(pose.len() == 5 && pose.iter().all(|v| v.is_finite()) && pose[4] < 0., "{}", p.id);
        }
    }

    #[test]
    fn every_scene_has_its_picture() {
        let places: Vec<Place> = serde_json::from_str(include_str!("../pages/places.json")).unwrap();
        let mut ids = std::collections::HashSet::new();
        for scene in places.iter().flat_map(|p| &p.scenes) {
            assert!(ids.insert(&scene.id), "duplicate scene {}", scene.id);
            let picture = concat!(env!("CARGO_MANIFEST_DIR"), "/pages/scenes/").to_owned() + &scene.id + ".webp";
            assert!(std::path::Path::new(&picture).is_file(), "{picture}");
        }
    }

    #[test]
    fn home_views_launch_at_the_rendered_camera_and_only_link_live_objects() {
        let places: Vec<Place> = serde_json::from_str(include_str!("../pages/places.json")).unwrap();
        let at = [47.36901, 8.54264];
        let mut tower = object_at("zurich", at, "#47.36901,8.54264,480,15,-14");
        tower.id = "ch/zh/zurich/grossmuenster".into();
        let coverage = coverage_of(&[at]);
        let show = crate::home::showcase(&places, &[], &coverage, "");
        assert_eq!(show.start, tower.link);
        assert!(show.views.contains(r##"data-portrait="#47.36901,8.54264,480,29,-14""##));
        assert!(show.views.contains("fetchpriority=\"high\"") && !show.views.contains("objects/#"));
        assert!(show.choices.contains("aria-pressed=\"true\"") && !show.choices.contains("venezia"));
        let linked = crate::home::showcase(&places, &[tower], &coverage, "");
        assert!(linked.views.contains("objects/#ch/zh/zurich/grossmuenster"));
        assert!(linked.views.contains("&lt;script&gt;") && !linked.views.contains("<script>"));
    }

    #[test]
    fn gallery_discloses_every_view_once() {
        let places: Vec<Place> = serde_json::from_str(include_str!("../pages/places.json")).unwrap();
        let html = crate::home::gallery(&places, "");
        assert_eq!(html.split_once("<details>").unwrap().0.matches("<figure").count(), 6);
        for scene in places.iter().flat_map(|p| &p.scenes) {
            assert_eq!(html.matches(&format!("scenes/{}.webp", scene.id)).count(), 1);
        }
    }
}
