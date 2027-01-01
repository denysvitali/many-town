//! The terrain far from a long deck's ends can be a mountain ridge
//! above a tunnel or a river valley below a viaduct. Estimate a common
//! profile from both ends, including way splits outside the unit.
use crate::areas::{Item, Place, Shape};
use crate::cache::Lock;
use crate::{dem, Error};
use map_core::{geom, Bore, Frame, Structure, Tags};
use map_format::{TileId, UNIT};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub fn motorway(class: &str) -> bool {
    matches!(class, "motorway" | "trunk" | "motorway_link" | "trunk_link")
}

pub fn structure(tags: &Tags) -> Option<Structure> {
    highway(tags.iter().map(|(k, v)| (k.as_str(), v.as_str())))
}

pub fn highway<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Structure> {
    let (mut road, mut tunnel, mut bridge) = (false, false, false);
    let (mut gallery, mut covered, mut below, mut underground) = (false, false, false, false);
    for tag in tags {
        match tag {
            ("highway", class) if motorway(class) => road = true,
            ("tunnel", "yes" | "true" | "1") => tunnel = true,
            ("tunnel", "avalanche_protector") => gallery = true,
            ("covered", "yes") => covered = true,
            ("layer", value) => below = value.parse::<i32>().is_ok_and(|n| n < 0),
            ("location", "underground") => underground = true,
            ("bridge", value) if !matches!(value, "no" | "false" | "0") => bridge = true,
            _ => {}
        }
    }
    // An avalanche gallery can be on the surface. Follow only the
    // ones the road compiler actually gives a separate tunnel deck.
    tunnel |= gallery && (underground || covered && below);
    match (road, tunnel, bridge) {
        (true, true, false) => Some(Structure::Tunnel),
        (true, false, true) => Some(Structure::Bridge),
        _ => None,
    }
}

/// Some motorway restaurants span the carriageways. The short "tunnel"
/// between their facades is a passage at road level. Resolve it before
/// both the long-span profiles and the local road graph see these ways.
pub fn building_passages(items: &mut [Item]) {
    let mut buildings = vec![];
    let mut open = BTreeSet::new();
    for item in items.iter() {
        match &item.shape {
            Shape::Area(rings) if item.tags.get("building").is_some_and(|v| v == "retail") => {
                let raised = item.tags.get("layer").is_some_and(|v| v.parse::<i32>().is_ok_and(|l| l > 0));
                if let Some(walls) = rings.first() { buildings.push((item, raised, walls)); }
            }
            Shape::Line(line) if item.tags.get("highway").is_some_and(|h| h == "motorway")
                && !item.tags.contains_key("tunnel") && !item.tags.contains_key("bridge") => {
                open.extend(line.first().into_iter().chain(line.last()).map(|n| n.0));
            }
            _ => {}
        }
    }
    if buildings.is_empty() { return; }
    let mut passages = vec![];
    for (i, item) in items.iter().enumerate() {
        let Shape::Line(nodes) = &item.shape else { continue };
        let tag = |key: &str| item.tags.get(key).map(String::as_str);
        if tag("highway") != Some("motorway") || tag("tunnel") != Some("yes") || tag("layer") != Some("-1")
            || tag("location") == Some("underground") || tag("bridge").is_some() || tag("tunnel:name").is_some() { continue; }
        let (Some(&(start, [lat, lon])), Some(&(end, last))) = (nodes.first(), nodes.last()) else { continue };
        if !open.contains(&start) || !open.contains(&end) { continue; }
        let frame = Frame::new(TileId::containing(lat.to_radians(), lon.to_radians(), UNIT));
        let path: Vec<_> = nodes.iter().map(|n| frame.project(n.1[0], n.1[1])).collect();
        let length = geom::length(&path);
        if !(10. ..=50.).contains(&length) { continue; }
        // Ends can sit a few metres outside the walls. Require one
        // footprint across the road and along the length between facades.
        let (middle, along) = geom::at(&path, length / 2.).unwrap();
        if buildings.iter().any(|&(b, raised, walls)| {
            // Without a positive layer, require both ends to be mapped
            // directly on the building outline (as at Serravalle).
            if !(raised || walls.contains(&nodes[0].1) && walls.contains(&last)) { return false; }
            let Some(feature) = b.feature(&frame, 0, map_core::Evidence::Mapped) else { return false };
            let map_core::Geometry::Area(area) = feature.geometry else { return false };
            [-6., 0., 6.].iter().all(|&d| area.contains(middle + along.perp() * d))
                && [4., length - 4.].iter().all(|&s| area.contains(geom::at(&path, s).unwrap().0))
        }) {
            passages.push(i);
        }
    }
    for i in passages {
        items[i].tags.insert("tunnel".into(), "building_passage".into());
        items[i].tags.remove("layer");
    }
}

