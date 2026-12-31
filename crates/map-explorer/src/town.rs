//! What a landing camera must know of the town: streets to stand on, and
//! walls and crowns to keep out of.
mod sweep;
pub use sweep::Contact;
use sweep::{upright, Obstacle};
use map_runtime::ground::Ground;
use crate::roads::{drivable, lane, wrap};
use map_format::proto::{Building, Model, Prop, Road, SemanticTile, Structure};
use map_format::{TileId, SEMANTIC_EXTENT, UNIT};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

/// A place to stand, radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub lat: f64,
    pub lon: f64,
    pub heading: f64,
}

type P = [f64; 2];

pub(crate) const WALK_RADIUS: f64 = 0.3;

struct Street {
    line: Vec<P>,
    /// Metres from the line to the lane on its right.
    lane: f64,
    oneway: bool,
    bridge: bool,
}

struct House {
    bounds: [P; 2],
    rings: Vec<Vec<P>>,
    /// Metres above the ground.
    from: f64,
    to: f64,
}

impl House {
    /// The builder measures pedestrian clearance from the pavement. The
    /// camera reports eye height, so only add space for the top of the head.
    fn blocks_eye(&self, eye: f64) -> bool {
        eye < self.to + 0.5 && (eye + 0.2).max(2.2) > self.from
    }
}

/// One unit, in metres east and south of its north-west corner.
pub struct Block {
    id: TileId,
    metres: f64,
    streets: Vec<Street>,
    houses: Vec<House>,
    obstacles: Vec<Obstacle>,
    /// Trees: where, and how far their crowns reach.
    crowns: Vec<(P, f64)>,
}

fn inside(rings: &[Vec<P>], [x, y]: P) -> bool {
    rings.iter().flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)))
        .filter(|([ax, ay], [bx, by])| (*ay > y) != (*by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax).count() % 2 == 1
}

/// How far along a segment the point nearest to `p` is, 0 to 1.
fn nearest([ax, ay]: P, [bx, by]: P, [x, y]: P) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0., 1.)
}

fn away(rings: &[Vec<P>], p: P) -> f64 {
    rings.iter().flat_map(|r| r.iter().zip(r.iter().cycle().skip(1))).map(|(&a, &b)| {
        let t = nearest(a, b, p);
        (a[0] + (b[0] - a[0]) * t - p[0]).hypot(a[1] + (b[1] - a[1]) * t - p[1])
    }).fold(f64::INFINITY, f64::min)
}

/// Closest point on `rings` to `p` and its distance.
fn closest_point(rings: &[Vec<P>], p: P) -> Option<(P, f64)> {
    let mut best: Option<(P, f64)> = None;
    for r in rings {
        for (&a, &b) in r.iter().zip(r.iter().cycle().skip(1)) {
            let t = nearest(a, b, p);
            let q = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let d = (q[0] - p[0]).hypot(q[1] - p[1]);
            if best.is_none_or(|b| d < b.1) { best = Some((q, d)); }
        }
    }
    best
}

/// Parameter along segment `a -> b` where it crosses `c -> d`, if they intersect.
fn segment_hit(a: P, b: P, c: P, d: P) -> Option<f64> {
    let (rx, ry) = (b[0] - a[0], b[1] - a[1]);
    let (sx, sy) = (d[0] - c[0], d[1] - c[1]);
    let denom = rx * sy - ry * sx;
    if denom.abs() < 1e-10 { return None; }
    let (qx, qy) = (c[0] - a[0], c[1] - a[1]);
    let t = (qx * sy - qy * sx) / denom;
    let u = (qx * ry - qy * rx) / denom;
    ((0. ..=1.).contains(&t) && (0. ..=1.).contains(&u)).then_some(t)
}

/// One may come down there.
fn open(road: &Road) -> bool {
    road.structure() != Structure::Tunnel && (drivable(road) || matches!(road.class.as_str(), "pedestrian" | "footway" | "path" | "steps"))
}

