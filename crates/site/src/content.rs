//! What the pages say about places and objects, as HTML.
//!
//! The names and credits come from packages, which anyone may write: all of
//! it is escaped, and addresses must be of the web.
use serde::Deserialize;
use std::fmt::Write as _;

/// A place with a page of its own, `many.town/<id>/`.
#[derive(Deserialize)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub about: String,
    pub start: String,
    pub scenes: Vec<Scene>,
}

/// A picture in the gallery, which becomes the live map at `link`.
#[derive(Deserialize)]
pub struct Scene {
    /// `scenes/<id>.webp`
    id: String,
    name: String,
    link: String,
}

/// An entry of objects.json, see `map_package::catalogue`.
#[derive(Deserialize)]
pub struct Object {
    pub id: String,
    pub name: String,
    pub place: String,
    pub link: String,
    kind: String,
    at: [f64; 2],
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

/// Every place that has objects gets a page, also before anyone writes about
/// it in places.json.
pub fn places(mut known: Vec<Place>, objects: &[Object]) -> Vec<Place> {
    for o in objects {
        let ok = !o.place.is_empty() && o.place.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        // Not in the way of our own folder of that name.
        if ok && o.place != "objects" && !known.iter().any(|p| p.id == o.place) {
            let mut name = o.place.replace('-', " ");
            name[..1].make_ascii_uppercase();
            let about = format!("{name} in 3D, built from open data and by people who live there.");
            known.push(Place { id: o.place.clone(), name, about, start: o.link.clone(), scenes: vec![] });
        }
    }
    known
}

impl Place {
    pub fn entry(&self, objects: &[Object]) -> String {
        let n = objects.iter().filter(|o| o.place == self.id).count();
        let what = if n == 1 { "object" } else { "objects" };
        format!(
            "<li><a href=\"{}/\">{}</a> <a href=\"objects/?place={0}\">{n} {what}</a></li>",
            self.id,
            escape(&self.name)
        )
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
            escape(&self.id)
        )
    }

    /// For the home page.
    pub fn small(&self, assets: &str) -> String {
        format!(
            "<a href=\"objects/#{}\">{}<span>{}</span></a>\n",
            escape(&self.id),
            self.picture(assets),
            escape(&self.name)
        )
    }

    /// In the list. Opened, the viewer shows what `.about` has.
    pub fn card(&self, place: &Place, assets: &str) -> String {
        let [w, d, h] = self.size;
        let known = match self.evidence.as_str() {
            "surveyed" => "Surveyed",
            "measured" => "Measured",
            "mapped" => "Mapped",
            "observed" => "Observed",
            "invented" => "Invented",
            _ => "Partly guessed, from what is known",
        };
        let as_of = self.observed.as_deref().map(|o| format!(", as of {}", escape(o))).unwrap_or_default();
        let mut facts = format!(
            "<dt>Place</dt><dd><a href=\"../{}/{}\">{}, {:.5}, {:.5}</a></dd>",
            escape(&place.id),
            escape(&self.link),
            escape(&place.name),
            self.at[0],
            self.at[1]
        );
        let by = if self.url.starts_with("https://") {
            format!("<a href=\"{}\" rel=\"nofollow\">{}</a>", escape(&self.url), escape(&self.credit))
        } else {
            escape(&self.credit)
        };
        let _ = write!(facts, "<dt>Kind</dt><dd>{}</dd>", escape(&self.kind));
        let _ = write!(facts, "<dt>Size</dt><dd>{w:.0} × {d:.0} m, {h:.0} m high</dd>");
        let _ = write!(facts, "<dt>Known</dt><dd>{known}{as_of}</dd>");
        let _ = write!(facts, "<dt>By</dt><dd>{by}, {}</dd>", escape(&self.licence));
        let _ = write!(facts, "<dt>Model</dt><dd>{} triangles, {:.1} MB</dd>", self.triangles, self.bytes / 1e6);
        let (id, name, model) = (escape(&self.id), escape(&self.name), escape(&self.model));
        format!(
            "<article class=\"card\" id=\"{id}\" data-place=\"{}\" data-model=\"{model}\"><a href=\"#{id}\" title=\"Turn it\">{}</a><div class=\"about\"><h3>{name}</h3><dl>{facts}</dl><p class=\"actions\"><a class=\"button\" href=\"../{}/{}\">See it on the map</a><a class=\"button\" href=\"{model}\" download>Download GLB</a></p></div></article>\n",
            escape(&place.id),
            self.picture(assets),
            escape(&place.id),
            escape(&self.link),
        )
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

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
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

    fn object(place: &str) -> Object {
        serde_json::from_value(serde_json::json!({
            "id": "a\"b", "name": "<script>", "place": place, "link": "#1,2,3", "kind": "building", "at": [1, 2],
            "size": [1, 2, 3], "model": "https://raw.githubusercontent.com/a/b/c/models/x.glb", "bytes": 5, "triangles": 6,
            "credit": "\"><img>", "url": "javascript:alert(1)", "licence": "CC0-1.0", "evidence": "inferred", "observed": null,
        }))
        .unwrap()
    }

    #[test]
    fn a_package_cannot_write_our_pages() {
        let o = object("rome");
        let places = places(vec![], &[object("rome"), object("objects"), object("../x"), object("")]);
        assert_eq!(places.iter().map(|p| &p.name[..]).collect::<Vec<_>>(), ["Rome"]);
        for html in [o.card(&places[0], ""), o.small(""), options(&places, std::slice::from_ref(&o))] {
            assert!(!html.contains("<script>") && !html.contains("<img>") && !html.contains("javascript:"), "{html}");
            assert!(!html.contains("a\"b"), "{html}");
        }
    }

    #[test]
    fn values_are_not_templates() {
        let values = [("a", "{{b}}".to_owned()), ("b", "x".to_owned())];
        assert_eq!(fill("1{{a}}2{{b}}3", &values).unwrap(), "1{{b}}2x3");
        assert!(fill("{{c}}", &values).is_err());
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
}
