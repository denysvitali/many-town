//! Railway bridges over streets and valleys, the ballast where the ground's
//! coarse grid sags, and platforms as high as a train's floor. Bridges over water are in [`crate::edges`].
use crate::land::{is_track, rails};
use crate::tags::{hidden, length, one_of, yes};
use crate::Site;
use map_core::geom::{self, stroke, Cap};
use map_core::{Bore, Deck, Feature, Geometry, Material, Note, Platform, Polygon, Shape, Structure, MARGIN, P};
use std::collections::{BTreeMap, BTreeSet};

/// From the top of the ballast to the underside, with less where a street
/// below needs the room, and the least that a street must have.
const DEPTH: [f64; 2] = [0.8, 0.45];
const ROOM: f64 = 2.2;
/// A single track's trough.
const TROUGH: f64 = 4.6;
/// How far the ground may lie below a track before it gets a bed.
const SAG: f64 = 0.25;
/// Above the rails: the usual height for level boarding in Europe. How far
/// from the middle of the track its edge is, and how far away a track may be.
const BOARDING: f64 = 0.55;
const EDGE: f64 = 1.6;
const NEAR: f64 = 6.;
/// Slopes become steps of this height.
const RISER: f64 = 0.04;

fn on_rails(f: &Feature) -> bool {
    one_of(f, "railway", &["rail", "light_rail", "narrow_gauge"])
}

fn line_of(f: &Feature) -> Option<&[(u64, P)]> {
    match &f.geometry {
        Geometry::Line(nodes) if nodes.len() > 1 => Some(nodes),
        _ => None,
    }
}

/// A track from one bank to the other, across way splits.
struct Track<'a> {
    ways: Vec<(&'a Feature, Vec<P>)>,
    line: Vec<P>,
    /// Of the ballast, at both ends.
    ends: [f64; 2],
    /// Where the ground is as high, if that is farther on.
    leads: [Option<P>; 2],
}

impl Track<'_> {
    fn height(&self, p: P) -> f64 {
        let n = geom::length(&self.line).max(1e-6);
        self.ends[0] + (self.ends[1] - self.ends[0]) * (geom::project(&self.line, p).0 / n)
    }
}

/// The surveyed terrain. The ground made of it is coarser, and sags beside a
/// wall by up to one cell.
fn terrain(site: &Site, p: P) -> f64 {
    site.inputs.terrain.at(p).unwrap_or_else(|| site.ground.at(p))
}

/// The height some metres before an end: at the very edge the terrain already
/// falls off into the street or the valley.
fn bank(site: &Site, end: P, out: P, metre: f64) -> f64 {
    let mut heights = [0., 3., 6., 9.].map(|d| terrain(site, end + out * d * metre));
    heights.sort_by(f64::total_cmp);
    (heights[1] + heights[2]) / 2.
}

/// A short channel can cut through the ballast beside a road bridge
/// even where the railway has no bridge tags. Span only the wet part,
/// landing far enough back to sample the dry bank on each side.
fn channel<'a>(site: &Site, f: &'a Feature) -> Option<Track<'a>> {
    let line: Vec<_> = line_of(f)?.iter().map(|n| n.1).collect();
    let m = site.inputs.frame.metre(line[0]);
    let length = geom::length(&line);
    if !(16. * m..(MARGIN - 20.) * m).contains(&length) { return None; }
    let n = (length / (2. * m)).ceil() as usize;
    let step = length / n as f64;
    let wet = |i: usize| geom::at(&line, i as f64 * step).is_some_and(|(p, _)| site.wet.contains(p));
    let first = (0..=n).find(|&i| wet(i))?;
    let last = (first..=n).rfind(|&i| wet(i))?;
    if first < 4 || last + 4 > n || !(2..=20).contains(&(last - first)) || !(first..=last).all(wet) { return None; }
    let (middle, along) = geom::at(&line, (first + last) as f64 * step / 2.)?;
    if !site.roads.decks.iter().any(|d| {
        if d.structure != Structure::Bridge { return false; }
        let (station, distance) = geom::project(&d.line, middle);
        distance < 25. * m && geom::at(&d.line, station).is_some_and(|(_, dir)| along.dot(dir).abs() > 0.9)
    }) { return None; }
    let start = (first - 4) as f64 * step;
    let end = (last + 4) as f64 * step;
    let (a, u) = geom::at(&line, start)?;
    let (b, v) = geom::at(&line, end)?;
    let ends = [bank(site, a, -u, m), bank(site, b, v, m)].map(|h| h + 0.04);
    if (ends[0] - ends[1]).abs() > (end - start) * 0.05 { return None; }
    let line = geom::slice(&line, start, end);
    Some(Track { ways: vec![(f, line.clone())], line, ends, leads: [None; 2] })
}