pub struct Run {
    ramp: bool,
    kind: Structure,
    stations: Vec<(u64, f64)>,
    pub ends: [[Place; 4]; 2],
    split: [bool; 2],
}

type Vertex = (Structure, u64);
type Graph = BTreeMap<Vertex, (Place, BTreeSet<u64>)>;

/// Solve mainlines first. Follow the links separately up to each fork
/// on a mainline, irrespective of the drawing direction of either road.
pub fn runs(items: &[Item]) -> Vec<Run> {
    let mut main = Graph::new();
    let mut links = Graph::new();
    let mut legs = BTreeMap::<Vertex, Vec<(u8, bool, u64)>>::new();
    let mut directions = BTreeSet::new();
    let mut two_way = BTreeSet::new();
    for item in items {
        let Shape::Line(line) = &item.shape else { continue };
        let Some(kind) = structure(&item.tags) else { continue };
        let link = item.tags["highway"].ends_with("_link");
        let graph = if link { &mut links } else { &mut main };
        let lanes = item.tags.get("lanes").and_then(|n| n.parse::<u8>().ok());
        let reverse = match item.tags.get("oneway").map(String::as_str) {
            Some("yes" | "1" | "true") => Some(false),
            Some("-1") => Some(true),
            _ => None,
        };
        if !link && kind == Structure::Tunnel && reverse.is_none()
            && (item.tags["highway"] == "trunk" || item.tags.get("oneway").is_some_and(|v| matches!(v.as_str(), "no" | "false" | "0"))) {
            two_way.extend(line.first().into_iter().chain(line.last()).map(|p| p.0));
        }
        for w in line.windows(2) {
            if w[0].0 == w[1].0 { continue; }
            if link && kind == Structure::Tunnel && lanes == Some(1) {
                if let Some(back) = reverse {
                    let i = usize::from(back);
                    directions.insert((w[i].0, w[1 - i].0));
                }
            }
            for i in [0, 1] {
                let (key, next) = ((kind, w[i].0), w[1 - i].0);
                graph.entry(key).or_insert_with(|| (w[i].1, BTreeSet::new())).1.insert(next);
                if !link {
                    if let (Some(n), Some(back)) = (lanes, reverse) {
                        legs.entry(key).or_default().push((n, (i == 1) ^ back, next));
                    }
                }
            }
        }
    }
    // Some single-lane exits inside a bore carry the mainline class.
    // Only follow the wider branch if the count balances exactly and
    // both narrow legs enter (or leave) the same side of a one-way fork.
    let spurs = legs.into_iter().filter_map(|(key, mut arms)| {
        if main[&key].1.len() != 3 { return None; }
        arms.sort_unstable();
        let [(1, a, exit), (small, b, _), (large, c, _)] = arms[..] else { return None };
        (small > 1 && large.checked_sub(small) == Some(1) && a == b && b != c).then_some((key, exit))
    }).collect();
    let mut out = vec![];
    follow(&main, None, Some(&links), &spurs, &mut out);
    for run in out.iter_mut().filter(|run| !run.ramp && run.kind == Structure::Tunnel) {
        for (i, id) in [run.stations[0].0, run.stations.last().unwrap().0].into_iter().enumerate() {
            if !two_way.contains(&id) { continue; }
            if let Some(ends) = twin_portals(id, &main, &links, &directions) {
                run.ends[i] = ends;
                run.split[i] = true;
            }
        }
    }
    follow(&links, Some(&main), None, &BTreeMap::new(), &mut out);
    out.sort_by_key(|run| run.ramp);
    out
}