fn tree(prop: &Prop) -> bool {
    matches!(prop.model(), Model::TreeBroadleaf | Model::TreeConifer | Model::TreePalm)
}

/// Leaves what [`Block`] and a ride need. A whole tile takes longer to read
/// than a frame lasts.
pub fn trim(tile: &mut SemanticTile) {
    let all = std::mem::take(tile);
    let roads = all.roads.into_iter().filter(|r| drivable(r) || open(r)).map(|r| Road { name: String::new(), ..r }).collect();
    let buildings = all.buildings.into_iter()
        .map(|b| Building { polygon: b.polygon, height_cm: b.height_cm, min_height_cm: b.min_height_cm, ..Default::default() }).collect();
    let props = all.props.into_iter().filter(upright).collect();
    *tile = SemanticTile { x: all.x, y: all.y, roads, buildings, props, ..Default::default() };
}

impl Block {
    pub fn new(tile: &SemanticTile) -> Self {
        let id = TileId { z: UNIT, x: tile.x, y: tile.y };
        let metres = id.metres();
        let at = |[x, y]: [i32; 2]| [x, y].map(|v| f64::from(v) / SEMANTIC_EXTENT * metres);
        let streets = tile.roads.iter().filter(|r| open(r)).filter_map(|r| {
            Some(Street { line: r.line.as_ref()?.points().map(at).collect(), lane: if drivable(r) { lane(r) } else { 0. }, oneway: r.oneway, bridge: r.structure() == Structure::Bridge })
        }).collect();
        let houses = tile.buildings.iter().filter_map(|b| {
            let rings: Vec<Vec<P>> = b.polygon.as_ref()?.rings.iter().map(|r| r.points().map(at).collect()).collect();
            let points = || rings.iter().flatten();
            let bound = |k: usize, f: fn(f64, f64) -> f64, from: f64| points().map(|p| p[k]).fold(from, f);
            let bounds = [[0, 1].map(|k| bound(k, f64::min, f64::INFINITY)), [0, 1].map(|k| bound(k, f64::max, f64::NEG_INFINITY))];
            Some(House { bounds, from: f64::from(b.min_height_cm) * 0.01, to: f64::from(b.height_cm) * 0.01, rings })
        }).collect();
        let crowns = tile.props.iter().filter(|p| tree(p)).map(|p| (at([p.x, p.y]), f64::from(p.width_mm) * 0.5e-3 + 0.6)).collect();
        let obstacles = tile.props.iter().filter(|p| upright(p)).map(|p| Obstacle::new(p, at([p.x, p.y]))).collect();
        Self { id, metres, streets, houses, crowns, obstacles }
    }

    fn local(&self, lat: f64, lon: f64) -> P {
        self.id.fraction(lat, lon).map(|v| v * self.metres)
    }

    fn near(&self, p: P, margin: f64) -> impl Iterator<Item = &House> {
        self.houses.iter().filter(move |h| (0..2).all(|k| p[k] > h.bounds[0][k] - margin && p[k] < h.bounds[1][k] + margin))
    }

    fn blocked(&self, p: P) -> bool {
        self.near(p, 0.6).any(|h| h.blocks_eye(crate::camera::EYE) && (inside(&h.rings, p) || away(&h.rings, p) < 0.6))
            || self.obstacles.iter().any(|o| o.overlaps(p, 0.6))
            || self.crowns.iter().any(|(c, r)| (c[0] - p[0]).hypot(c[1] - p[1]) < *r)
    }

