use crate::View;
use map_format::{geo::mercator, TileId};
use std::f64::consts::TAU;

pub const SIDE: i32 = 512;
pub const GRID: i32 = 6;
pub const SLOTS: usize = (GRID * GRID) as usize;

// Keep the working set small even on wide displays. One tile spans at
// least a third of the viewport width at the centre of the globe.
pub fn visible(view: View, w: f64, h: f64, r: f64) -> Vec<TileId> {
    if view.zoom < 5. || view.lat.abs() > 1.48442 {
        return vec![];
    }
    let circumference = TAU * r * view.lat.cos();
    let z = (circumference / (w.max(h) / 3.).max(SIDE as f64 * 0.7)).log2().floor().clamp(0., 14.) as u8;
    let n = 1i32 << z;
    let [x, y] = mercator(view.lat, view.lon, z);
    let half = |size: f64| size * 0.5 / r;
    // Bound the curved viewport using its corners and edge midpoints.
    let (mut left, mut right, mut top, mut bottom) = (x, x, y, y);
    for u in [-half(w), 0., half(w)] {
        for v in [-half(h), 0., half(h)] {
            if let Some([lat, lon]) = view.pick([u, v]) {
                let [a, b] = mercator(lat, view.lon + super::wrap(lon - view.lon), z);
                left = left.min(a);
                right = right.max(a);
                top = top.min(b);
                bottom = bottom.max(b);
            }
        }
    }
    let mut ids = vec![];
    for j in (top as i32)..=(bottom as i32).min(n - 1) {
        for i in left.floor() as i32..=right.floor() as i32 {
            ids.push(TileId { z, x: i.rem_euclid(n) as u32, y: j as u32 });
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids.sort_by_cached_key(|id| {
        let dx = super::wrap((id.x as f64 + 0.5 - x) * TAU / n as f64) * n as f64 / TAU;
        (dx.hypot(id.y as f64 + 0.5 - y) * 1000.) as u32
    });
    ids.truncate(SLOTS / 2);
    ids
}

/// A failed request must not leave a hole or block neighbouring tiles.
pub fn fallback(mut id: TileId, failed: &[(TileId, f64)]) -> Option<TileId> {
    while failed.iter().any(|(key, _)| *key == id) {
        id = id.ancestor(id.z.checked_sub(1)?);
    }
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_tiles_fall_back_to_the_nearest_available_ancestor() {
        let id = TileId { z: 2, x: 3, y: 2 };
        let parent = id.ancestor(1);
        let root = id.ancestor(0);
        assert_eq!(fallback(id, &[(id, 1.)]), Some(parent));
        assert_eq!(fallback(id, &[(id, 1.), (parent, 1.)]), Some(root));
        assert_eq!(fallback(root, &[(root, 1.)]), None);
    }
    #[test]
    fn wraps_and_clamps() {
        for lon in [-std::f64::consts::PI + 0.00001, std::f64::consts::PI - 0.00001] {
            let ids = visible(View { zoom: 48., lon, lat: 0. }, 800., 450., 9720.);
            assert!(ids.iter().any(|i| i.x == 0));
            assert!(ids.iter().any(|i| i.x + 1 == 1 << i.z));
        }
        assert!(visible(View::HOME, 800., 450., 200.).is_empty());
        assert!(visible(View { zoom: 100., lat: 1.56, ..View::HOME }, 800., 450., 20000.).is_empty());
    }
}