/// A two-way bore can split into a pair of short one-way tubes just
/// before daylight. The ground above the fork isn't an entrance. Take
/// the surface and cover separately at each mouth, even across way splits.
fn twin_portals(id: u64, main: &Graph, links: &Graph, directions: &BTreeSet<(u64, u64)>) -> Option<[Place; 4]> {
    let key = |n| (Structure::Tunnel, n);
    let (place, branches) = links.get(&key(id))?;
    if main[&key(id)].1.len() != 1 || branches.len() != 2 { return None; }
    let frame = Frame::new(TileId::containing(place[0].to_radians(), place[1].to_radians(), UNIT));
    let point = |p: Place| frame.project(p[0], p[1]);
    let mut mouths = [None; 2];
    for &start in branches {
        let exit = directions.contains(&(id, start));
        let mut line = vec![point(*place)];
        let (mut prev, mut next) = (id, start);
        let mut length = 0.;
        loop {
            let (a, b) = if exit { (prev, next) } else { (next, prev) };
            if main.contains_key(&key(next)) || !directions.contains(&(a, b)) || directions.contains(&(b, a)) { return None; }
            let (at, beyond) = &links[&key(next)];
            let p = point(*at);
            length += line.last()?.distance(p);
            if length > 60. { return None; }
            line.push(p);
            if beyond.len() == 1 {
                if length < 10. { return None; }
                let (lat, lon) = frame.unproject(geom::at(&line, length - 10.)?.0);
                mouths[usize::from(exit)] = Some([*at, [lat, lon]]);
                break;
            }
            if beyond.len() != 2 { return None; }
            (prev, next) = (next, *beyond.iter().find(|&&n| n != prev)?);
        }
    }
    let [[a, b], [c, d]] = [mouths[0]?, mouths[1]?];
    Some([a, b, c, d])
}

/// The rest of a bridge whose mainline ends in mid-air, where it goes on as
/// ramps: the nodes after `id` on the shortest way along them to a bank. The
/// terrain below such a place is a valley or a river, not an abutment.
fn to_bank(id: u64, main: &Graph, links: &Graph) -> Vec<u64> {
    let key = |n| (Structure::Bridge, n);
    let Some((origin, _)) = links.get(&key(id)) else { return vec![] };
    let frame = Frame::new(TileId::containing(origin[0].to_radians(), origin[1].to_radians(), UNIT));
    let at = |n: u64| links.get(&key(n)).map(|(p, _)| frame.project(p[0], p[1]));
    // By millimetres, then by ID, so that every region finds the same way.
    let mut queue = BTreeSet::from([(0u64, id)]);
    let mut from = BTreeMap::from([(id, (0u64, id))]);
    while let Some((far, here)) = queue.pop_first() {
        if from[&here].0 < far { continue; }
        let next = &links[&key(here)].1;
        if here != id && next.len() == 1 && !main.contains_key(&key(here)) {
            let mut nodes = vec![here];
            while let Some(&(_, back)) = from.get(nodes.last().unwrap()).filter(|f| f.1 != id) { nodes.push(back); }
            nodes.reverse();
            return nodes;
        }
        for &n in next {
            // Another mainline has banks of its own.
            if main.contains_key(&key(n)) { continue; }
            let (Some(p), Some(q)) = (at(here), at(n)) else { continue };
            let far = far + (p.distance(q) * 1e3) as u64;
            if from.get(&n).is_none_or(|f| far < f.0) {
                from.insert(n, (far, here));
                queue.insert((far, n));
            }
        }
    }
    vec![]
}

