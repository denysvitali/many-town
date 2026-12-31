//! Venetian pedestrian crossings. A flight, a landing and the next flight
//! are often separate ways. The arch belongs to the whole crossing.
use super::{mesh, Builder, Environment, Geometry, Ground, Inputs, Local, Material, Meshes, Rows, Shape, P};
use map_core::geom;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Canals {
    bridges: Vec<Bridge>,
    boats: Vec<Boat>,
}

struct Bridge {
    ends: [P; 2],
    levels: [f64; 2],
    width: f64,
    stone: bool,
}

struct Flight {
    ends: [(u64, P); 2],
    width: Option<f64>,
    stone: bool,
}

impl Canals {
    pub fn new(inputs: &Inputs, env: &Environment, ground: &Ground, water: &Rows, lagoon: &map_environment::Lagoon) -> Self {
        let mut flights = vec![];
        let mut at: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for f in &inputs.features {
            if !f.is("bridge", "yes") || !matches!(f.tag("highway"), Some("steps" | "footway" | "pedestrian" | "path")) {
                continue;
            }
            let Geometry::Line(nodes) = &f.geometry else { continue };
            let [first, .., last] = nodes.as_slice() else { continue };
            if !lagoon.near(first.1) || first.1.distance(last.1) < 0.1 {
                continue;
            }
            let width = f.tag("width").and_then(|v| v.parse::<f64>().ok()).filter(|w| (0.9..=7.).contains(w));
            let stone = f.is("material", "stone") || f.is("bridge:material", "stone") || f.is("surface", "concrete");
            for n in [first, last] {
                at.entry(n.0).or_default().push(flights.len());
            }
            flights.push(Flight { ends: [*first, *last], width, stone });
        }
        if flights.is_empty() {
            return Self::default();
        }
        let mut used = vec![false; flights.len()];
        let mut bridges = vec![];
        for (i, flight) in flights.iter().enumerate() {
            if used[i] {
                continue;
            }
            used[i] = true;
            let mut ends = flight.ends;
            let mut width = flight.width;
            let mut stone = flight.stone;
            // At a T landing follow the stair across the canal, leaving
            // the flight parallel to the bank on its own.
            for side in 0..2 {
                loop {
                    let (id, p) = ends[side];
                    let along = (p - ends[1 - side].1).normalize_or_zero();
                    let next = at[&id]
                        .iter()
                        .filter(|&&j| !used[j])
                        .filter_map(|&j| {
                            let pair = flights[j].ends;
                            let other = pair[usize::from(pair[0].0 == id)];
                            let dot = (other.1 - p).normalize_or_zero().dot(along);
                            (dot > 0.85).then_some((dot, j, other))
                        })
                        .max_by(|a, b| a.0.total_cmp(&b.0));
                    let Some((_, j, other)) = next else { break };
                    used[j] = true;
                    ends[side] = other;
                    width = width.or(flights[j].width);
                    stone |= flights[j].stone;
                }
            }
            let ends = ends.map(|e| e.1);
            let [a, b] = ends;
            let len = a.distance(b);
            if !(5. ..=42.).contains(&len) || !water.contains(a.midpoint(b)) {
                continue;
            }
            // A branch can run along the canal, entirely over water.
            // A crossing reaches a bank at either end, within a step.
            let step = (b - a) / len;
            if water.contains(a - step) || water.contains(b + step) {
                continue;
            }
            // Keep surveyed decks and supplied models (notably Rialto).
            if env.platforms.iter().any(|p| p.polygon.contains(a.midpoint(b)))
                || env.buildings.iter().any(|m| m.usage == map_environment::MODELLED_BRIDGE && m.polygon.contains(a.midpoint(b)))
            {
                continue;
            }
            let levels = ends.map(|p| ground.at(p));
            bridges.push(Bridge { ends, levels, width: width.unwrap_or((len * 0.16).clamp(2.15, 3.45)), stone });
        }
        let boats = moorings(inputs, env, &bridges, water);
        Self { bridges, boats }
    }

