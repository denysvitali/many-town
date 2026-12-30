//! Places on Earth and metres around them, on the WGS84 ellipsoid.
use std::f64::consts::PI;

const A: f64 = 6_378_137.0;
const F: f64 = 1.0 / 298.257_223_563;
const E2: f64 = F * (2.0 - F);

/// The compiler's unit of work is a tile of this level.
pub const UNIT_Z: u8 = 14;

/// Column and row of the unit at a place.
pub fn unit(lat: f64, lon: f64) -> [u32; 2] {
    let n = f64::from(1u32 << UNIT_Z);
    let y = lat.clamp(-85.05, 85.05).to_radians().tan().asinh() / PI;
    [(lon + 180.0) / 360.0 * n, (1.0 - y) / 2.0 * n].map(|v| v.floor().clamp(0.0, n - 1.0) as u32)
}

/// The units that a box touches, given as west, south, east and north: first
/// column and row, last column and row.
pub fn unit_range([west, south, east, north]: [f64; 4]) -> [u32; 4] {
    let ([x0, y0], [x1, y1]) = (unit(north, west), unit(south, east));
    [x0, y0, x1, y1]
}

/// Degrees and metres to earth-centred metres.
pub fn ecef(lat: f64, lon: f64, h: f64) -> [f64; 3] {
    let ((s, c), (so, co)) = (lat.to_radians().sin_cos(), lon.to_radians().sin_cos());
    let n = A / (1.0 - E2 * s * s).sqrt();
    [(n + h) * c * co, (n + h) * c * so, (n * (1.0 - E2) + h) * s]
}

/// A flat frame that touches the Earth at a point: metres east and north.
#[derive(Clone, Copy)]
pub struct Plane {
    lat: f64,
    lon: f64,
    origin: [f64; 3],
}

impl Plane {
    pub fn new(lat: f64, lon: f64) -> Self {
        Self { lat, lon, origin: ecef(lat, lon, 0.0) }
    }

    pub fn metres(&self, lat: f64, lon: f64) -> [f64; 2] {
        let ((sa, ca), (so, co)) = (self.lat.to_radians().sin_cos(), self.lon.to_radians().sin_cos());
        let p = ecef(lat, lon, 0.0);
        let [x, y, z] = [0, 1, 2].map(|i| p[i] - self.origin[i]);
        [-so * x + co * y, -sa * co * x - sa * so * y + ca * z]
    }

    /// The way back, for frames up to a few kilometres.
    pub fn degrees(&self, east: f64, north: f64) -> [f64; 2] {
        let (mut lat, mut lon) = (self.lat, self.lon);
        for _ in 0..5 {
            let [e, n] = self.metres(lat, lon);
            lat += (north - n) / 111_132.0;
            lon += (east - e) / (111_320.0 * lat.to_radians().cos());
        }
        [lat, lon]
    }
}

/// Signed area, positive counterclockwise.
pub fn area(ring: &[[f64; 2]]) -> f64 {
    edges(ring).map(|([x, y], [u, v])| (x * v - u * y) / 2.0).sum()
}

pub fn inside([x, y]: [f64; 2], ring: &[[f64; 2]]) -> bool {
    edges(ring).filter(|([a, b], [c, d])| (*b > y) != (*d > y) && x < (c - a) * (y - b) / (d - b) + a).count() % 2 == 1
}

fn edges(ring: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    ring.iter().copied().zip(ring.iter().copied().cycle().skip(1))
}

/// West, south, east and north.
pub fn bounds(points: impl IntoIterator<Item = [f64; 2]>) -> [f64; 4] {
    let empty = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    points.into_iter().fold(empty, |b, [x, y]| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degrees_and_metres_agree() {
        for (lat, lon) in [(47.37, 8.54), (-33.9, 151.2), (69.6, -18.9)] {
            let plane = Plane::new(lat, lon);
            let [la, lo] = plane.degrees(1234.0, -987.0);
            let [e, n] = plane.metres(la, lo);
            assert!((e - 1234.0).hypot(n + 987.0) < 1e-4);
        }
        // A quarter of the equator.
        assert!((ecef(0.0, 90.0, 0.0)[1] - A).abs() < 1e-6);
    }
}
