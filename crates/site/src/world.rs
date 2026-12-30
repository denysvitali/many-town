//! Satellite overview. Regions can have streets without a town page or a package.
use crate::content::{country_name, escape, sort_key, Place};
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
            Some((country, &r.name, lat, lon, names))
        })
        .collect();
    entries.sort_by_cached_key(|(country, name, ..)| (country.clone(), sort_key(name)));

    // Group nearby starts before drawing them on the 2:1 equirectangular image.
    let mut groups: Vec<(f64, f64, usize)> = Vec::new();
    let mut links = String::new();
    let mut pins = String::new();
    for (country, name, lat, lon, names) in entries {
        let group = groups.iter().position(|&(a, b, _)| (lat - a).hypot(lon - b) < 16.0).unwrap_or_else(|| {
            groups.push((lat, lon, 0));
            groups.len() - 1
        });
        groups[group].2 += 1;
        let (x, y) = position(lat, lon);
        writeln!(pins, r##"<a class="dot" style="left:{x:.4}%;top:{y:.4}%" href="#{lat},{lon}" title="{}" aria-hidden="true" tabindex="-1"></a>"##,escape(name)).unwrap();
        writeln!(
            links,
            r##"<a data-group="{group}" data-towns="{}" href="#{lat},{lon}">{} <small>{}</small></a>"##,
            escape(&names),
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
        assert!(links.contains("#0,-90"));
        let mut stale = region(1.);
        stale.start = Some(Place::default());
        let (lat, lon) = destination(&stale).unwrap();
        let tile = TileId::containing(lat.to_radians(), lon.to_radians(), UNIT);
        assert_eq!(stale.units, [tile.x, tile.y]);
    }
}