    pub fn draw(&self, meshes: &mut Meshes, local: &Local) {
        for boat in &self.boats {
            if local.owns(boat.at) && local.part(boat.at) == 0 {
                boat.draw(meshes, local);
            }
        }
        for bridge in &self.bridges {
            let [a, b] = bridge.ends;
            if !local.owns(a.midpoint(b)) {
                continue;
            }
            bridge.draw(meshes, local);
        }
    }
}

/// Coordinates along a vessel or a bridge and to its left.
struct Frame<'a> {
    local: &'a Local,
    origin: P,
    along: P,
}

impl Frame<'_> {
    fn at(&self, [x, y, z]: [f64; 3]) -> [i32; 3] {
        self.local.at(self.origin + self.along * x + self.along.perp() * y, z)
    }

    fn quad(&self, out: &mut Builder, rgb: u32, q: [[f64; 3]; 4]) {
        let [a, b, c, d] = q.map(|v| self.at(v));
        out.edge();
        out.face([a, b, c], rgb);
        out.face([a, c, d], rgb);
    }

    /// A sloping beam or slab, with independent soffit at each end.
    fn beam(&self, out: &mut Builder, rgb: u32, span: [f64; 2], start: [f64; 3], end: [f64; 3]) {
        let top = self.shell(out, rgb, span, start, end);
        self.quad(out, rgb, top);
    }

    /// Return the top separately so only the walking surface feeds the ground raster.
    fn shell(&self, out: &mut Builder, rgb: u32, [y, width]: [f64; 2], [x, low, top]: [f64; 3], [u, bottom, high]: [f64; 3]) -> [[f64; 3]; 4] {
        let (l, r) = (y - width / 2., y + width / 2.);
        let a = [[x, l, top], [u, l, high], [u, r, high], [x, r, top]];
        let b = [[x, l, low], [u, l, bottom], [u, r, bottom], [x, r, low]];
        self.quad(out, rgb, [b[3], b[2], b[1], b[0]]);
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.quad(out, rgb, [b[i], b[j], a[j], a[i]]);
        }
        a
    }
}

impl Bridge {
    fn draw(&self, meshes: &mut Meshes, local: &Local) {
        let [a, b] = self.ends;
        let along = (b - a).normalize();
        let f = Frame { local, origin: a, along };
        let half = a.distance(b) / 2.;
        let [left, right] = self.levels;
        let centre = 0.5 * (left + right) + (half * 0.27).clamp(1.05, 3.4);
        let width = self.width;
        let part = local.part(a.midpoint(b));
        let detail = part == 0;
        let stone = 0xddcfb5;
        let wall = if self.stone { 0xc3b9a4 } else { 0x9c5d46 };
        let out = mesh(meshes, Material::Concrete);
        out.part(part);
        // A level central landing, two flights, and a segmental arch
        // springing from either quay. Bury the end blocks in the banks.
        let deck = |t: f64| {
            let bank = if t < 0. { left } else { right };
            centre + (bank - centre) * ((t.abs() - 0.09) / 0.91).max(0.) + 0.065
        };
        let soffit = |t: f64| centre - 0.68 - (centre + 0.45) * (t / 0.8).powi(2);
        let n = if detail { (half / 0.43).round().clamp(6., 32.) as usize } else { 5 };
        let mut treads = Vec::with_capacity(2 * n);
        for i in 0..2 * n {
            let t = i as f64 / n as f64 - 1.;
            let s = (i + 1) as f64 / n as f64 - 1.;
            let (x, u) = (half * (1. + t), half * (1. + s));
            let (h, k) = (deck(t), deck(s));
            let (p, q) = (soffit(t).max(-0.6), soffit(s).max(-0.6));
            f.beam(out, wall, [0., width], [x, p, h - 0.12], [u, q, k - 0.12]);
            let (r, v) = if detail { (h.max(k), h.max(k)) } else { (h, k) };
            treads.push(f.shell(out, stone, [0., width + 0.21], [x, h - 0.13, r], [u, k - 0.13, v]));
            if !detail {
                continue;
            }
            for sign in [-1., 1.] {
                let y = sign * (width / 2. - 0.035);
                if p.max(q) > 0. {
                    f.beam(out, stone, [y, 0.22], [x, p, p + 0.24], [u, q, q + 0.24]);
                }
                let iron = 0x393937;
                f.beam(out, iron, [y, 0.072], [x, h + 0.93, h + 1.01], [u, k + 0.93, k + 1.01]);
                f.beam(out, iron, [y, 0.044], [x, h + 0.32, h + 0.36], [u, k + 0.32, k + 0.36]);
                let w = if i % 5 == 0 { 0.045 } else { 0.022 };
                f.beam(out, iron, [y, w * 2.], [x - w, h - 0.06, h + 0.97], [x + w, h - 0.06, h + 0.97]);
                if i + 1 == 2 * n {
                    f.beam(out, iron, [y, 0.1], [u - 0.05, k, k + 1.02], [u + 0.05, k, k + 1.02]);
                }
            }
        }
        out.part(0);
        let paving = mesh(meshes, Material::Paving);
        paving.part(part);
        for tread in treads {
            f.quad(paving, stone, tread);
        }
        paving.part(0);
    }
}