fn follow(graph: &Graph, main: Option<&Graph>, ramps: Option<&Graph>, spurs: &BTreeMap<Vertex, u64>, out: &mut Vec<Run>) {
    let attached = |v| main.is_some_and(|g| g.contains_key(&v));
    let mut used = BTreeSet::new();
    for (&(kind, start), (_, links)) in graph {
        if links.len() != 1 && !attached((kind, start)) { continue; }
        for &next in links {
            if used.contains(&(kind, start, next)) { continue; }
            let mut nodes = vec![start];
            let (mut previous, mut here) = (start, next);
            loop {
                if !used.insert((kind, here, previous)) { break; }
                nodes.push(here);
                let (_, neighbours) = &graph[&(kind, here)];
                let spur = spurs.get(&(kind, here)).copied();
                if neighbours.len() == 1 || attached((kind, here)) || spur == Some(previous) {
                    let place = |id: u64| graph.get(&(kind, id)).or_else(|| ramps?.get(&(kind, id))).unwrap().0;
                    if let Some(ramps) = ramps.filter(|_| kind == Structure::Bridge && spur.is_none()) {
                        let lead = to_bank(start, graph, ramps);
                        nodes.extend(to_bank(here, graph, ramps));
                        nodes.splice(0..0, lead.into_iter().rev());
                    }
                    if let Some(run) = Run::new(place, kind, &nodes, main.is_some() || spur.is_some()) { out.push(run); }
                    break;
                }
                // Unknown height at an ambiguous underground fork.
                if neighbours.len() != 2 && spur.is_none() { break; }
                (previous, here) = (here, *neighbours.iter().find(|&&n| n != previous && spur != Some(n)).unwrap());
            }
        }
    }
}

impl Run {
    fn new(place: impl Fn(u64) -> Place, kind: Structure, nodes: &[u64], ramp: bool) -> Option<Self> {
        let first = place(nodes[0]);
        let frame = Frame::new(TileId::containing(first[0].to_radians(), first[1].to_radians(), UNIT));
        let mut line = vec![];
        let mut stations = vec![];
        let mut length = 0.;
        for &id in nodes {
            let [lat, lon] = place(id);
            let p = frame.project(lat, lon);
            if let Some(&q) = line.last() { length += p.distance(q); }
            stations.push((id, length));
            line.push(p);
        }
        if length <= map_core::MARGIN { return None; }
        // Inside a bore look for cover. At a bridge sample
        // the approach, away from the drop into the valley.
        let ends = [false, true].map(|far| {
            let point = |d| geom::at(&line, if far { length - d } else { d }).unwrap().0;
            let end = point(0.);
            let back = (end - point(10.)).normalize_or_zero();
            [0., 4., 7., 10.].map(|d| {
                let p = if kind == Structure::Bridge { end + back * d } else { point(d) };
                let (lat, lon) = frame.unproject(p);
                [lat, lon]
            })
        });
        Some(Self { ramp, kind, stations, ends, split: [false; 2] })
    }

    fn heights(&self, terrain: &[f64], out: &mut BTreeMap<(Structure, u64), f64>) {
        if terrain.iter().any(|v| !v.is_finite()) { return; }
        let depth = Bore::STREET.depth();
        let mut ends = [0, 4].map(|i| {
            let surface = terrain[i];
            if self.split[i / 4] {
                let portal = |j: usize| terrain[j].min(terrain[j].max(terrain[j + 1]) - depth);
                return (portal(i) + portal(i + 2)) / 2.;
            }
            if self.kind == Structure::Bridge {
                let approach = (terrain[i + 1] + terrain[i + 2] + terrain[i + 3]) / 3.;
                return surface.max(approach - 0.7);
            }
            let over = terrain[i + 1..i + 4].iter().copied().fold(surface, f64::max);
            (over - depth).min(surface)
        });
        let &(last, length) = self.stations.last().unwrap();
        // The terrain over a ramp junction is often a mountain. Use
        // the bore shared by the two roads as the height of the fork.
        let anchors = [self.stations[0].0, last].map(|node| {
            if self.ramp { out.get(&(self.kind, node)).copied() } else { None }
        });
        for (end, h) in ends.iter_mut().zip(anchors) { *end = h.unwrap_or(*end); }
        // A country extract can stop in mid-span at the border.
        if anchors.contains(&None) && (ends[0] - ends[1]).abs() > 0.1 * length {
            let z = if self.kind == Structure::Bridge { ends[0].max(ends[1]) } else { ends[0].min(ends[1]) };
            ends = [anchors[0].or(anchors[1]).unwrap_or(z); 2];
        }
        for &(id, s) in &self.stations {
            out.insert((self.kind, id), ends[0] + (ends[1] - ends[0]) * (s / length));
        }
    }
}

