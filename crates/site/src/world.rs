//! Satellite overview. Regions can have streets without a town page or a package.
use crate::content::{country_name, escape, overview_link, sort_key, Place};
use map_format::proto::{Region, Snapshot};
use map_format::{TileId, UNIT};
use std::fmt::Write;

fn destination(region: &Region) -> Option<(f64, f64)> {
    let mut tiles = region.units.chunks_exact(2).filter_map(|xy| TileId::new(UNIT, xy[0], xy[1]));
    let first = tiles.next()?;
    if let Some(p) = &region.start {
        let tile = TileId::containing(p.latitude.to_radians(), p.longitude.to_radians(), UNIT);
        if p.latitude.abs() <= 85.0 && p.longitude.abs() <= 180.0 && (tile == first || tiles.any(|t| t == tile)) {
            return Some((p.latitude, p.longitude));
        }
    }
    // An old or missing start must never send a visitor outside this region.
    let (lat, lon) = first.at(0.5, 0.5);
    Some((lat.to_degrees(), lon.to_degrees()))
}

pub fn overview(snapshot: &Snapshot, places: &[Place]) -> (String, String) {
    let mut entries: Vec<_> = snapshot
        .regions
        .iter()
        .filter_map(|r| {
            let (lat, lon) = destination(r)?;
            let country = country_name(r.id.split_once('-').map_or("", |(code, _)| code));
            let names = places.iter().filter(|p| p.in_region(r)).map(|p| p.name.as_str()).collect::<Vec<_>>().join(" ");
            // A region can contain several towns. Use its namesake's camera only
            // when it still sits on a tile of this region.
            let id = match r.id.as_str() {
                "ch-ticino-south" => "lugano",
                id => id.split_once('-').map_or(id, |(_, slug)| slug),
            };
            let link = places
                .iter()
                .find(|p| p.id == id && p.in_region(r))
                .map_or_else(|| overview_link([lat, lon]), |p| p.start.clone());
            Some((country, &r.name, lat, lon, names, link))
        })
        .collect();
    entries.sort_by_cached_key(|(country, name, ..)| (country.clone(), sort_key(name)));

    // Group nearby starts before drawing them on the 2:1 equirectangular image.
    let mut groups: Vec<(f64, f64, usize)> = Vec::new();
    let mut links = String::new();
    let mut pins = String::new();
    for (country, name, lat, lon, names, link) in entries {
        let group = groups.iter().position(|&(a, b, _)| (lat - a).hypot(lon - b) < 16.0).unwrap_or_else(|| {
            groups.push((lat, lon, 0));
            groups.len() - 1
        });
        groups[group].2 += 1;
        writeln!(
            links,
            r##"<a data-group="{group}" data-towns="{}" href="{}">{} <small>{}</small></a>"##,
            escape(&names),
            escape(&link),
            escape(name),
            escape(&country)
        )
        .unwrap();
    }
    for (i, (lat, lon, count)) in groups.into_iter().enumerate() {
        let (x, y) = position(lat, lon);
        let label = if count == 1 { "region" } else { "regions" };
        writeln!(pins,r#"<button class="pin" data-group="{i}" style="left:{x:.4}%;top:{y:.4}%" aria-label="Show {count} nearby 3D {label}" aria-controls="regions">{count}</button>"#).unwrap();
    }
    (pins, links)
}

fn position(lat: f64, lon: f64) -> (f64, f64) {
    ((180. + lon) / 3.6, (90. - lat) / 1.8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_format::proto::Place;
    #[test]
    fn globe_uses_the_town_camera_only_inside_its_region() {
        let places = serde_json::from_str::<Vec<crate::content::Place>>(include_str!("../pages/places.json")).unwrap();
        let tile = TileId::containing(43.7706345_f64.to_radians(), 11.2538904_f64.to_radians(), UNIT);
        let region = Region {
            id: "it-firenze".into(),
            name: "Firenze".into(),
            units: vec![tile.x, tile.y],
            ..Default::default()
        };
        let mut snapshot = Snapshot { regions: vec![region], ..Default::default() };
        let (_, links) = overview(&snapshot, &places);
        assert!(links.contains(r##"href="#43.7706345,11.2538904,158.1,36.9,-11.3""##));
        snapshot.regions[0].units[0] += 1;
        assert!(overview(&snapshot, &places).1.contains(",above,"));
    }

    #[test]
    fn only_published_regions_have_pins_and_links() {
        let region = |lon: f64| {
            let tile = TileId::containing(0., lon.to_radians(), UNIT);
            Region {
                id: "ch-test".into(),
                name: "A & B".into(),
                start: Some(Place { longitude: lon, ..Default::default() }),
                units: vec![tile.x, tile.y],
                ..Default::default()
            }
        };
        let (pins, links) = overview(
            &Snapshot { regions: vec![region(0.), region(1.), region(-90.), Region::default()], ..Default::default() },
            &[],
        );
        assert_eq!(pins.matches("<button").count(), 2);
        assert!(pins.contains("left:50.0000%;top:50.0000%"));
        assert!(pins.contains(">2</button>"));
        assert_eq!(links.matches("A &amp; B").count(), 3);
        assert!(links.contains("Switzerland"));
        assert!(links.contains(",-90,above,"));
        let mut stale = region(1.);
        stale.start = Some(Place::default());
        let (lat, lon) = destination(&stale).unwrap();
        let tile = TileId::containing(lat.to_radians(), lon.to_radians(), UNIT);
        assert_eq!(stale.units, [tile.x, tile.y]);
    }
}