struct Boat {
    at: P,
    along: P,
    seed: u64,
}

/// Moor small launches beside straight sections of a rio. Require space
/// for the hull *and* a passing boat. Preserve the navigable centre,
/// landings, the large canals and their individually modelled moorings.
fn moorings(inputs: &Inputs, env: &Environment, bridges: &[Bridge], water: &Rows) -> Vec<Boat> {
    let mut boats: Vec<Boat> = vec![];
    let limit = inputs.frame.side * 0.5 + 15.;
    let piers = Shape::union(env.platforms.iter().filter(|p| p.piles.is_some()).map(|p| p.polygon.clone()));
    let occupied = Rows::new(&piers.buffer(3.5));
    for f in inputs.features.iter().filter(|f| f.is("water", "canal") && f.is("tidal", "yes") && !f.is("name", "Canal Grande")) {
        let Geometry::Area(p) = &f.geometry else { continue };
        for ring in &p.rings {
            for (i, &a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let len = a.distance(b);
                let n = (len / 8.).floor() as usize;
                if n == 0 {
                    continue;
                }
                let along = (b - a) / len;
                let side = along.perp();
                for j in 0..n {
                    let seed = map_environment::hash(f.id.0, (i as u64) << 32 | j as u64);
                    if seed >> 61 < 3 {
                        continue;
                    }
                    let offset = 0.4 + ((seed >> 16) % 21) as f64 * 0.01;
                    let bank = a.lerp(b, (j as f64 + offset) / n as f64);
                    if bank.abs().max_element() > limit {
                        continue;
                    }
                    if water.contains(bank - side * 0.45) || water.contains(bank + side * 17.) {
                        continue;
                    }
                    let at = bank + side * (1.28 + ((seed >> 24) % 28) as f64 * 0.01);
                    if occupied.contains(at)
                        || bridges.iter().any(|b| geom::project(&b.ends, at).1 < 5.5)
                        || boats.iter().any(|boat| at.distance_squared(boat.at) < 48.)
                    {
                        continue;
                    }
                    if [-3., 0., 3.].iter().any(|x| [0.35, 2.5, 5.8].iter().any(|y| !water.contains(bank + along * *x + side * *y))) {
                        continue;
                    }
                    boats.push(Boat { at, along, seed });
                }
            }
        }
    }
    boats
}

