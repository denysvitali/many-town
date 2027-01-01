//! The front page selects from the published places and catalogue only.
use crate::content::{country_name, escape, Coverage, Object, Place};
use std::fmt::Write;

/// The wide map-shot leaves room for type on the left. On a tall screen
/// turn toward the landmark from the same spot so it stays in the frame.
struct Cover {
    place: &'static str,
    position: [f64; 3],
    heading: u16,
    portrait_heading: u16,
    pitch: i16,
    model: &'static str,
    /// Percent of the uncropped picture, measured from the top left.
    point: [f32; 2],
}

const COVERS: &[Cover] = &[
    Cover {
        place: "venezia",
        position: [45.43287, 12.34162, 74.0],
        heading: 280,
        portrait_heading: 300,
        pitch: -14,
        model: "it/ven/venezia/campanile-di-san-marco",
        point: [68.1, 36.0],
    },
    Cover {
        place: "zurich",
        position: [47.36901, 8.54264, 480.0],
        heading: 15,
        portrait_heading: 29,
        pitch: -14,
        model: "ch/zh/zurich/grossmuenster",
        point: [63.0, 43.0],
    },
    Cover {
        place: "firenze",
        position: [43.77171, 11.25398, 142.0],
        heading: 18,
        portrait_heading: 52,
        pitch: -17,
        model: "it/tos/firenze/campanile-di-giotto",
        point: [74.5, 42.0],
    },
];

pub struct Showcase {
    pub views: String,
    pub choices: String,
    pub start: String,
    pub image: String,
}

pub fn showcase(places: &[Place], objects: &[Object], coverage: &Coverage, assets: &str) -> Showcase {
    let mut show =
        Showcase { views: String::new(), choices: String::new(), start: places[0].start.clone(), image: String::new() };
    for cover in COVERS {
        let Some(place) = places.iter().find(|p| p.id == cover.place) else { continue };
        let id = cover.place;
        let [lat, lon, height] = cover.position;
        if !coverage.has_point(lat, lon) {
            continue;
        }
        let camera = |heading| format!("#{lat},{lon},{height},{heading},{}", cover.pitch);
        let link = camera(cover.heading);
        let portrait = camera(cover.portrait_heading);
        let src = format!("{assets}covers/{id}.webp");
        let first = show.views.is_empty();
        let (loading, hidden) = if first {
            show.start = link.clone();
            show.image = format!(r#"<meta property="og:image" content="https://many.town/{src}">"#);
            (r#"fetchpriority="high""#, "")
        } else {
            (r#"loading="lazy""#, " hidden")
        };
        let city = escape(&place.name);
        let country = escape(&country_name(&place.country));
        let mut tag = String::new();
        if let Some(model) = objects.iter().find(|o| o.id == cover.model && o.place == id) {
            let [x, y] = cover.point;
            let (name, anchor) = (escape(&model.name), model.anchor());
            tag = format!(
                r##"<a class="landmark" href="objects/#{anchor}" style="left:{x}%;top:{y}%"><span><svg aria-hidden="true"><use href="#cube"/></svg>{name}<svg aria-hidden="true"><use href="#out"/></svg></span></a>"##
            );
        }
        let lat = format!("{:.4}° {}", lat.abs(), if lat < 0. { "S" } else { "N" });
        let lon = format!("{:.4}° {}", lon.abs(), if lon < 0. { "W" } else { "E" });
        writeln!(show.views, r##"<div class="view" id="view-{id}"{hidden}>
  <div class="frame"><img src="{src}" alt="Aerial view of {city} on the 3D map" {loading}>{tag}</div>
  <a class="location" href="{link}" data-portrait="{portrait}"><svg aria-hidden="true"><use href="#pin"/></svg><span>{city}, {country}</span><small>{lat} &nbsp; {lon}</small></a>
</div>"##).unwrap();
        writeln!(show.choices, r#"<button type="button" aria-label="Show {city}" aria-controls="view-{id}" aria-pressed="{first}" title="{city}"><img src="{assets}covers/{id}-small.webp" alt=""></button>"#).unwrap();
    }
    show
}

pub fn number(n: usize) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        format!("{},{:03}", number(n / 1000), n % 1000)
    }
}

pub fn featured(places: &[Place], objects: &[Object], assets: &str) -> String {
    [
        "it/laz/roma/colosseo",
        "ch/zh/zurich/grossmuenster",
        "it/ven/venezia/basilica-di-san-marco",
        "it/tos/pisa/torre-di-pisa",
        "ch/zh/zurich/landesmuseum",
        "ch/zh/zurich/prime-tower",
        "it/lom/milano/arco-della-pace",
        "ch/zh/zurich/urania-sternwarte",
    ]
    .iter()
    .filter_map(|id| objects.iter().find(|o| o.id == *id))
    .take(4)
    .filter_map(|o| places.iter().find(|p| p.id == o.place).map(|p| o.small(p, assets)))
    .collect()
}

pub fn gallery(places: &[Place], assets: &str) -> String {
    let highlights = ["ponte-di-rialto", "eth-dome", "lido-lugano", "polybahn", "rio-dei-tolentini", "bissone"];
    let mut scenes: Vec<_> = places.iter().flat_map(|p| p.scenes.iter().map(move |s| (p, s))).collect();
    scenes.sort_by_key(|(_, s)| highlights.iter().position(|id| *id == s.id).unwrap_or(highlights.len()));
    let mut tiles = scenes.iter().map(|(p, s)| s.tile(p, assets));
    let first: String = tiles.by_ref().take(highlights.len()).collect();
    let mut html = format!(r#"<div class="tiles">{first}</div>"#);
    if tiles.len() > 0 {
        let n = tiles.len();
        let more: String = tiles.collect();
        write!(html, r#"<details><summary><span>Show {n} more views</span><span>Show fewer views</span></summary><div class="tiles">{more}</div></details>"#).unwrap();
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cover_has_a_full_size_and_thumbnail_render() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pages/covers");
        for cover in COVERS {
            for suffix in [".webp", "-small.webp"] {
                let file = dir.join(format!("{}{suffix}", cover.place));
                assert!(file.is_file(), "{}", file.display());
            }
        }
    }
}
