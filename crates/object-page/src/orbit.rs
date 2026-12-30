//! A camera that walks around an object and always looks at it.

pub type Vec3 = [f32; 3];
/// Column by column, as WebGL takes it.
pub type Mat4 = [f32; 16];

const FOV: f32 = 0.62;

#[derive(Clone, Debug, PartialEq)]
pub struct Orbit {
    /// The middle of the object, and how far it reaches from there.
    pub middle: Vec3,
    pub radius: f32,
    /// Radians from south towards east, and up from the horizon.
    pub around: f32,
    pub up: f32,
    /// 1 shows all of it.
    pub zoom: f32,
}

impl Orbit {
    /// Around a box of least and most metres.
    pub fn new(low: Vec3, high: Vec3) -> Self {
        let middle = [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0);
        let radius = [0, 1, 2].map(|i| (high[i] - low[i]) / 2.0).iter().map(|v| v * v).sum::<f32>().sqrt().max(0.5);
        Self { middle, radius, around: 34f32.to_radians(), up: 22f32.to_radians(), zoom: 1.0 }
    }

    pub fn turn(&mut self, around: f32, up: f32) {
        self.around = (self.around + around).rem_euclid(std::f32::consts::TAU);
        // Never below the ground.
        self.up = (self.up + up).clamp(0.03, 1.5);
    }

    pub fn closer(&mut self, times: f32) {
        self.zoom = (self.zoom * times).clamp(0.5, 12.0);
    }

    /// How far the camera is from the middle, for a picture this wide for its height.
    fn distance(&self, aspect: f32) -> f32 {
        let narrow = (FOV / 2.0).tan() * aspect.min(1.0);
        // A little less than the whole ball: buildings seldom fill it.
        0.92 * self.radius / narrow.atan().sin() / self.zoom
    }

    pub fn eye(&self, aspect: f32) -> Vec3 {
        let far = self.distance(aspect);
        let ((sa, ca), (su, cu)) = (self.around.sin_cos(), self.up.sin_cos());
        [self.middle[0] + far * cu * sa, self.middle[1] + far * su, self.middle[2] + far * cu * ca]
    }

    /// From metres to the picture.
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let (eye, far) = (self.eye(aspect), self.distance(aspect));
        let ((sa, ca), (su, cu)) = (self.around.sin_cos(), self.up.sin_cos());
        let (right, up, back) = ([ca, 0.0, -sa], [-su * sa, cu, -su * ca], [cu * sa, su, cu * ca]);
        let dot = |a: Vec3| a[0] * eye[0] + a[1] * eye[1] + a[2] * eye[2];
        let (near, end) = ((far - self.radius * 1.5).max(far * 0.02), far + self.radius * 8.0);
        let focal = 1.0 / (FOV / 2.0).tan();
        let (x, y) = (focal / aspect, focal);
        let (z, w) = (-(end + near) / (end - near), -2.0 * end * near / (end - near));
        let mut m = [0.0; 16];
        for i in 0..3 {
            m[i * 4] = x * right[i];
            m[i * 4 + 1] = y * up[i];
            m[i * 4 + 2] = z * back[i];
            m[i * 4 + 3] = -back[i];
        }
        m[12] = -x * dot(right);
        m[13] = -y * dot(up);
        m[14] = -z * dot(back) + w;
        m[15] = dot(back);
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(m: &Mat4, p: Vec3) -> Vec3 {
        let row = |r: usize| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
        [0, 1, 2].map(|r| row(r) / row(3))
    }

    #[test]
    fn all_of_it_is_in_the_picture_from_everywhere() {
        // A tower, a hall and a bench, in a wide and a tall picture.
        for size in [[8.0, 60.0, 8.0], [90.0, 9.0, 40.0], [2.0, 0.8, 0.5]] {
            let mut o = Orbit::new([-size[0] / 2.0, 0.0, 3.0], [size[0] / 2.0, size[1], 3.0 + size[2]]);
            for aspect in [1.8, 0.6] {
                for _ in 0..12 {
                    o.turn(0.6, 0.1);
                    let m = o.matrix(aspect);
                    let [x, y, _] = seen(&m, o.middle);
                    assert!(x.abs() < 1e-3 && y.abs() < 1e-3);
                    for i in 0..8 {
                        let at =
                            |axis: usize| o.middle[axis] + size[axis] * if i >> axis & 1 == 0 { -0.5 } else { 0.5 };
                        let p = seen(&m, [at(0), at(1), at(2)]);
                        assert!(p.iter().all(|v| v.abs() < 1.1), "{size:?} {aspect} {o:?}: {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn from_the_south_east_is_east_right_and_up_up() {
        let mut o = Orbit::new([-1.0; 3], [1.0; 3]);
        (o.around, o.up) = (0.0, 0.3);
        let m = o.matrix(1.0);
        assert!(seen(&m, [1.0, 0.0, 0.0])[0] > 0.1 && seen(&m, [0.0, 1.0, 0.0])[1] > 0.1);
        // South is closer.
        assert!(seen(&m, [0.0, 0.0, 1.0])[2] < seen(&m, [0.0, 0.0, -1.0])[2]);
    }

    #[test]
    fn stays_above_the_ground_and_near() {
        let mut o = Orbit::new([-1.0; 3], [1.0; 3]);
        o.turn(-9.0, -9.0);
        o.closer(0.0001);
        assert!(o.up > 0.0 && o.around >= 0.0 && o.zoom == 0.5);
    }
}