impl Boat {
    fn draw(&self, meshes: &mut Meshes, local: &Local) {
        let size = 0.80 + ((self.seed >> 32) % 25) as f64 * 0.01;
        let f = Frame { local, origin: self.at, along: self.along * size };
        let out = mesh(meshes, Material::Concrete);
        out.part(0);
        let cover = [0x344963, 0x13567e, 0x795450, 0x376859, 0xb04b37, 0xd7d3bd][(self.seed % 6) as usize];
        let hull = [0xf0eada, 0x204456, 0x6a3a2a, 0xe0d8c1][(self.seed >> 10) as usize % 4];
        // Narrow transom, broad middle, upturned bow and taut canvas.
        let sections = [(-2.55, 0.64, 0.5), (-1.4, 0.83, 0.47), (0.8, 0.85, 0.49), (1.87, 0.62, 0.6), (2.76, 0.05, 0.84)];
        for pair in sections.windows(2) {
            let [(x, w, h), (u, v, k)] = [pair[0], pair[1]];
            for s in [-1., 1.] {
                let a = [x, s * w, h];
                let b = [u, s * v, k];
                let mut side = [[x, s * w * 0.68, -0.22], [u, s * v * 0.68, -0.22], b, a];
                let mut rim = [a, b, [u, s * v, k + 0.08], [x, s * w, h + 0.08]];
                let mut tarp = [[x, s * w, h + 0.08], [u, s * v, k + 0.08], [u, 0., k + 0.26], [x, 0., h + 0.26]];
                if s > 0. {
                    side.reverse();
                    rim.reverse();
                    tarp.reverse();
                }
                f.quad(out, hull, side);
                f.quad(out, 0x282928, rim);
                if self.seed & 64 == 0 {
                    f.quad(out, cover, tarp);
                } else {
                    let mut deck = [[x, s * w, h + 0.08], [u, s * v, k + 0.08], [u, 0., k + 0.08], [x, 0., h + 0.08]];
                    if s > 0. {
                        deck.reverse();
                    }
                    f.quad(out, if u < 1. { 0x58493b } else { hull }, deck);
                }
            }
        }
        for (x, w, h) in [sections[0], sections[4]] {
            let w = w * x.signum();
            f.quad(out, hull, [[x, -w * 0.68, -0.22], [x, w * 0.68, -0.22], [x, w, h + 0.08], [x, -w, h + 0.08]]);
            if self.seed & 64 == 0 {
                let [a, b, c] = [[x, -w, h + 0.08], [x, w, h + 0.08], [x, 0., h + 0.26]].map(|v| f.at(v));
                out.edge();
                out.face([a, b, c], cover);
            }
        }
        if self.seed & 64 != 0 {
            for x in [-1.54, -0.41, 0.65] {
                f.beam(out, 0xb07f52, [0., 1.52], [x - 0.17, 0.55, 0.67], [x + 0.17, 0.55, 0.67]);
            }
        }
        f.beam(out, 0x303437, [0., 0.41], [-2.95, 0., 0.73], [-2.54, 0., 0.76]);
        for x in [-2.6, 2.55] {
            let h = 1.75 + x * 0.1 + (self.seed % 13) as f64 * 0.068;
            f.beam(out, 0x684833, [-1.03, 0.17], [x - 0.085, -0.35, h], [x + 0.085, -0.35, h]);
            f.beam(out, 0xc0a583, [-1.03, 0.19], [x - 0.095, h - 0.32, h - 0.18], [x + 0.095, h - 0.32, h - 0.18]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_core::{fixture, Evidence, Feature, Id, Polygon};
    use map_environment::Lagoon;

    #[test]
    fn two_flights_and_a_reversed_landing_make_one_crossing() {
        let mut inputs = fixture::town();
        inputs.country = map_core::Country::IT;
        let line = |id, kind: &str, a, b| Feature {
            id: Id(id),
            source: 0,
            evidence: Evidence::Mapped,
            geometry: Geometry::Line(vec![a, b]),
            tags: [("bridge", "yes"), ("highway", kind)].map(|(k, v)| (k.into(), v.into())).into(),
        };
        let nodes = [(1, -10.), (2, -2.), (3, 2.), (4, 10.)].map(|(i, x)| (i, P::new(x, 0.)));
        let [a, b, c, d] = nodes;
        inputs.features =
            vec![line(1, "steps", a, b), line(2, "steps", b, (5, P::new(-2., 5.))), line(3, "footway", c, b), line(4, "steps", c, d)];
        let canal = Polygon::rectangle([P::new(-4., -30.), P::new(4., 30.)]);
        inputs.features.push(Feature {
            id: Id(5),
            source: 0,
            evidence: Evidence::Mapped,
            geometry: Geometry::Area(canal.clone()),
            tags: [("water", "canal"), ("tidal", "yes")].map(|(k, v)| (k.into(), v.into())).into(),
        });
        let env = Environment::default();
        let lagoon = Lagoon::new(&inputs);
        let ground = Ground::new(&inputs.frame, &inputs.terrain);
        assert!(Canals::new(&inputs, &env, &ground, &Rows::new(&Shape::default()), &lagoon).bridges.is_empty());
        let bridges = Canals::new(&inputs, &env, &ground, &Rows::new(&canal.into()), &lagoon).bridges;
        assert_eq!(bridges.len(), 1);
        assert_eq!(bridges[0].ends, [a.1, d.1]);
    }

    #[test]
    fn the_ground_rises_up_the_steps_and_descends_to_the_other_bank() {
        use map_runtime::{ground::{sample::TILE, Ground, Raster}, Tile};
        let bridge = Bridge { ends: [P::new(-10., 0.), P::new(10., 0.)], levels: [1., 1.], width: 3., stone: true };
        let bounds = [P::splat(-TILE.metres() / 2.), P::splat(TILE.metres() / 2.)];
        let local = Local { tile: TILE, bounds, rim: bounds, base: 0., grain: [1., 1.] };
        let mut meshes = Meshes::new();
        bridge.draw(&mut meshes, &local);
        let meshes = meshes.into_iter().map(|(m, b)| (Material::try_from(m).unwrap(), b.finish())).collect();
        let mut ground = Ground::default();
        ground.add(TILE, Raster::new(&Tile { id: TILE, base_cm: 0, meshes, instances: vec![] }));
        let height = |x: f64| {
            let (lat, lon) = TILE.at(0.5 + x / TILE.metres(), 0.5);
            ground.top(lat, lon).unwrap()
        };
        assert!((height(0.) - 3.765).abs() < 0.01);
        for side in [-1., 1.] {
            assert!(height(side * 8.) < height(side * 4.) && height(side * 4.) < height(0.));
        }
    }

    #[test]
    fn moorings_clear_the_arch_and_leave_a_channel() {
        let mut inputs = fixture::town();
        inputs.country = map_core::Country::IT;
        let bridge = Bridge { ends: [P::new(0., -10.), P::new(0., 10.)], levels: [1., 1.], width: 3., stone: true };
        let canal = Polygon::rectangle([P::new(-80., -5.), P::new(80., 5.)]);
        let water = Rows::new(&Shape::from(canal.clone()));
        inputs.features = vec![Feature {
            id: Id(17),
            source: 0,
            evidence: Evidence::Mapped,
            geometry: Geometry::Area(canal),
            tags: [("water", "canal"), ("tidal", "yes")].map(|(k, v)| (k.into(), v.into())).into(),
        }];
        let env = Environment::default();
        let boats = moorings(&inputs, &env, &[bridge], &water);
        assert!(!boats.is_empty());
        for (i, boat) in boats.iter().enumerate() {
            assert!(boat.at.x.abs() >= 5.5 && boat.at.y.abs() > 3. && water.contains(boat.at));
            assert!(boats[..i].iter().all(|b| b.at.distance(boat.at) > 6.));
        }
        inputs.features[0].tags.insert("name".into(), "Canal Grande".into());
        assert!(moorings(&inputs, &env, &[], &water).is_empty());
    }
}
