//! Give shallow water some colour from the bed. There is no depth survey,
//! so carry proximity to a bank, not a depth. Start with the whole outline
//! before clipping by roads, water levels or tile edges.
use crate::drape::{Builder, Local};
use map_core::{geom::{overlaps, project, Rows}, Environment, Geometry, Inputs, Polygon, Roads, Shape, P};
use map_format::mesh::Vertex;

/// Within the 60 m of water retained beyond the unit.
const REACH: f64 = 25.;

pub struct Banks {
    pub(super) outline: Rows,
    beaches: Vec<Beach>,
}

struct Beach {
    bounds: [P; 2],
    // Union with the water leaves only the dry edges and headlands.
    outer: Rows,
    wet: Rows,
    level: f64,
}

fn nearest(edges: &Rows, p: P, radius: f64) -> f64 {
    edges.edges([p - radius, p + radius]).map(|edge| project(&edge, p).1).fold(radius, f64::min)
}

impl Banks {
    pub fn surveyed(inputs: &Inputs, roads: &Roads, environment: &Environment) -> Self {
        let sand = Shape::union(inputs.features.iter().filter_map(|f| match &f.geometry {
            Geometry::Area(a) if f.is("natural", "beach") && f.tag("surface").is_none_or(|s| s == "sand") => Some(a.clone()),
            _ => None,
        }));
        let sand = if sand.is_empty() { sand } else { sand.minus(&roads.asphalt).minus(&roads.sidewalk) };
        Self::new(&environment.shoreline, &environment.water, &sand)
    }

    fn new(lakes: &Shape, water: &[(Shape, f64)], sand: &Shape) -> Self {
        let mut beaches = vec![];
        for site in &sand.0 {
            let [a, b] = site.bounds();
            let bounds = [a - 0.02, b + 0.02];
            let window = Shape::from(Polygon::rectangle([a - 9., b + 9.]));
            for (body, level) in water {
                let wet = body.and(&window);
                if wet.is_empty() { continue; }
                let outer = Rows::new(&wet.or(&site.clone().into()));
                beaches.push(Beach { bounds, outer, wet: Rows::new(&wet), level: *level });
            }
        }
        Self { outline: Rows::new(lakes), beaches }
    }

    /// Stop the vertical terrain seam at each bank. Interpolating from
    /// a dry sample to a submerged one leaves a triangular fin in the water.
    pub fn split_skirt(&self, [a, b]: [P; 2], points: &mut Vec<P>) {
        let axis = usize::from(a.x != b.x);
        let bounds = [a.min(b), a.max(b)];
        for [p, q] in self.outline.edges(bounds) {
            if p[axis] == q[axis] { continue; }
            let hit = p.lerp(q, (a[axis] - p[axis]) / (q[axis] - p[axis]));
            let along = 1 - axis;
            if (bounds[0][along]..=bounds[1][along]).contains(&hit[along]) {
                crate::solid::split(points, a, hit);
            }
        }
    }

    /// Taper a low beach down to the water. At the dry boundary, steep
    /// banks and the ends of the beach preserve the original terrain.
    /// The wall below the shore and the sand above use this same profile.
    pub fn profile(&self, p: P, ground: f64) -> (f64, i32) {
        for site in &self.beaches {
            let rise = ground - site.level;
            if !overlaps(site.bounds, [p, p]) || !(-0.3..1.6).contains(&rise) || !site.outer.contains(p) { continue; }
            let d = nearest(&site.wet, p, 6.);
            if d >= 6. { continue; }
            let fade = (1.6 - rise).min(1.).min((rise + 0.3) * 5.) * (nearest(&site.outer, p, 2.) / 2.);
            let t = fade * (1. - d / 6.);
            return (ground - rise * t, (100. * t).round() as i32);
        }
        (ground, 0)
    }

    /// Per cent, zero for open water and older meshes.
    fn proximity(&self, p: P) -> i32 {
        ((1. - nearest(&self.outline, p, REACH) / REACH) * 100.).round() as i32
    }

    /// Long triangles out on a lake need no extra vertices. Along the
    /// bank split on a grid shared by overview and detail so that the
    /// colour interpolates across both. Keep pool water on its own tint.
    pub fn draw(&self, out: &mut Builder, local: &Local, water: &Shape, level: f64) {
        self.surface(out, local, water, local.rim, |_| level);
    }