    /// The best place on a street within `best.0` of `p`.
    fn land(&self, p: P, heading: f64, ground: &Ground, best: &mut (f64, Option<Site>)) {
        for s in &self.streets {
            for w in s.line.windows(2) {
                let long = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
                if long < 0.5 { continue; }
                let at = |t: f64| [0, 1].map(|k| w[0][k] + (w[1][k] - w[0][k]) * t);
                let gap = |q: P| (q[0] - p[0]).hypot(q[1] - p[1]);
                let t = nearest(w[0], w[1], p);
                if gap(at(t)) >= best.0 { continue; }
                let along = (w[1][0] - w[0][0]).atan2(w[0][1] - w[1][1]);
                let back = !s.oneway && wrap(along - heading).abs() > FRAC_PI_2;
                let along = if back { along + PI } else { along };
                // Beside the nearest point stands a tree at times.
                for i in 0..40 {
                    let step = f64::from((i + 1) / 2) * if i % 2 == 0 { 3. } else { -3. };
                    let u = t + step / long;
                    if !(0. ..=1.).contains(&u) { continue; }
                    let on = at(u);
                    if gap(on) >= best.0 { continue; }
                    let q = [on[0] + along.cos() * s.lane, on[1] + along.sin() * s.lane];
                    if self.blocked(q) { continue; }
                    let (lat, lon) = self.id.at(q[0] / self.metres, q[1] / self.metres);
                    // Under a viaduct one would come down on top of it.
                    if !s.bridge && ground.storeys(lat, lon) { continue; }
                    *best = (gap(on), Some(Site { lat, lon, heading: along.rem_euclid(2. * PI) }));
                    break;
                }
            }
        }
    }
}

/// The units around the viewer whose meaning has loaded.
#[derive(Default)]
pub struct Town {
    blocks: HashMap<TileId, (Arc<SemanticTile>, Block)>,
    /// Those still to come.
    waiting: Vec<TileId>,
}

/// Farther from a street one lands where one pointed.
const REACH: f64 = 700.;

impl Town {
    /// Keeps exactly these.
    pub fn follow(&mut self, tiles: &[Arc<SemanticTile>], waiting: Vec<TileId>) {
        self.waiting = waiting;
        let id = |t: &SemanticTile| TileId { z: UNIT, x: t.x, y: t.y };
        self.blocks.retain(|i, _| tiles.iter().any(|t| id(t) == *i));
        for t in tiles { self.blocks.entry(id(t)).or_insert_with(|| (t.clone(), Block::new(t))); }
    }

    pub fn tiles(&self) -> impl Iterator<Item = &SemanticTile> {
        self.blocks.values().map(|b| &*b.0)
    }

    /// Whether nothing more will be known about a place.
    pub fn knows(&self, lat: f64, lon: f64) -> bool {
        !self.waiting.contains(&TileId::containing(lat, lon, UNIT))
    }

    /// The nearest free spot on a street, looking along it.
    pub fn land(&self, lat: f64, lon: f64, heading: f64, ground: &Ground) -> Option<Site> {
        let mut best = (REACH, None);
        for (_, b) in self.blocks.values() { b.land(b.local(lat, lon), heading, ground, &mut best); }
        best.1
    }

    /// Whether something stands there `above` metres over the ground.
    pub fn solid(&self, lat: f64, lon: f64, above: f64) -> bool {
        self.blocks.values().any(|(_, b)| {
            let p = b.local(lat, lon);
            b.near(p, WALK_RADIUS).any(|h| h.blocks_eye(above) && (inside(&h.rings, p) || away(&h.rings, p) < WALK_RADIUS))
        })
    }

    /// Whether a building, obstacle or tree crown blocks standing there at eye height.
    pub fn blocked(&self, lat: f64, lon: f64) -> bool {
        self.blocks.values().any(|(_, b)| b.blocked(b.local(lat, lon)))
    }