fn tracks<'a>(site: &Site<'a>) -> Vec<Track<'a>> {
    let ways: Vec<_> = site.inputs.features.iter().filter(|f| on_rails(f) && yes(f, "bridge") && !hidden(f)).filter_map(|f| Some((f, line_of(f)?))).collect();
    let mut at: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (i, (_, line)) in ways.iter().enumerate() {
        for (id, _) in [line[0], line[line.len() - 1]] { at.entry(id).or_default().push(i); }
    }
    // On to the next way as long as there is only one.
    let next = |i: usize, node: u64| match at[&node][..] { [a, b] if a != b => Some(if a == i { b } else { a }), _ => None };
    let ends = |i: usize| { let l = ways[i].1; [l[0].0, l[l.len() - 1].0] };
    let mut used = vec![false; ways.len()];
    let mut out = vec![];
    for first in 0..ways.len() {
        if used[first] { continue; }
        let (mut i, mut node) = (first, ends(first)[0]);
        while let Some(j) = next(i, node).filter(|&j| j != first) {
            (i, node) = (j, ends(j)[usize::from(ends(j)[0] == node)]);
        }
        let mut parts = vec![];
        let mut line: Vec<P> = vec![];
        loop {
            if std::mem::replace(&mut used[i], true) { break; }
            let mut points: Vec<P> = ways[i].1.iter().map(|n| n.1).collect();
            if ends(i)[0] != node { points.reverse(); }
            line.extend(&points[usize::from(!line.is_empty())..]);
            parts.push((ways[i].0, points));
            node = ends(i)[usize::from(ends(i)[0] == node)];
            match next(i, node) { Some(j) => i = j, None => break }
        }
        let metre = site.inputs.frame.metre(line[0]);
        // Only what every unit it touches knows from end to end.
        let n = geom::length(&line) / metre;
        if !(3. ..MARGIN - 20.).contains(&n) { continue; }
        let last = line.len() - 1;
        let banks = [(line[0], line[1]), (line[last], line[last - 1])].map(|(end, before)| bank(site, end, (end - before).normalize_or_zero(), metre) + 0.04);
        // On over the sagging ground behind the abutment, to where both meet.
        let lead = |end: P, before: P, height: f64| {
            let out = (end - before).normalize_or_zero();
            (0..=10).map(|d| end + out * f64::from(d) * metre).find(|&p| site.ground.at(p) > height - 0.12).filter(|p| *p != end)
        };
        let leads = [lead(line[0], line[1], banks[0]), lead(line[last], line[last - 1], banks[1])];
        out.push(Track { ways: parts, line, ends: banks, leads });
    }
    if !site.water.is_empty() && site.roads.decks.iter().any(|d| d.structure == Structure::Bridge) {
        out.extend(site.inputs.features.iter().filter(|f| f.is("railway", "rail") && is_track(f) && f.tag("bridge").is_none())
            .filter_map(|f| channel(site, f)));
    }
    out
}

