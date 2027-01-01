//! The high-altitude continuation of the Explore camera. Zoom 1 fits the Earth.
use crate::gesture::Point;
use globe::View;

pub const EXIT: f64 = 3000.;
pub const ENTER: f64 = 2200.;
const EARTH: f64 = 6_378_137.;

pub struct Orbit {
    pub view: View,
    pub pull: f64,
    pub at: Point,
    pub landing: bool,
    pub share: f64,
    last: f64,
}

pub fn radius([w, h]: Point) -> f64 {
    (w.min(h) * 0.43).min((h * 0.5 - 72.).max(h * 0.30))
}

// Match the perspective camera's metres per pixel at the centre.
pub fn scale(size: Point, fov: f64) -> f64 {
    EARTH * size[1] / (2. * radius(size) * (fov.to_radians() / 2.).tan())
}

impl Orbit {
    pub fn new(lat: f64, lon: f64, zoom: f64) -> Self {
        Self {
            view: View { lat: lat.to_radians(), lon: lon.to_radians(), zoom: zoom.clamp(1., 32768.) },
            pull: 0.,
            at: [0.; 2],
            landing: false,
            share: 0.,
            last: 0.,
        }
    }
    pub fn parse(link: &str) -> Option<Self> {
        let mut parts = link.trim_start_matches('#').split(',');
        let lat = parts.next()?.parse::<f64>().ok()?;
        let lon = parts.next()?.parse::<f64>().ok()?;
        if parts.next()? != "world" {
            return None;
        }
        let zoom = parts.next()?.parse::<f64>().ok()?;
        (lat.abs() <= 90. && lon.abs() <= 180. && zoom.is_finite()).then(|| Self::new(lat, lon, zoom))
    }
    pub fn coords(&self) -> Point {
        [self.view.lat.to_degrees(), self.view.lon.to_degrees()]
    }
    pub fn link(&self) -> String {
        let [lat, lon] = self.coords();
        format!("#{lat:.7},{lon:.7},world,{:.3}", self.view.zoom)
    }
    pub fn wheel(&mut self, at: Point, by: f64) {
        if self.pull * by < 0. {
            self.pull = 0.
        }
        self.pull = (self.pull + by).clamp(-10., 10.);
        self.at = at;
    }
    pub fn gesture(&mut self, size: Point, from: Point, to: Point, spread: f64) {
        let r = radius(size) * self.view.zoom;
        let at = [from[0] * size[0] / (2. * r), -from[1] * size[1] / (2. * r)];
        let zoom = (self.view.zoom * spread).clamp(1., 32768.);
        self.view = self.view.magnify_to(zoom, at);
        let diameter = 2. * radius(size) * zoom;
        self.view = self.view.rotate((to[0] - from[0]) * size[0] / diameter, (from[1] - to[1]) * size[1] / diameter);
    }
    pub fn elapsed(&mut self, time: f64) -> f64 {
        ((time - std::mem::replace(&mut self.last, time)) / 1000.).clamp(0., 0.08)
    }

    // Never expose the new 3D camera until it has a usable frame.
    pub fn fade(&mut self, dt: f64, reduced: bool, ready: bool) -> bool {
        let change = if reduced { 1. } else { dt / 0.32 };
        let returning = self.landing && ready;
        self.share = (self.share + if returning { -change } else { change }).clamp(0., 1.);
        returning && self.share == 0.
    }

    pub fn step(&mut self, size: Point, dt: f64) {
        let part = if self.pull.abs() < 0.004 { self.pull } else { self.pull * (1. - (-12. * dt).exp()) };
        self.pull -= part;
        if part != 0. {
            self.gesture(size, self.at, self.at, (-part).exp());
            if self.view.zoom == 1. || self.view.zoom == 32768. {
                self.pull = 0.
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_range_and_link() {
        for size in [[1280., 720.], [390., 844.]] {
            let mut o = Orbit::new(47., 8., scale(size, 60.) / EXIT);
            o.wheel([0.; 2], 10.);
            for _ in 0..90 {
                o.step(size, 0.016);
            }
            assert_eq!(o.view.zoom, 1.);
            assert!(radius(size) * 2. < size[0].min(size[1]));
            o.wheel([0.; 2], -10.);
            for _ in 0..90 {
                o.step(size, 0.016);
            }
            assert!(scale(size, 60.) / o.view.zoom < ENTER);
            assert_eq!(Orbit::parse(&o.link()).unwrap().link(), o.link());
        }
        assert!(Orbit::parse("#47,8,world,NaN").is_none());
        assert!(Orbit::parse("#47,8,500,0,-30").is_none());
    }
    #[test]
    fn dissolve_waits_for_the_destination() {
        let mut o = Orbit::new(47., 8., 1.);
        for n in 1..=5 {
            let dt = o.elapsed(80. * n as f64);
            assert!(!o.fade(dt, false, true));
        }
        assert_eq!(o.share, 1.);
        o.landing = true;
        assert!(!o.fade(0.08, false, false));
        assert_eq!(o.share, 1.);
        assert!(!o.fade(0.08, false, true));
        assert!(o.share > 0. && o.share < 1.);
        assert!(o.fade(0., true, true));
    }

    #[test]
    fn drag_and_zoom_remain_anchored() {
        let mut o = Orbit::new(47., 8., 5000.);
        let size = [1200., 800.];
        let at = [0.35, -0.2];
        let pick = |v: View| {
            v.pick([at[0] * 600. / (radius(size) * v.zoom), -at[1] * 400. / (radius(size) * v.zoom)]).unwrap()
        };
        let before = pick(o.view);
        o.gesture(size, at, at, 2.);
        let after = pick(o.view);
        assert!((before[0] - after[0]).abs() + (before[1] - after[1]).abs() < 1e-10);
        o.gesture(size, at, [0.45, -0.2], 1.);
        let [x, y] = o.view.project(before[0], before[1]).unwrap();
        let r = radius(size) * o.view.zoom;
        assert!((x * r - 270.).abs() < 0.01 && (y * r - 80.).abs() < 0.01);
    }
}