pub fn profiles(items: &[Item], cache: &Path, lock: &Lock) -> Result<BTreeMap<(Structure, u64), f64>, Error> {
    let mut out = BTreeMap::new();
    // Bound the number of DEM tiles decoded at a time.
    for batch in runs(items).chunks(8) {
        let places: Vec<_> = batch.iter().flat_map(|r| r.ends.into_iter().flatten()).collect();
        let heights = dem::points(cache, &lock.files, &places)?;
        for (run, terrain) in batch.iter().zip(heights.chunks_exact(8)) { run.heights(terrain, &mut out); }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_core::fixture;

    #[test]
    fn a_motorway_restaurant_keeps_both_carriageways_at_grade() {
        let frame = fixture::town().frame;
        let point = |x, y| {
            let (lat, lon) = frame.unproject(map_core::P::new(x, y));
            [lat, lon]
        };
        let mut items = vec![Item::way(1, [("building".into(), "retail".into()), ("layer".into(), "1".into())].into(),
            vec![(1, point(-7., -30.)), (2, point(6., -30.)), (3, point(6., 30.)), (4, point(-7., 30.)), (1, point(-7., -30.))]).unwrap()];
        for (id, y, sign) in [(10, -7., 1.), (20, 7., -1.)] {
            let road = |n: u64, x, end| Item::way(id + n, [("highway".into(), "motorway".into())].into(),
                vec![(id + n, point(sign * x, y)), (id + n + 1, point(sign * end, y))]).unwrap();
            let mut passage = road(1, -9., 9.);
            passage.tags.insert("tunnel".into(), "yes".into());
            passage.tags.insert("layer".into(), "-1".into());
            items.extend([road(0, -100., -9.), passage, road(2, 9., 100.)]);
        }
        let mut ordinary = items.clone();
        ordinary[0].tags.remove("layer");
        building_passages(&mut ordinary);
        for i in [2, 5] { assert_eq!(ordinary[i].tags["tunnel"], "yes"); }

        // On the A11 the polygon shares both portal positions with the
        // road, so the building needs no explicit positive layer.
        ordinary[0] = Item::way(1, [("building".into(), "retail".into())].into(),
            vec![(1, point(-9., -30.)), (2, point(9., -30.)), (3, point(9., -7.)), (4, point(9., 30.)),
                 (5, point(-9., 30.)), (6, point(-9., -7.)), (1, point(-9., -30.))]).unwrap();
        building_passages(&mut ordinary);
        assert_eq!(ordinary[2].tags["tunnel"], "building_passage");
        assert_eq!(ordinary[5].tags["tunnel"], "yes");

        let mut buried = items.clone();
        buried[2].tags.insert("location".into(), "underground".into());
        buried[6].tags.insert("tunnel".into(), "yes".into());
        building_passages(&mut buried);
        for i in [2, 5] { assert_eq!(buried[i].tags["tunnel"], "yes"); }

        building_passages(&mut items);
        for i in [2, 5] {
            assert_eq!(items[i].tags["tunnel"], "building_passage");
            assert!(!items[i].tags.contains_key("layer"));
        }
    }

    fn way(from: u64, to: u64, class: &str) -> Item {
        let frame = fixture::town().frame;
        let nodes = [from, to].map(|id| {
            let (lat, lon) = frame.unproject(map_core::P::new(id as f64 * 100., 0.));
            (id, [lat, lon])
        });
        Item::way(from * 100 + to, [("tunnel".into(), "yes".into()), ("highway".into(), class.into())].into(), nodes.to_vec()).unwrap()
    }

    #[test]
    fn a_buried_gallery_shares_the_bore_profile_across_ways() {
        let mut gallery = way(2, 5, "motorway");
        gallery.tags.insert("tunnel".into(), "avalanche_protector".into());
        gallery.tags.insert("covered".into(), "yes".into());
        let bore = way(1, 2, "motorway");
        assert!(runs(&[bore.clone(), gallery.clone()]).is_empty());
        gallery.tags.insert("layer".into(), "-1".into());
        let spans = runs(&[bore, gallery]);
        let [run] = spans.as_slice() else { panic!("expected both parts of one tunnel") };
        assert_eq!(run.kind, Structure::Tunnel);
        assert_eq!(run.stations.iter().map(|p| p.0).collect::<Vec<_>>(), [1, 2, 5]);
        let mut heights = BTreeMap::new();
        run.heights(&[400., 408., 410., 415., 416., 423., 426., 430.], &mut heights);
        assert!((heights[&(Structure::Tunnel, 2)] - 404.).abs() < 0.001);
    }

    #[test]
    fn a_reversed_way_and_a_service_fork_preserve_the_portal_grade() {
        let runs = runs(&[way(4, 2, "motorway"), way(1, 2, "motorway"), way(2, 7, "service")]);
        let [run] = runs.as_slice() else { panic!("expected one bore") };
        let mut heights = BTreeMap::new();
        run.heights(&[400., 406., 408., 410., 415., 419., 417., 420.8], &mut heights);
        assert!((heights[&(Structure::Tunnel, 2)] - 405.).abs() < 1e-3);
        assert_eq!(heights.len(), 3);
        run.heights(&[400., 400., 400., 400., 880., 885., 890., 895.], &mut heights);
        // The extract stopped inside the mountain.
        assert!(heights.values().all(|&z| (z - (400. - Bore::STREET.depth())).abs() < 1e-6));
    }

    #[test]
    fn a_fork_inside_the_hill_takes_its_level_from_the_two_actual_portals() {
        let tube = |from, to, x: f64, y: f64, back: bool| {
            let frame = fixture::town().frame;
            let nodes = [(from, x), (to, x + 12.)].map(|(id, x)| {
                let (lat, lon) = frame.unproject(map_core::P::new(x, if id == 5 { 0. } else { y }));
                (id, [lat, lon])
            });
            let tags = [("highway", "trunk_link"), ("tunnel", "yes"), ("lanes", "1"), ("oneway", if back { "-1" } else { "yes" })];
            Item::way(from * 100 + to, tags.map(|(k, v)| (k.into(), v.into())).into(), nodes.to_vec()).unwrap()
        };
        for back in [true, false] {
            let paths = runs(&[
                way(1, 5, "trunk"),
                tube(5, 6, 500., 4., false), tube(6, 7, 512., 4., false),
                tube(5, 8, 500., -4., back), tube(8, 9, 512., -4., back),
            ]);
            let [run] = paths.as_slice() else { panic!("expected one long bore") };
            let [lat, lon] = run.ends[1][0];
            let end = fixture::town().frame.project(lat, lon);
            if !back {
                // Two exits might lead to unrelated destinations.
                assert!((end.x - 500.).abs() < 0.01);
                continue;
            }
            assert!((end.x - 524.).abs() < 0.01);
            let mut heights = BTreeMap::new();
            run.heights(&[400., 407., 408., 410., 402., 412., 403., 414.], &mut heights);
            assert!((heights[&(Structure::Tunnel, 5)] - 402.5).abs() < 0.01);
        }
    }

    #[test]
    fn a_viaduct_uses_its_banks_and_stops_at_a_tunnel() {
        let mut bridge = way(1, 4, "trunk");
        bridge.tags.remove("tunnel");
        bridge.tags.insert("bridge".into(), "viaduct".into());
        let runs = runs(&[bridge, way(4, 7, "trunk")]);
        assert_eq!(runs.len(), 2);
        let viaduct = runs.iter().find(|r| r.kind == Structure::Bridge).unwrap();
        let mut heights = BTreeMap::new();
        viaduct.heights(&[412., 420., 420., 420., 425., 424., 425., 425.], &mut heights);
        assert_eq!(heights[&(Structure::Bridge, 1)], 419.3);
        assert_eq!(heights[&(Structure::Bridge, 4)], 425.);
        assert!(heights.keys().all(|k| k.0 == Structure::Bridge));
    }

    #[test]
    fn a_viaduct_that_goes_on_as_a_ramp_keeps_its_height_over_the_river() {
        let bridge = |from, to, class| {
            let mut w = way(from, to, class);
            w.tags.remove("tunnel");
            w.tags.insert("bridge".into(), "yes".into());
            w
        };
        // The mainline ends over the river at 5, whose bed is at 414 m. One
        // ramp goes on to a bank at 8 and another, longer one to 12.
        let ways = [bridge(1, 5, "motorway"), bridge(5, 8, "motorway_link"), bridge(5, 12, "motorway_link")];
        for ways in [ways.to_vec(), ways.iter().rev().cloned().collect()] {
            let runs = runs(&ways);
            let main = runs.iter().find(|r| !r.ramp).unwrap();
            let mut nodes: Vec<_> = main.stations.iter().map(|s| s.0).collect();
            nodes.sort_unstable();
            assert_eq!(nodes, [1, 5, 8]);
            let mut heights = BTreeMap::new();
            // Banks at 427 and 420 m.
            let banks = if main.stations[0].0 == 1 { [427., 420.] } else { [420., 427.] };
            main.heights(&banks.map(|h| [h; 4]).concat(), &mut heights);
            assert!((heights[&(Structure::Bridge, 5)] - 423.).abs() < 0.01, "{heights:?}");
            // The ramps then start from there.
            assert_eq!(runs.iter().filter(|r| r.ramp && r.stations.iter().any(|s| s.0 == 5)).count(), 2);
        }
    }

    #[test]
    fn short_disconnected_and_ambiguous_ways_supply_no_reference() {
        assert!(runs(&[way(1, 2, "motorway"), way(4, 5, "trunk")]).is_empty());
        assert!(runs(&[way(1, 4, "trunk"), way(4, 7, "trunk"), way(4, 8, "trunk")]).is_empty());
        assert!(runs(&[way(1, 5, "service")]).is_empty());
    }

    #[test]
    fn a_numbered_motorway_fork_can_have_an_unlabelled_single_lane_exit() {
        let bore = |a, b, n: u8, direction: &str| {
            let mut r = way(a, b, "motorway");
            r.tags.insert("lanes".into(), n.to_string());
            r.tags.insert("oneway".into(), direction.into());
            r
        };
        // Put the exit first in both OSM and node order. The reference
        // must be established on the through bore before solving the exit.
        for (enter, leave) in [("yes", "-1"), ("-1", "yes")] {
            let roads = [bore(6, 1, 1, enter), bore(10, 6, 2, leave), bore(3, 6, 3, enter)];
            let profiles = runs(&roads);
            let [through, exit] = profiles.as_slice() else { panic!("expected the bore and its exit") };
            assert!(!through.ramp && exit.ramp);
            assert_eq!(through.stations.iter().map(|p| p.0).collect::<Vec<_>>(), vec![3, 6, 10]);
            let mut heights = BTreeMap::new();
            through.heights(&[400., 407., 408., 410., 407., 415., 416., 419.], &mut heights);
            exit.heights(&[398., 405., 406., 411., 765., 784., 786., 790.], &mut heights);
            assert!((heights[&(Structure::Tunnel, 6)] - 403.).abs() < 0.001);
        }
        for other in [bore(6, 1, 1, "-1"), bore(6, 1, 2, "yes"), bore(6, 1, 1, "no")] {
            assert!(runs(&[bore(3, 6, 3, "yes"), bore(6, 10, 2, "yes"), other]).is_empty());
        }
    }

    #[test]
    fn split_exit_ramps_start_at_the_main_bore_beneath_the_mountain() {
        let runs = runs(&[way(1, 4, "motorway"), way(4, 7, "motorway"), way(4, 6, "motorway_link"), way(8, 6, "trunk_link")]);
        let [through, exit] = runs.as_slice() else { panic!("expected two profiles") };
        let mut heights = BTreeMap::new();
        through.heights(&[400., 406., 408., 410., 410., 418., 417., 420.], &mut heights);
        let shared = heights[&(Structure::Tunnel, 4)];
        exit.heights(&[800., 800., 800., 800., 420., 428., 427., 430.], &mut heights);
        assert!((shared - 405.).abs() < 0.001);
        assert_eq!(heights[&(Structure::Tunnel, 4)], shared);
        assert!((heights[&(Structure::Tunnel, 6)] - 412.5).abs() < 0.001);
    }
}