/// Cuts a shape across a line into pieces that are level enough.
pub(super) fn pieces(shape: &Shape, line: &[P], rise: f64) -> Vec<Shape> {
    let total = geom::length(line);
    let n = (rise.abs() / RISER).ceil().clamp(1., (total / 0.5).max(1.)) as usize;
    if n == 1 { return vec![shape.clone()]; }
    let [lo, hi] = shape.bounds();
    let far = (hi - lo).length() + 10.;
    let across = |i: usize| geom::at(line, total * i as f64 / n as f64).unwrap_or((line[0], P::X));
    (0..n).map(|i| {
        let ((mut a, u), (mut b, v)) = (across(i), across(i + 1));
        // What lies before and beyond the line goes with its ends.
        if i == 0 { a -= u * far; }
        if i + 1 == n { b += v * far; }
        shape.and(&Polygon::quad([a - u.perp() * far, b - v.perp() * far, b + v.perp() * far, a + u.perp() * far]).into())
    }).collect()
}

/// A long viaduct across open water can fork into separate road and
/// railway approaches. Follow the tracks even across switches, where a
/// bank-to-bank profile is unknowable. Keep the deck level above the water.
fn viaducts(site: &Site, out: &mut Vec<Platform>) -> BTreeSet<map_core::Id> {
    let mut used = BTreeSet::new();
    for f in site.inputs.features.iter().filter(|f| f.is("man_made", "bridge") && f.is("bridge", "viaduct") && !hidden(f)) {
        let Geometry::Area(area) = &f.geometry else { continue };
        let [lo, hi] = area.bounds();
        if (hi - lo).length() < MARGIN { continue; }
        let span = Shape::from(area.clone());
        let mut ways = vec![];
        for way in site.inputs.features.iter().filter(|w| on_rails(w) && yes(w, "bridge") && !hidden(w) && !used.contains(&w.id)) {
            if matches!((way.tag("layer"), f.tag("layer")), (Some(a), Some(b)) if a != b) { continue; }
            let Some(nodes) = line_of(way) else { continue };
            let line: Vec<_> = nodes.iter().map(|n| n.1).collect();
            if !geom::overlaps(geom::bounds(&line), [lo - 100., hi + 100.]) { continue; }
            ways.push((way, line));
        }
        if ways.is_empty() { continue; }
        // The surveyed outline can end before the last points on the bank.
        let approach = span.buffer(100.);
        ways.retain(|(_, line)| {
            let len = geom::length(line);
            len > 0. && approach.clip(line, true).iter().map(|l| geom::length(l)).sum::<f64>() > 0.95 * len
        });
        // Follow only tracks connected to the surveyed deck. A nearby
        // independent bridge can fall entirely inside the approach buffer.
        let mut connected = BTreeSet::new();
        let ends = |way| {
            let nodes = line_of(way).unwrap();
            [nodes[0].0, nodes[nodes.len() - 1].0]
        };
        for (way, line) in &ways {
            if !span.clip(line, true).is_empty() { connected.extend(ends(way)); }
        }
        loop {
            let n = connected.len();
            for (way, _) in &ways {
                let ids = ends(way);
                if ids.iter().any(|id| connected.contains(id)) { connected.extend(ids); }
            }
            if connected.len() == n { break; }
        }
        ways.retain(|(way, _)| connected.contains(&ends(way)[0]));
        if ways.is_empty() { continue; }
        let beds = ways.iter().flat_map(|(_, line)| stroke(line, TROUGH * site.inputs.frame.metre(line[0]), Cap::Butt).0);
        let mut deck = Shape::union(beds).close(8.);
        if deck.is_empty() { continue; }
        for road in &site.roads.decks {
            if road.structure == Structure::Bridge && geom::overlaps(deck.bounds(), road.outline.bounds()) {
                deck = deck.minus(&road.outline);
            }
        }
        let wet = deck.and(&span);
        let Some((area, water)) = site.water.iter().map(|(shape, level)| {
            (shape.and(&wet).area(), *level)
        }).max_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
        if area < TROUGH * 50. { continue; }
        // Approximate clearance on low causeways. Leave high bridges
        // with known land elevations to the bank-based profile below.
        if ways.iter().flat_map(|(_, line)| [line[0], line[line.len() - 1]]).any(|p| {
            site.inputs.terrain.at(p).is_some_and(|h| h > water + 8.)
        }) { continue; }
        let top = water + 3.;
        for polygon in &deck.0 {
            out.push(Platform { id: f.id, material: Material::Ballast, rgb: 0, polygon: polygon.clone(), top, bottom: top - DEPTH[0], piles: None });
        }
        // Darker beds beneath each pair of rails, merged at switches.
        let beds = ways.iter().flat_map(|(_, line)| stroke(line, 2.65 * site.inputs.frame.metre(line[0]), Cap::Butt).0);
        for polygon in Shape::union(beds).and(&deck).0 {
            out.push(Platform { id: f.id, material: Material::Ballast, rgb: 0x655951, polygon, top: top + 0.03, bottom: top, piles: None });
        }
        for (way, line) in ways {
            used.insert(way.id);
            for rail in rails(way, &line) {
                for polygon in rail.and(&deck).0 {
                    out.push(Platform { id: way.id, material: Material::Rail, rgb: 0, polygon, top: top + 0.08, bottom: top, piles: None });
                }
            }
        }
    }
    used
}

