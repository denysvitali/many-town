//! Continuous horizontal collision against walls and street furniture.
use super::{inside, nearest, P, Town};
use glam::DVec2;
use map_format::proto::{Model, Prop};
use map_format::{TileId, UNIT};

/// A vertical post, or a stretch of fence etc. with rounded ends.
pub(super) struct Obstacle {
    a: DVec2,
    b: DVec2,
    radius: f64,
    height: f64,
}

pub(super) fn upright(p: &Prop) -> bool {
    use Model::*;
    !matches!(p.model(), Unspecified | Drain | Manhole | TreeGrate | TreePit | Shrub | LampSuspended | LampWall)
}

impl Obstacle {
    pub(super) fn new(p: &Prop, centre: P) -> Self {
        use Model::*;
        let [h, w] = map_render::usual(p.model());
        let size = |mm, default: f32| if mm == 0 { f64::from(default) } else { f64::from(mm) * 0.001 };
        let height = size(p.height_mm, h);
        let half = size(p.width_mm, w) * 0.5;
        // Pole widths include the light or sign, tree widths the crown.
        let (length, radius) = match p.model() {
            TreeBroadleaf | TreeConifer | TreePalm => (0., (half * 0.06).clamp(0.1, 0.35)),
            Lamp | TrafficLight | SignCrossing | BusStop | Mast | Lantern | ParkingMeter => (0., 0.1),
            Chain | Railing => (half, 0.05),
            BicycleRack | Bicycle | Bench | StreetCabinet => ((half - 0.15).max(0.), 0.27),
            BusShelter => (half, 0.7),
            _ => (0., half),
        };
        let offset = DVec2::from_angle(f64::from(p.yaw) * 0.001) * length;
        let c = DVec2::from(centre);
        Self { a: c - offset, b: c + offset, radius, height }
    }

    pub(super) fn overlaps(&self, p: P, radius: f64) -> bool {
        let q = self.a.lerp(self.b, nearest(self.a.into(), self.b.into(), p));
        q.distance_squared(p.into()) < (self.radius + radius).powi(2)
    }
}

/// First contact along a move. The normal points back into free space.
#[derive(Debug)]
pub struct Contact {
    pub fraction: f64,
    pub normal: DVec2,
    pub wall: bool,
}

impl Contact {
    fn segment(&mut self, p: DVec2, v: DVec2, a: DVec2, b: DVec2, radius: f64, wall: bool) {
        // The expanded segment has two straight sides and two round caps.
        // Only count motion into the obstacle, so sliding and backing out work.
        let mut hit = |t: f64, normal: DVec2| {
            if t < self.fraction && (v == DVec2::ZERO || v.dot(normal) < -1e-10) {
                *self = Self { fraction: t.max(0.), normal, wall };
            }
        };
        let edge = b - a;
        if edge != DVec2::ZERO {
            let along = edge.normalize();
            let n = along.perp();
            let d = (p - a).dot(n);
            let normal = if d < 0. { -n } else { n };
            let approach = -v.dot(normal);
            if d.abs() < radius || approach > 0. {
                let t = if d.abs() < radius { 0. } else { (d.abs() - radius) / approach };
                let u = (p + t * v - a).dot(edge);
                if (0. ..=edge.length_squared()).contains(&u) { hit(t, normal); }
            }
        }
        for end in [a, b] {
            let rel = p - end;
            let c = rel.length_squared() - radius * radius;
            let dot = rel.dot(v);
            let disc = dot * dot - v.length_squared() * c;
            if c < 0. {
                hit(0., rel.normalize_or_zero());
            } else if dot < 0. && disc >= 0. {
                let t = c / (-dot + disc.sqrt());
                hit(t, (rel + v * t).normalize_or_zero());
            }
            if a == b { break; }
        }
    }
}

