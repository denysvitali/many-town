//! Which places are cities. Packages name their places freely (villages, valleys,
//! motorway stops), so an independent list decides: GeoNames' places of 15,000
//! people and more, CC BY 4.0. To renew it:
//! `unzip -p cities15000.zip | cut -f2-6,9 | gzip -9n > crates/site/cities.tsv.gz`
//! with <https://download.geonames.org/export/dump/cities15000.zip>.
use crate::content::{sort_key, Object, Place};
use flate2::read::GzDecoder;
use std::io::Read;

/// An object this near the centre is in the city, and not on a motorway that
/// borrowed its name.
const NEAR_KM: f64 = 2.0;

/// Sets `city` on the places that are one and have something in it.
pub fn mark(places: &mut [Place], objects: &[Object]) -> std::io::Result<()> {
    let mut list = String::new();
    GzDecoder::new(&include_bytes!("../cities.tsv.gz")[..]).read_to_string(&mut list)?;
    for line in list.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let &[name, ascii, others, lat, lon, country] = &fields[..] else {
            return Err(std::io::Error::other(format!("cities.tsv.gz: {line}")));
        };
        let (Ok(lat), Ok(lon)) = (lat.parse(), lon.parse()) else {
            return Err(std::io::Error::other(format!("cities.tsv.gz: {line}")));
        };
        for place in places.iter_mut().filter(|p| !p.city && p.country.eq_ignore_ascii_case(country)) {
            place.city = [name, ascii].into_iter().chain(others.split(',')).any(|n| is_slug_of(&place.id, n))
                && objects.iter().any(|o| o.place == place.id && km(o.at, [lat, lon]) < NEAR_KM);
        }
    }
    Ok(())
}

/// `st-gallen` is `St. Gallen`, `geneve` is `Genève`.
fn is_slug_of(slug: &str, name: &str) -> bool {
    let name = sort_key(name);
    let words = name.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    words.eq(slug.split('-'))
}

fn km(a: [f64; 2], b: [f64; 2]) -> f64 {
    let east = (a[1] - b[1]) * a[0].to_radians().cos();
    (a[0] - b[0]).hypot(east) * 111.2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_city_with_something_in_it_is_one() {
        let cases = [
            ("roma", "IT", [41.8902, 12.4922], true),
            ("geneve", "CH", [46.2049, 6.1483], true),
            ("st-gallen", "CH", [47.4236, 9.3767], true),
            // A village, a motorway stop, and a stop with the name of a town.
            ("zermatt", "CH", [46.0227, 7.7486], false),
            ("grauholz", "CH", [46.9958, 7.4786], false),
            ("martigny", "CH", [46.1266, 7.0604], false),
            ("roma", "CH", [41.8902, 12.4922], false),
        ];
        for (id, country, at, city) in cases {
            let mut place: Place = serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "country": country, "start": "#0,0,0,0,-30",
            }))
            .unwrap();
            let object: Object = serde_json::from_value(serde_json::json!({
                "id": "x", "picture": "x", "name": "x", "place": id, "link": "", "kind": "building", "at": at,
                "size": [1, 2, 3], "model": "", "bytes": 5, "triangles": 6, "credit": "", "url": "",
                "licence": "CC0-1.0", "evidence": "mapped", "observed": null,
            }))
            .unwrap();
            mark(std::slice::from_mut(&mut place), &[object]).unwrap();
            assert_eq!(place.city, city, "{id}");
        }
    }
}