/// A road and railway can share the roof of a short water passage.
/// Only join a narrow gap between parallel spans where the photo shows
/// continuous ground or paving. Leave water and shadows open.
fn shoulders(site: &Site, tracks: &[Track], bed: &Shape, out: &mut Vec<map_core::Shoulder>) {
    let Some(photo) = site.inputs.photo.as_ref().filter(|p| p.resolution <= 0.3) else { return };
    let mut taken = bed.clone();
    for t in tracks {
        let Some((p, u)) = geom::at(&t.line, geom::length(&t.line) / 2.) else { continue };
        let m = site.inputs.frame.metre(p);
        let Some((water, level)) = site.water.iter().find(|(s, _)| s.contains(p)) else { continue };
        for deck in &site.roads.decks {
            if deck.structure != Structure::Bridge { continue; }
            let (s, distance) = geom::project(&deck.line, p);
            if distance > 17. * m { continue; }
            let Some((q, v)) = geom::at(&deck.line, s) else { continue };
            if u.dot(v).abs() < 0.96 || !water.contains(q) { continue; }
            let top = t.height(p);
            let road = deck.height(q);
            if (top - road).abs() > 3.5 || top.min(road) - level < 2. { continue; }
            let half = TROUGH * m / 2.;
            let side = u.perp() * u.perp_dot(q - p).signum();
            let Some(edge) = (1..=32).map(|i| half + f64::from(i) * m / 4.)
                .find(|&d| deck.outline.contains(p + side * d)) else { continue };
            // A second track or a different bridge owns this side.
            if taken.contains(p + side * (half + 0.2 * m)) { continue; }
            let mut solid = 0;
            let mut grass = 0;
            for i in -3..=3 {
                for j in 1..=3 {
                    let x = p + u * (f64::from(i) * m) + side * (half + (edge - half) * f64::from(j) / 4.);
                    let Some([r, g, b]) = photo.at(x) else { continue };
                    if g > b + 9. && g > r - 8. && g > 65. {
                        grass += 1;
                        solid += 1;
                    } else if r.min(g).min(b) > 72. && r.max(g).max(b) - r.min(g).min(b) < 38. {
                        solid += 1;
                    }
                }
            }
            if solid < 16 { continue; }
            let a = t.line[0];
            let b = t.line[t.line.len() - 1];
            // Stop at the facing kerb even where the road deck ends
            // before the embankment. A small overlap takes up the bend.
            let across = side * (edge + 0.35 * m);
            let band = Shape::from(Polygon::quad([a, b, b + across, a + across]));
            // The retaining face follows the cut a few metres behind
            // the waterline. Seat the shoulder on that dry ground too.
            let wet = band.and(water);
            if wet.is_empty() || !wet.and(&site.roads.asphalt).is_empty() { continue; }
            let mut shape = wet.buffer(4. * m).and(&band).minus(&taken)
                .minus(&site.roads.asphalt).minus(&site.roads.sidewalk);
            for d in &site.roads.decks {
                if geom::overlaps(band.bounds(), d.outline.bounds()) { shape = shape.minus(&d.outline); }
            }
            if shape.is_empty() { continue; }
            taken = taken.or(&shape);
            for polygon in shape.0 {
                let material = if grass >= 6 { Material::Grass } else { Material::Ballast };
                out.push(map_core::Shoulder {
                    polygon, material, across: [p + side * half, p + side * edge],
                    heights: [top - 0.05, road + 0.1], bottom: top.min(road) - 0.7,
                });
            }
        }
    }
}