impl Town {
    /// Sweep a disc between nearby positions (radians). No result until the
    /// semantic tiles under the whole move are in memory. Render tiles alone
    /// give ground heights but no walls.
    pub fn sweep(&self, from: (f64, f64), to: (f64, f64), above: f64, radius: f64) -> Option<Contact> {
        let id = TileId::containing(from.0, from.1, UNIT);
        let block = &self.blocks.get(&id)?.1;
        let start = block.local(from.0, from.1);
        let end = block.local(to.0, to.1);
        for x in [start[0].min(end[0]) - radius, start[0].max(end[0]) + radius] {
            for y in [start[1].min(end[1]) - radius, start[1].max(end[1]) + radius] {
                if x < 0. || x >= block.metres || y < 0. || y >= block.metres {
                    let (lat, lon) = id.at(x / block.metres, y / block.metres);
                    self.blocks.get(&TileId::containing(lat, lon, UNIT))?;
                }
            }
        }
        let mut hit = Contact { fraction: 1., normal: DVec2::ZERO, wall: false };
        for (_, b) in self.blocks.values() {
            let p = DVec2::from(b.local(from.0, from.1));
            let v = DVec2::from(b.local(to.0, to.1)) - p;
            let reach = v.length() + radius;
            for h in b.near(p.into(), reach) {
                if above >= h.to + 0.5 || above + 1.7 <= h.from { continue; }
                if inside(&h.rings, p.into()) {
                    return Some(Contact { fraction: 0., normal: DVec2::ZERO, wall: true });
                }
                for ring in &h.rings {
                    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                        hit.segment(p, v, a.into(), b.into(), radius, true);
                    }
                }
            }
            for o in &b.obstacles {
                if above >= o.height || p.cmplt(o.a.min(o.b) - (reach + o.radius)).any()
                    || p.cmpgt(o.a.max(o.b) + (reach + o.radius)).any() { continue; }
                hit.segment(p, v, o.a, o.b, radius + o.radius, false);
            }
        }
        Some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::town::{tests::town, trim};
    use map_format::proto::SemanticTile;
    use map_runtime::ground::sample::TILE;
    use std::sync::Arc;

    #[test]
    fn cannot_cross_a_whole_house_even_in_one_jump() {
        let town = town();
        let (a, b) = (TILE.at(0.5, 0.5), TILE.at(0.5, 0.2));
        for above in [0., 0.55, 2.5] {
            let hit = town.sweep(a, b, above, 0.55).unwrap();
            assert!(hit.wall && hit.normal.y > 0.99);
            assert!((hit.fraction * 0.3 * TILE.metres() - (0.05 * TILE.metres() - 0.55)).abs() < 0.02);
        }
        assert_eq!(town.sweep(a, b, 31., 0.55).unwrap().fraction, 1.);
        let inside = TILE.at(0.5, 0.4);
        assert_eq!(town.sweep(inside, inside, 0., 0.55).unwrap().fraction, 0.);
        assert!(Town::default().sweep(a, b, 0., 0.55).is_none());
        let unit = TILE.ancestor(UNIT);
        assert!(town.sweep(unit.at(0.998, 0.5), unit.at(0.9999, 0.5), 0., 0.55).is_none());
    }

    #[test]
    fn catches_corners_but_allows_sliding_and_leaving() {
        let go = |p: [f64; 2], v: [f64; 2]| {
            let mut hit = Contact { fraction: 1., normal: DVec2::ZERO, wall: false };
            hit.segment(p.into(), v.into(), DVec2::ZERO, DVec2::X, 0.5, true);
            hit
        };
        let hit = go([-1., -0.4], [3., 0.]);
        assert!((hit.fraction - 0.7 / 3.).abs() < 1e-6 && hit.normal.x < -0.59);
        assert_eq!(go([0.5, 0.5], [1., 0.]).fraction, 1.);
        assert_eq!(go([0.5, 0.49], [0., 1.]).fraction, 1.);
        assert_eq!(go([0.5, 0.5], [0., -1.]).fraction, 0.);
    }

    #[test]
    fn posts_and_rotated_railings_survive_worker_trim() {
        let id = TILE.ancestor(UNIT);
        let middle = map_format::SEMANTIC_EXTENT as i32 / 2;
        let prop = |model: Model, x| Prop { x, y: middle, model: model as i32, yaw: 1571, width_mm: 4000, ..Default::default() };
        let mut tile = SemanticTile {
            x: id.x, y: id.y,
            props: vec![prop(Model::Railing, middle), prop(Model::TreePalm, middle - 2000), prop(Model::Manhole, middle + 2000)],
            ..Default::default()
        };
        trim(&mut tile);
        assert_eq!(tile.props.len(), 2);
        let mut town = Town::default();
        town.follow(&[Arc::new(tile)], vec![]);
        let at = |e: f64, s: f64| id.at(0.5 + e / id.metres(), 0.5 + s / id.metres());
        let cross = |s, h| town.sweep(at(-2., s), at(2., s), h, 0.55).unwrap();
        let rail = cross(1.5, 0.);
        assert!(!rail.wall && (rail.fraction - 0.35).abs() < 0.002 && rail.normal.x < -0.99);
        assert_eq!(cross(1.5, 1.5).fraction, 1.);
        assert_eq!(cross(3., 0.).fraction, 1.);
        assert!(town.sweep(at(-18., 0.), at(-8., 0.), 2., 0.55).unwrap().fraction < 1.);
    }
}