    /// Shortest horizontal displacement `[east_m, south_m]` that pushes a circle of `radius`
    /// metres out of any building standing at `above` metres over the ground.
    pub fn wall_push(&self, lat: f64, lon: f64, above: f64, radius: f64) -> Option<[f64; 2]> {
        let mut best: Option<([f64; 2], f64)> = None;
        for (_, b) in self.blocks.values() {
            let p = b.local(lat, lon);
            for h in b.near(p, radius) {
                if !h.blocks_eye(above) { continue; }
                let Some((q, d)) = closest_point(&h.rings, p) else { continue };
                let inside_now = inside(&h.rings, p);
                if !inside_now && d >= radius { continue; }
                let (push, mag) = if inside_now {
                    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                    let len = d.max(1e-6);
                    let m = d + radius;
                    ([dx / len * m, dy / len * m], m)
                } else {
                    let (dx, dy) = (p[0] - q[0], p[1] - q[1]);
                    let len = d.max(1e-6);
                    let m = radius - d;
                    ([dx / len * m, dy / len * m], m)
                };
                if best.is_none_or(|b| mag > b.1) { best = Some((push, mag)); }
            }
        }
        best.map(|b| b.0)
    }

    /// Whether the 3D line of sight between `(lat0, lon0, h0)` and `(lat1, lon1, h1)`
    /// (radians, metres above sea level) is clear of building volumes.
    pub fn clear_line(&self, a: (f64, f64, f64), b: (f64, f64, f64), ground: &Ground) -> bool {
        let ga = ground.below(a.0, a.1, a.2 + 1.5);
        let gb = ground.below(b.0, b.1, b.2 + 1.5);
        for (_, block) in self.blocks.values() {
            let (pa, pb) = (block.local(a.0, a.1), block.local(b.0, b.1));
            let seg_min = [pa[0].min(pb[0]), pa[1].min(pb[1])];
            let seg_max = [pa[0].max(pb[0]), pa[1].max(pb[1])];
            for h in &block.houses {
                if h.bounds[1][0] < seg_min[0] || h.bounds[0][0] > seg_max[0]
                    || h.bounds[1][1] < seg_min[1] || h.bounds[0][1] > seg_max[1]
                {
                    continue;
                }
                for ring in &h.rings {
                    for (&c, &d) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                        let Some(t) = segment_hit(pa, pb, c, d) else { continue };
                        let hz = a.2 + (b.2 - a.2) * t;
                        let g = match (ga, gb) {
                            (Some(x), Some(y)) => x + (y - x) * t,
                            (Some(x), None) | (None, Some(x)) => x,
                            (None, None) => continue,
                        };
                        let above = hz - g;
                        if above > h.from - 0.5 && above < h.to + 0.5 { return false; }
                    }
                }
            }
        }
        true
    }

    /// Metres above the ground that clear all roofs, falling off beside them
    /// so that one glides over.
    pub fn roofs(&self, lat: f64, lon: f64) -> f64 {
        self.blocks.values().flat_map(|(_, b)| {
            let p = b.local(lat, lon);
            b.near(p, 25.).map(move |h| h.to + 3. - if inside(&h.rings, p) { 0. } else { 3. * (away(&h.rings, p) - 2.).max(0.) })
        }).fold(0., f64::max)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use map_runtime::ground::sample::slope;
    use map_format::proto::{Line, Polygon};

    /// The unit around the tests' ground: a street eastward through its
    /// middle, a house to the north of it and a tree on the lane.
    pub fn town() -> Town {
        let unit = map_runtime::ground::sample::TILE.ancestor(UNIT);
        let at = |u: f64, v: f64| {
            let (lat, lon) = map_runtime::ground::sample::TILE.at(u, v);
            unit.fraction(lat, lon).map(|v| (v * SEMANTIC_EXTENT).round() as i32)
        };
        let ring = [[0.4, 0.3], [0.6, 0.3], [0.6, 0.45], [0.4, 0.45]].map(|[u, v]| at(u, v));
        let [x, y] = at(0.7, 0.505);
        let mut tile = SemanticTile {
            x: unit.x, y: unit.y,
            roads: vec![Road { class: "residential".into(), line: Some(Line::new([at(0.02, 0.5), at(0.98, 0.5)])), width_cm: 800, lanes: 2, ..Default::default() }],
            buildings: vec![Building { polygon: Some(Polygon { rings: vec![Line::new(ring)] }), height_cm: 3000, ..Default::default() }],
            props: vec![Prop { model: Model::TreeBroadleaf as i32, x, y, width_mm: 7000, height_mm: 9000, ..Default::default() }],
            ..Default::default()
        };
        // As the browser gets it.
        trim(&mut tile);
        let mut town = Town::default();
        town.follow(&[Arc::new(tile)], vec![]);
        town
    }

    fn metres(site: &Site) -> P {
        map_runtime::ground::sample::TILE.fraction(site.lat, site.lon).map(|v| v * map_runtime::ground::sample::TILE.metres())
    }

    #[test]
    fn lands_in_the_lane_and_not_under_a_tree() {
        let (t, g) = (town(), slope());
        let tile = map_runtime::ground::sample::TILE;
        let land = |u: f64, v: f64, heading: f64| t.land(tile.at(u, v).0, tile.at(u, v).1, heading, &g).unwrap();
        // From the middle of the house to the street south of it, eastward.
        let s = land(0.5, 0.4, 1.2);
        let [x, y] = metres(&s).map(|v| v / tile.metres());
        assert!((s.heading - FRAC_PI_2).abs() < 0.01 && (x - 0.5).abs() < 1e-3, "{s:?}");
        assert!(((y - 0.5) * tile.metres() - 2.).abs() < 0.1);
        // The other way one keeps to the other side.
        assert!((metres(&land(0.5, 0.4, -1.2))[1] / tile.metres() - 0.5) < 0.);
        let clear = metres(&land(0.7, 0.5, 1.2));
        assert!((clear[0] - 0.7 * tile.metres()).abs() > 2.5);
        // On a bridge's ramp's underside there is no room.
        assert!(metres(&land(0.25, 0.5, 1.2))[0] > 0.3 * tile.metres());
    }

    #[test]
    fn an_arcade_leaves_headroom_from_the_pavement() {
        let mut t = town();
        let (lat, lon) = map_runtime::ground::sample::TILE.at(0.5, 0.4);
        for (from, eye, blocked) in [(3., 1.6, false), (3., 2.73, false), (3., 3.1, true), (2.2, 1.6, false), (2., 1.6, true)] {
            t.blocks.values_mut().next().unwrap().1.houses[0].from = from;
            assert_eq!(t.solid(lat, lon, eye), blocked);
            assert_eq!(t.wall_push(lat, lon, eye, WALK_RADIUS).is_some(), blocked);
            assert_eq!(t.blocked(lat, lon), from < 2.2);
        }
    }

    #[test]
    fn knows_walls_and_roofs() {
        let t = town();
        let tile = map_runtime::ground::sample::TILE;
        let ((lat, lon), (a, b)) = (tile.at(0.5, 0.4), tile.at(0.5, 0.5));
        assert!(t.solid(lat, lon, 1.6) && !t.solid(lat, lon, 31.) && !t.solid(a, b, 1.6));
        assert_eq!(t.roofs(lat, lon), 33.);
        let beside = tile.at(0.5, 0.45 + 6. / tile.metres());
        assert!((t.roofs(beside.0, beside.1) - 21.).abs() < 0.2);

        // Push-out just south of the house's south wall (v = 0.45).
        let grazing = tile.at(0.5, 0.45 + 0.3 / tile.metres());
        let push = t.wall_push(grazing.0, grazing.1, 1.0, 0.8).expect("wall push");
        assert!(push[1] > 0.4 && push[0].abs() < 0.05, "{push:?}");
        assert!(t.wall_push(a, b, 1.0, 0.8).is_none());

        // Sightline through the building is blocked at eye height, clear above the roof.
        let g = slope();
        let south = tile.at(0.5, 0.5);
        let north = tile.at(0.5, 0.2);
        let gs = g.top(south.0, south.1).unwrap();
        let gn = g.top(north.0, north.1).unwrap();
        assert!(!t.clear_line((south.0, south.1, gs + 2.), (north.0, north.1, gn + 2.), &g));
        assert!(t.clear_line((south.0, south.1, gs + 40.), (north.0, north.1, gn + 40.), &g));
    }
}