/// Spans that no other stage has drawn, `out` holding those over water.
pub fn bridges(site: &Site, verges: &mut Vec<map_core::Shoulder>, out: &mut Vec<Platform>, notes: &mut Vec<Note>) {
    let used = viaducts(site, out);
    let mut left: Vec<_> = tracks(site).into_iter().filter(|t| {
        if t.ways.iter().any(|(way, _)| used.contains(&way.id)) { return false; }
        let Some((middle, along)) = geom::at(&t.line, geom::length(&t.line) / 2.) else { return false };
        !out.iter().any(|p| p.material == Material::Ballast && p.polygon.contains(middle))
            // A road bridge that also carries rails.
            && !site.roads.roads.iter().filter(|r| r.structure == Structure::Bridge).any(|r| {
                let (station, away) = geom::project(&r.line, middle);
                away < r.width / 2. + 0.5 && geom::at(&r.line, station).is_some_and(|(_, d)| d.dot(along).abs() > 0.9)
            })
    }).collect();
    let mut spans: Vec<(Vec<Track>, Shape)> = vec![];
    for f in site.inputs.features.iter().filter(|f| f.is("man_made", "bridge") && !hidden(f)) {
        let Geometry::Area(area) = &f.geometry else { continue };
        let shape = Shape::from(area.clone());
        let (on, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|t| {
            let same = !matches!((t.ways[0].0.tag("layer"), f.tag("layer")), (Some(a), Some(b)) if a != b);
            same && shape.clip(&t.line, true).iter().map(|l| geom::length(l)).sum::<f64>() > 0.8 * geom::length(&t.line)
        });
        left = rest;
        if !on.is_empty() { spans.push((on, shape)); }
    }
    // Parallel inferred tracks over one channel share a single grade.
    let mut channels: Vec<_> = left.extract_if(.., |t| t.ways[0].0.tag("bridge").is_none()).collect();
    if !channels.is_empty() {
        let bed = Shape::union(channels.iter().flat_map(|t| stroke(&t.line, TROUGH * site.inputs.frame.metre(t.line[0]), Cap::Butt).0));
        shoulders(site, &channels, &bed, verges);
        while let Some(t) = channels.pop() {
            let Some((p, u)) = geom::at(&t.line, geom::length(&t.line) / 2.) else { continue };
            let m = site.inputs.frame.metre(p);
            let height = t.height(p);
            let mut group = vec![t];
            group.extend(channels.extract_if(.., |other| {
                let (s, d) = geom::project(&other.line, p);
                d < TROUGH * m && (height - other.height(p)).abs() < 0.5
                    && geom::at(&other.line, s).is_some_and(|(_, v)| u.dot(v).abs() > 0.98)
            }));
            let shape = Shape::union(group.iter().flat_map(|r| stroke(&r.line, TROUGH * m, Cap::Butt).0));
            spans.push((group, shape));
        }
    }
    // Without an outline each track has a trough. Two side by side share the edge.
    spans.extend(left.into_iter().map(|t| {
        let shape = stroke(&t.line, TROUGH * site.inputs.frame.metre(t.line[0]), Cap::Butt);
        (vec![t], shape)
    }));
    let mut taken = Shape::default();
    for (on, shape) in spans {
        let leads = on.iter().flat_map(|t| {
            let ends = [t.line[0], t.line[t.line.len() - 1]];
            ends.into_iter().zip(t.leads).filter_map(|(a, b)| Some([a, b?]))
        });
        let leads: Vec<[P; 2]> = leads.collect();
        let shape = leads.iter().fold(shape, |s, l| s.or(&stroke(l, TROUGH * site.inputs.frame.metre(l[0]), Cap::Butt))).minus(&taken);
        if shape.is_empty() { continue; }
        taken = taken.or(&shape);
        // The longest is the reference, tracks beside it hardly differ.
        let main = on.iter().max_by(|a, b| geom::length(&a.line).total_cmp(&geom::length(&b.line))).unwrap();
        let mut depth = DEPTH[0];
        for road in site.roads.roads.iter().filter(|r| r.structure == Structure::Ground && geom::overlaps(shape.bounds(), geom::bounds(&r.line))) {
            for part in shape.clip(&road.line, true) {
                for w in part.windows(2) {
                    let p = (w[0] + w[1]) / 2.;
                    depth = f64::min(depth, main.height(p) - site.ground.floor(p) - 4.2);
                }
            }
        }
        // The map has one of the two at the wrong height.
        if depth < DEPTH[1] - (4.2 - ROOM) {
            let at = main.line[0];
            notes.push(Note { at, stage: "rail", text: format!("no room for a railway bridge above the street at {}", main.ways[0].0.id.describe()) });
            continue;
        }
        let depth = depth.max(DEPTH[1]);
        let id = main.ways[0].0.id;
        for part in pieces(&shape, &main.line, main.ends[1] - main.ends[0]) {
            let Some(middle) = part.0.iter().max_by(|a, b| a.area().total_cmp(&b.area())).map(Polygon::centroid) else { continue };
            let top = main.height(middle);
            for polygon in &part.0 {
                out.push(Platform { id, material: Material::Ballast, rgb: 0, polygon: polygon.clone(), top, bottom: top - depth, piles: None });
            }
            let way = on[0].ways[0].0;
            for (way, line) in on.iter().flat_map(|t| &t.ways).map(|(w, l)| (*w, &l[..])).chain(leads.iter().map(|l| (way, &l[..]))) {
                for rail in rails(way, line) {
                    for polygon in rail.and(&part).0 {
                        out.push(Platform { id: way.id, material: Material::Rail, rgb: 0, polygon, top: top + 0.08, bottom: top, piles: None });
                    }
                }
            }
        }
    }
}

