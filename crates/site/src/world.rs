//! The cities on the satellite overview. Map regions are how the map is built,
//! not where people want to go, so they never appear here.
use crate::content::{country_name, escape, sort_key, Place};
use std::fmt::Write;

/// The pins of the flat map and the directory next to it.
pub fn overview(places: &[Place]) -> (String, String) {
    let mut cities: Vec<_> =
        places.iter().filter(|p| p.city).filter_map(|p| Some((country_name(&p.country), p, p.at()?))).collect();
    cities.sort_by_cached_key(|(country, p, _)| (sort_key(country), sort_key(&p.name)));

    // Group nearby cities before drawing them on the 2:1 equirectangular image.
    let mut groups: Vec<([f64; 2], usize)> = Vec::new();
    let mut links = String::new();
    let mut pins = String::new();
    for (country, city, at) in cities {
        let group = groups.iter().position(|(g, _)| (at[0] - g[0]).hypot(at[1] - g[1]) < 16.0).unwrap_or_else(|| {
            groups.push((at, 0));
            groups.len() - 1
        });
        groups[group].1 += 1;
        writeln!(
            links,
            r#"<a data-group="{group}" href="{}">{} <small>{}</small></a>"#,
            escape(&city.start),
            escape(&city.name),
            escape(&country)
        )
        .unwrap();
    }
    for (i, ([lat, lon], count)) in groups.into_iter().enumerate() {
        let (x, y) = ((180. + lon) / 3.6, (90. - lat) / 1.8);
        let label = if count == 1 { "city" } else { "cities" };
        writeln!(pins, r#"<button class="pin" data-group="{i}" style="left:{x:.4}%;top:{y:.4}%" aria-label="Show {count} nearby 3D {label}" aria-controls="cities">{count}</button>"#).unwrap();
    }
    (pins, links)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cities_have_pins_and_links() {
        let place = |name: &str, city: bool, start: &str| -> Place {
            serde_json::from_value(serde_json::json!({
                "id": "x", "name": name, "country": "CH", "city": city, "start": start,
            }))
            .unwrap()
        };
        let (pins, links) = overview(&[
            place("Zug", true, "#0,0,above,0,-30"),
            place("A & B", true, "#0,1,500,0,-30"),
            place("Far", true, "#0,-90,500,0,-30"),
            place("Raststätte", false, "#0,0,500,0,-30"),
        ]);
        assert_eq!(pins.matches("<button").count(), 2);
        assert!(pins.contains(">2</button>") && pins.contains("Show 1 nearby 3D city\""));
        assert!(pins.contains("top:50.0000%"));
        assert_eq!(links.matches("<a ").count(), 3);
        assert!(links.find("A &amp; B").unwrap() < links.find("Zug").unwrap());
        assert!(links.contains("href=\"#0,0,above,0,-30\"") && links.contains("Switzerland"));
        assert!(!links.contains("Rast"));
    }
}
