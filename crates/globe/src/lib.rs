//! Orthographic globe. The shader uses the inverse of the pin projection.
#[cfg(target_arch = "wasm32")]
pub mod basemap;
#[cfg(target_arch = "wasm32")]
pub mod draw;
#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(any(target_arch = "wasm32", test))]
pub mod tiles;
#[cfg(any(target_arch = "wasm32", test))]
mod vector;

use std::f64::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub lat: f64,
    pub lon: f64,
    pub zoom: f64,
}

fn wrap(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl View {
    pub const HOME: Self = Self { lat: 0.42, lon: 0.04, zoom: 1. };
    pub const MAX: f64 = 48.;

    /// East and down in multiples of the apparent radius. Cull the far side.
    pub fn project(self, lat: f64, lon: f64) -> Option<[f64; 2]> {
        let (s, c) = self.lat.sin_cos();
        let (y, r) = lat.sin_cos();
        let (a, b) = (lon - self.lon).sin_cos();
        let z = r * b;
        (s * y + c * z > 0.).then_some([r * a, s * z - c * y])
    }

    pub fn pick(self, [x, y]: [f64; 2]) -> Option<[f64; 2]> {
        let d = 1. - x * x - y * y;
        if d < 0. {
            return None;
        }
        let z = d.sqrt();
        let (s, c) = self.lat.sin_cos();
        Some([(s * z - c * y).clamp(-1., 1.).asin(), wrap(self.lon + x.atan2(c * z + s * y))])
    }

    pub fn rotate(self, dx: f64, dy: f64) -> Self {
        Self {
            lat: (self.lat + dy).clamp(-FRAC_PI_2, FRAC_PI_2),
            lon: wrap(self.lon - dx / self.lat.cos().max(0.087)),
            ..self
        }
    }

    pub fn towards(self, to: Self, t: f64) -> Self {
        // Move farther per frame at a distance, keeping the destination in view.
        let zoom = self.zoom * (to.zoom / self.zoom).powf(t);
        let turn = if (to.zoom - self.zoom).abs() < 1e-6 {
            t
        } else {
            (1. / self.zoom - 1. / zoom) / (1. / self.zoom - 1. / to.zoom)
        };
        Self { lat: self.lat + (to.lat - self.lat) * turn, lon: wrap(self.lon + wrap(to.lon - self.lon) * turn), zoom }
    }

    pub fn magnify(self, factor: f64, at: [f64; 2]) -> Self {
        self.magnify_to((self.zoom * factor).clamp(1., Self::MAX), at)
    }

    pub fn magnify_to(self, zoom: f64, at: [f64; 2]) -> Self {
        let mut next = Self { zoom, ..self };
        // Keep the point under the cursor fixed as the sphere grows.
        if let Some([lat, lon]) = self.pick(at) {
            let [x, y] = at.map(|v| v * self.zoom / zoom);
            let z = (1. - x * x - y * y).max(0.).sqrt();
            let horizontal = (1. - x * x).max(1e-9).sqrt();
            next.lat = ((lat.sin() / horizontal).clamp(-1., 1.).asin() + y.atan2(z)).clamp(-FRAC_PI_2, FRAC_PI_2);
            next.lon = wrap(lon - x.atan2(next.lat.cos() * z + next.lat.sin() * y));
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pins_match_picking_and_zoom() {
        let view = View::HOME;
        assert!(view.project(-view.lat, view.lon + PI).is_none());
        assert!(view.pick([1., 1.]).is_none());
        let p = view.project(0.8, 0.17).unwrap();
        for zoom in [1., 3., 20.] {
            let v = view.magnify(zoom, p);
            let [lat, lon] = v.pick(p.map(|x| x / zoom)).unwrap();
            assert!((lat - 0.8).abs() < 1e-10 && (lon - 0.17).abs() < 1e-10);
        }
    }
    #[test]
    fn fly_across_date_line() {
        let a = View { lon: 3., ..View::HOME };
        let b = View { lon: -3., ..a };
        let halfway = a.towards(b, 0.5);
        assert!((halfway.lon.abs() - PI).abs() < 1e-10);
        assert_eq!(a.towards(View { zoom: 16., ..b }, 0.5).zoom, 4.);
    }
}