/// Tunnels whose roof can show, or lie close below the ground.
fn roofs<'a>(site: &Site<'a>) -> Vec<&'a Deck> {
    site.roads.decks.iter().filter(|d| d.structure == Structure::Tunnel).collect()
}

/// The top of a tunnel's roof at a place.
fn roof(site: &Site, deck: &Deck, p: P) -> f64 {
    deck.ceiling(p, site.ground.at(p)) + Bore::COVER
}

/// The ground has one height every 7 m or so. Beside a street in a cut that
/// isn't enough for a narrow embankment, whose tracks would run through a dip.
/// There a bed carries them at the surveyed height.
pub fn beds(site: &Site, out: &mut Vec<Platform>) {
    const APART: f64 = 2.;
    /// Of a rack railway.
    const STEEPEST: f64 = 0.3;
    let mut taken = Shape::union(out.iter().filter(|p| p.material == Material::Ballast).map(|p| p.polygon.clone()));
    let mut parts = vec![];
    let tunnels = roofs(site);
    for f in site.inputs.features.iter().filter(|f| on_rails(f) && is_track(f)) {
        let Some(nodes) = line_of(f) else { continue };
        let line: Vec<P> = nodes.iter().map(|n| n.1).collect();
        let m = site.inputs.frame.metre(line[0]);
        let n = (geom::length(&line) / m / APART).ceil().max(1.) as usize;
        let at = |k: usize| geom::at(&line, geom::length(&line) * k as f64 / n as f64).map_or(line[0], |a| a.0);
        // Neither on a street nor far outside.
        let free = |p: P| p.abs().max_element() < site.half + 20. && !site.asphalt.within(p, TROUGH / 2.) && !site.wet.contains(p)
            // Above a tunnel the survey can still show the cut it was built in.
            && !tunnels.iter().any(|d| {
                let reach = P::splat(TROUGH / 2. * m);
                let [lo, hi] = d.outline.bounds();
                geom::overlaps([lo - reach, hi + reach], [p; 2]) && terrain(site, p).min(site.ground.at(p)) - 1. < roof(site, d, p)
                    && (d.outline.contains(p) || d.outline.0.iter().flat_map(|o| &o.rings).any(|r| (0..r.len()).any(|i| geom::project(&[r[i], r[(i + 1) % r.len()]], p).1 < reach.x)))
            });
        let level = |k: usize| {
            let near = [k.saturating_sub(1), k, (k + 1).min(n)].map(|k| terrain(site, at(k)));
            near.iter().sum::<f64>() / 3. + 0.04
        };
        // Where the survey dives, it shows a channel or a street and not the track.
        let dives = |k: usize| [k.saturating_sub(1), (k + 1).min(n)].iter().any(|&j| (level(j) - level(k)).abs() > STEEPEST * APART);
        let sag: Vec<f64> = (0..=n).map(|k| if free(at(k)) && !dives(k) { level(k) - site.ground.at(at(k)) } else { 0. }).collect();
        let mut k = 0;
        while k <= n {
            if sag[k] < SAG { k += 1; continue; }
            // On both sides to where the two meet.
            let (mut a, mut b) = (k, k);
            while a > 0 && sag[a - 1] > 0.1 { a -= 1; }
            while b < n && sag[b + 1] > 0.1 { b += 1; }
            k = b + 1;
            let mut from = a;
            while from < b {
                let mut to = from + 1;
                while to < b && (level(to + 1) - level(from)).abs() < RISER { to += 1; }
                let run: Vec<P> = (from..=to).map(at).collect();
                let (top, low) = ((level(from) + level(to)) / 2., (from..=to).map(|k| site.ground.at(at(k))).fold(f64::INFINITY, f64::min));
                let shape = stroke(&run, TROUGH * m, Cap::Butt).minus(&taken);
                taken = taken.or(&shape);
                for rail in rails(f, &run) {
                    parts.extend(rail.0.into_iter().map(|polygon| Platform { id: f.id, material: Material::Rail, rgb: 0, polygon, top: top + 0.08, bottom: top, piles: None }));
                }
                parts.extend(shape.0.into_iter().map(|polygon| Platform { id: f.id, material: Material::Ballast, rgb: 0, polygon, top, bottom: low.min(top - 0.3) - 0.5, piles: None }));
                from = to;
            }
        }
    }
    out.extend(parts);
}

