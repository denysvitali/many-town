//! A land survey draws what is seen from above. The sidewalks and islands
//! on a bridge are in the same layer as the kerbs on the ground, without a
//! level, and would lie right across the road that passes below.
use super::{band, footing, Kerbs};
use crate::graph::Network;
use crate::index::Index;
use crate::tags;
use map_core::{geom, Deck, Frame, Geometry, Inputs, Note, Polygon, Road, Roads, Shape, Structure, P};

/// How far a survey and a bridge from OpenStreetMap may lie apart, metres.
/// Twice that also covers the gap between two decks.
const OFF: f64 = 3.;

fn highway(road: &Road) -> bool {
    matches!(tags::kind(&road.class), "motorway" | "trunk")
}

/// Kerbs from one edge of a carriageway to the other.
struct Bar {
    /// Where the centreline is in the middle of it.
    at: P,
    /// What of it lies on the pavement.
    pavement: Shape,
}

/// Neighbours in the survey share an edge, give or take a rounding.
fn joined(raised: &Shape, bounds: [P; 2], m: f64) -> Shape {
    Shape(raised.0.iter().filter(|p| geom::overlaps(p.bounds(), bounds)).cloned().collect()).buffer(0.02 * m)
}

/// Whatever raised surface reaches across all lanes of a road. A median, a
/// refuge or a kerb a little out of place leaves at least one edge free.
fn bars(raised: &Kerbs, index: &Index, road: &Road, [left, right]: [f64; 2], frame: &Frame) -> Vec<Bar> {
    let mut out = vec![];
    let mut station = 0.;
    for (inside, part) in raised.split(index, &road.line) {
        let (from, length) = (station, geom::length(&part));
        station += length;
        if !inside { continue; }
        let Some((at, _)) = geom::at(&part, length / 2.) else { continue };
        let m = frame.metre(at);
        // At a skew crossing the edges are reached well before or after.
        let reach = 3. * road.width;
        let line = geom::slice(&road.line, (from - reach).max(0.), station + reach);
        if line.len() < 2 { continue; }
        let around = band(&line, left, right);
        let bounds = around.bounds();
        let Some(pavement) = joined(raised.shape, bounds, m).and(&around).0.into_iter().find(|p| p.contains(at)).map(Shape::from) else { continue };
        let edge = road.width * 0.4;
        if [-edge, edge].iter().any(|&side| pavement.clip(&geom::offset(&line, side), true).is_empty()) { continue; }
        out.push(Bar { at, pavement });
    }
    out
}

/// Bridges of any kind, with the nodes where their own approaches begin.
struct Spans(Vec<([u64; 2], Shape)>);

impl Spans {
    fn new(inputs: &Inputs, net: &Network, decks: &[Deck]) -> Self {
        // Not beyond a bridge's ends, where the sidewalk is on the ground.
        let strip = |line: &[P], width: f64| geom::stroke(line, width + 2. * OFF * inputs.frame.metre(line[0]), geom::Cap::Butt);
        let mut out: Vec<_> = decks.iter().filter(|d| d.structure == Structure::Bridge).flat_map(|d| {
            d.roads.iter().map(|&r| {
                let road = &net.roads[r];
                let half = road.width / 2. + road.left.sidewalk.max(road.right.sidewalk);
                ([road.from, road.to], strip(&road.line, 2. * half))
            })
        }).collect();
        // Those for trains and on foot have no deck here.
        for f in &inputs.features {
            let wide = if f.tag("railway").is_some() { 5. } else if f.tag("highway").is_some() && !tags::drivable(&f.tags) { 3. } else { continue };
            let Geometry::Line(nodes) = &f.geometry else { continue };
            if tags::structure(&f.tags) != Structure::Bridge { continue; }
            let [first, .., last] = nodes.as_slice() else { continue };
            let line: Vec<P> = nodes.iter().map(|n| n.1).collect();
            out.push(([first.0, last.0], strip(&line, wide * inputs.frame.metre(first.1))));
        }
        Self(out)
    }

    /// What passes above a road here. Its own bridge farther along doesn't.
    fn above(&self, road: &Road, at: P) -> Shape {
        let own = |ends: &[u64; 2]| ends.iter().any(|n| *n == road.from || *n == road.to);
        Shape::union(self.0.iter().filter(|(ends, s)| !own(ends) && geom::overlaps(s.bounds(), [at, at]) && s.contains(at)).flat_map(|s| s.1.0.clone()))
    }
}

/// Takes what belongs to a bridge off the ground. Returns the asphalt that
/// goes on below. A street may well cross a sidewalk where nothing is
/// overhead, a motorway never does.
pub(super) fn lift(inputs: &Inputs, net: &Network, decks: &[Deck], walk: &mut Shape, island: &mut Shape) -> Shape {
    if walk.is_empty() && island.is_empty() { return Shape::default(); }
    let raised = Shape(walk.0.iter().chain(&island.0).cloned().collect());
    let kerbs = Kerbs::new(&raised);
    let index = kerbs.index();
    let spans = Spans::new(inputs, net, decks);
    let edges = footing(inputs);
    let (mut gone, mut road) = (vec![], vec![]);
    for r in net.roads.iter().filter(|r| r.structure == Structure::Ground) {
        for bar in bars(&kerbs, &index, r, edges(r), &inputs.frame) {
            let above = spans.above(r, bar.at);
            if above.is_empty() && !highway(r) { continue; }
            // All of it along the bridge, also on the verges.
            if !above.is_empty() {
                let deck = joined(&raised, above.bounds(), inputs.frame.metre(bar.at)).and(&above);
                gone.extend(deck.0.into_iter().filter(|p| !bar.pavement.and(&p.clone().into()).is_empty()));
            }
            gone.extend(bar.pavement.0.iter().cloned());
            road.extend(bar.pavement.0);
        }
    }
    if gone.is_empty() { return Shape::default(); }
    let gone = Shape::union(gone);
    *walk = walk.minus(&gone);
    *island = island.minus(&gone);
    Shape::union(road)
}

/// Looks at the finished surfaces, whatever made them. The builder doesn't
/// publish a region with such a note.
pub(super) fn check(inputs: &Inputs, net: &Network, out: &Roads) -> Vec<Note> {
    let raised = Shape(out.sidewalk.0.iter().chain(&out.island.0).cloned().collect::<Vec<Polygon>>());
    let kerbs = Kerbs::new(&raised);
    let index = kerbs.index();
    let edges = footing(inputs);
    net.roads.iter().filter(|r| r.structure == Structure::Ground && highway(r) && !r.unpaved).flat_map(|r| {
        bars(&kerbs, &index, r, edges(r), &inputs.frame).into_iter().map(|bar| Note {
            at: bar.at, stage: "pavement", text: format!("{} {} ({}): a kerb across all lanes", r.class, r.name, r.id.describe()),
        })
    }).collect()
}