    /// Join neighbouring river levels at a 1:10 slope. A single edge can
    /// span both banks, so sample the interior just like the level water.
    pub fn ramp(&self, out: &mut Builder, local: &Local, [a, b]: [P; 2], [high, low]: [f64; 2]) {
        let downhill = -(b - a).normalize_or_zero().perp();
        let away = downhill * (10. * (high - low));
        let strip = Polygon::quad([a, a + away, b + away, b]);
        let bounds = strip.bounds();
        self.surface(out, local, &strip.into(), bounds, |p| (high - (p - a).dot(downhill) * 0.1).clamp(low, high));
    }

    pub(super) fn surface(&self, out: &mut Builder, local: &Local, water: &Shape, bounds: [P; 2], level: impl Fn(P) -> f64) {
        let mut draw = |tri: [P; 3]| {
            out.mapped_fan(true, &tri, |p| Vertex {
                at: local.at(p, level(p)),
                uv: [self.proximity(p), 0],
            }, 0);
        };
        self.split(water, bounds, &mut draw);
    }

    fn split(&self, water: &Shape, [lo, hi]: [P; 2], draw: &mut impl FnMut([P; 3])) {
        if water.is_empty() { return; }
        if (hi - lo).max_element() <= 9. || self.outline.edges([lo - REACH, hi + REACH]).next().is_none() {
            return triangles(water, draw);
        }
        let axis = usize::from(hi.y - lo.y > hi.x - lo.x);
        let middle = (lo[axis] + hi[axis]) * 0.5;
        let (mut left, mut right) = (hi, lo);
        left[axis] = middle;
        right[axis] = middle;
        for area in [[lo, left], [right, hi]] {
            self.split(&water.and(&Polygon::rectangle(area).into()), area, draw);
        }
    }
}

fn triangles(water: &Shape, draw: &mut impl FnMut([P; 3])) {
    for p in &water.0 {
        let (points, faces) = p.triangulate();
        for f in faces { draw(f.map(|i| points[i as usize])); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_format::{proto::Material, TileId};

    #[test]
    fn only_a_low_beach_meets_the_water_without_a_wall() {
        let lake = Polygon::rectangle([P::splat(-100.), P::new(100., 0.)]);
        let beach = Polygon::rectangle([P::new(-10., 0.), P::splat(10.)]);
        let banks = Banks::new(&lake.clone().into(), &[(lake.into(), 273.)], &beach.into());
        assert_eq!(banks.profile(P::ZERO, 273.5), (273., 100));
        assert_eq!(banks.profile(P::new(0., 3.), 273.5), (273.25, 50));
        for p in [P::new(10., 0.), P::new(0., 8.), P::new(25., 0.)] {
            assert_eq!(banks.profile(p, 273.5), (273.5, 0));
        }
        assert_eq!(banks.profile(P::ZERO, 275.), (275., 0));
    }

    #[test]
    fn a_narrow_canal_cuts_the_tile_skirt_at_both_quays() {
        let canal = Polygon::rectangle([P::new(-2., -12.), P::new(3., 12.)]);
        let banks = Banks::new(&canal.into(), &[], &Shape::default());
        for sign in [1., -1.] {
            let ends = [P::X * (-10. * sign), P::X * (10. * sign)];
            let mut edge = ends.to_vec();
            banks.split_skirt(ends, &mut edge);
            assert_eq!(edge.len(), 4);
            assert_eq!(edge[1].distance(edge[2]), 5.);
            assert!(edge[1].distance(ends[0]) < edge[2].distance(ends[0]));
        }
    }

    #[test]
    fn a_step_between_banks_stays_deep_in_the_middle() {
        let river = Polygon::rectangle([P::splat(-100.), P::splat(100.)]);
        let banks = Banks::new(&river.into(), &[], &Shape::default());
        assert_eq!(banks.proximity(P::ZERO), 0);
        assert_eq!(banks.proximity(P::new(0., 87.5)), 50);
        let bounds = [P::splat(-100.), P::splat(100.)];
        let local = Local { tile: TileId { z: 16, x: 1, y: 1 }, bounds, rim: bounds, base: 273., grain: [1.; 2] };
        let mut out = Builder::default();
        banks.ramp(&mut out, &local, [P::new(0., -100.), P::new(0., 100.)], [273.3, 273.]);
        let mesh = out.finish().encode(Material::Water).decode().unwrap();
        assert!(mesh.vertices.iter().any(|v| v.uv[0] == 100));
        assert!(mesh.vertices.iter().any(|v| (1..100).contains(&v.uv[0])));
        for h in [0, 300] {
            assert!(mesh.vertices.iter().any(|v| v.at[2] == h && v.uv[0] == 0));
        }
    }
}