/// Platforms beside a railway stand above its rails. `spans` are the bridges:
/// a platform on one hangs in the air as they do.
pub fn platforms(site: &Site, spans: &[Platform]) -> Vec<Platform> {
    let mut lines: Vec<Vec<P>> = vec![];
    for f in &site.inputs.features {
        if on_rails(f) && (is_track(f) || yes(f, "bridge") && !hidden(f)) {
            if let Some(line) = line_of(f) { lines.push(line.iter().map(|n| n.1).collect()); }
        }
    }
    if lines.is_empty() { return vec![]; }
    let decks: Vec<_> = spans.iter().filter(|p| p.material == Material::Ballast).collect();
    let over = |p: P| decks.iter().find(|d| d.polygon.contains(p)).map(|d| d.top);
    let mut out = vec![];
    let mut taken = Shape::default();
    let tunnels = roofs(site);
    for f in &site.inputs.features {
        if !(f.is("railway", "platform") || f.is("public_transport", "platform")) || hidden(f) || yes(f, "covered") && f.tag("layer").is_some_and(|l| l.starts_with('-')) { continue; }
        let metre = |p: P| site.inputs.frame.metre(p);
        let whole = match &f.geometry {
            Geometry::Area(a) => Shape::from(a.clone()),
            Geometry::Line(l) if l.len() > 1 => {
                let line: Vec<P> = l.iter().map(|n| n.1).collect();
                stroke(&line, length(f, "width").unwrap_or(3.).clamp(1.5, 15.) * metre(line[0]), Cap::Butt)
            }
            _ => continue,
        };
        let [lo, hi] = whole.bounds();
        if whole.is_empty() || lo.max(-hi).max_element() > site.half + 60. || (hi - lo).max_element() > 2. * MARGIN { continue; }
        let m = metre((lo + hi) / 2.);
        let near: Vec<_> = lines.iter().filter(|l| geom::overlaps([lo - NEAR * m, hi + NEAR * m], geom::bounds(l.iter()))).collect();
        let nearest = |p: P| near.iter().map(|l| { let (s, d) = geom::project(l, p); (d, geom::at(l, s).map_or(p, |a| a.0)) }).min_by(|a, b| a.0.total_cmp(&b.0));
        // The long axis, and the height of the track along it.
        let Some(ring) = whole.0.iter().max_by(|a, b| a.area().total_cmp(&b.area())).map(|p| &p.rings[0]) else { continue };
        let (centre, along, half) = geom::oriented_box(ring);
        let (mut sums, mut beside) = ([0.; 5], 0);
        let steps = (2. * half.x / (4. * m)).ceil().max(1.) as i32;
        for k in 0..=steps {
            let x = half.x * (2. * f64::from(k) / f64::from(steps) - 1.);
            let p = centre + along * x;
            let Some((d, q)) = nearest(p) else { continue };
            if d > half.y + NEAR * m { continue; }
            beside += 1;
            let h = over(q).unwrap_or_else(|| terrain(site, q));
            for (sum, v) in sums.iter_mut().zip([1., x, h, x * x, x * h]) { *sum += v; }
        }
        // Most of it, or a bus stop at a station would rise with it.
        if beside * 3 < (steps + 1) * 2 { continue; }
        let [n, x, h, xx, xh] = sums;
        let spread = n * xx - x * x;
        // No railway stops trains on more than a few per cent.
        let slope = if spread > 1e-6 { ((n * xh - x * h) / spread).clamp(-0.04, 0.04) } else { 0. };
        let level = (h - slope * x) / n + length(f, "height").filter(|h| (0.15..1.4).contains(h)).unwrap_or(BOARDING);
        let clear = Shape::union(near.iter().flat_map(|l| stroke(l, 2. * EDGE * m, Cap::Butt).0));
        let shape = whole.minus(&clear).minus(&taken);
        taken = taken.or(&shape);
        let line = [centre - along * half.x, centre + along * half.x];
        let slab = BOARDING + 0.3;
        // Over a street or a tunnel it is a slab, if there is room for one.
        let area = shape.bounds();
        let streets = Shape::union(site.roads.asphalt.0.iter().filter(|p| geom::overlaps(p.bounds(), area)).cloned()).and(&shape);
        let mut shape = shape.minus(&streets);
        for part in pieces(&streets, &line, slope * 2. * half.x) {
            for polygon in part.0.into_iter().filter(|p| p.area() > 0.5) {
                let middle = polygon.centroid();
                let top = level + slope * (middle - centre).dot(along);
                if top - slab < site.ground.floor(middle) + ROOM { continue; }
                out.push(Platform { id: f.id, material: Material::Concrete, rgb: 0, polygon, top, bottom: top - slab, piles: None });
            }
        }
        let mut parts = vec![];
        for d in tunnels.iter().filter(|d| geom::overlaps(d.outline.bounds(), area)) {
            let above = shape.and(&d.outline);
            shape = shape.minus(&d.outline);
            parts.push((above, Some(*d)));
        }
        parts.push((shape, None));
        for (part, tunnel) in parts.iter().flat_map(|(s, d)| pieces(s, &line, slope * 2. * half.x).into_iter().map(move |p| (p, d))) {
            for polygon in part.0.into_iter().filter(|p| p.area() > 0.5) {
                let middle = polygon.centroid();
                let top = level + slope * (middle - centre).dot(along);
                let foot = polygon.rings[0].iter().map(|&p| site.ground.at(p)).fold(f64::INFINITY, f64::min);
                let hangs = over(middle).is_some() || yes(f, "bridge") && top - foot > 2.;
                let bottom = if hangs { top - slab } else { (foot - 0.2).max(top - 3.) };
                let bottom = tunnel.map_or(bottom, |d| bottom.max(roof(site, d, middle)));
                if top - bottom < 0.1 { continue; }
                out.push(Platform { id: f.id, material: Material::Concrete, rgb: 0, polygon, top, bottom, piles: None });
            }
        }
    }
    out
}
