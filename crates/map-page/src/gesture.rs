//! Two fingers on the map, one sample for each frame.
use std::f64::consts::{PI, TAU};

pub type Point = [f64; 2];

#[derive(Clone, Copy)]
struct Pair {
    middle: Point,
    heights: Point,
    spread: f64,
    angle: f64,
}

fn pair([a, b]: [Point; 2]) -> Pair {
    let [dx, dy] = [a[0] - b[0], a[1] - b[1]];
    Pair {
        heights: [a[1], b[1]],
        middle: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
        spread: dx.hypot(dy),
        angle: dy.atan2(dx),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Tilt,
    Pinch,
}

#[derive(Debug, PartialEq)]
pub enum Change {
    /// Pixels down.
    Tilt(f64),
    Pinch {
        from: Point,
        to: Point,
        spread: f64,
        turn: f64,
    },
}

pub struct Gesture {
    last: Pair,
    mode: Option<Mode>,
    twist: f64,
    turning: bool,
}

impl Gesture {
    pub fn new(points: [Point; 2]) -> Self {
        Self { last: pair(points), mode: None, twist: 0.0, turning: false }
    }

    pub fn step(&mut self, points: [Point; 2]) -> Option<Change> {
        let (from, to) = (self.last, pair(points));
        let [dx, dy] = [to.middle[0] - from.middle[0], to.middle[1] - from.middle[1]];
        // The angle is unreliable when fingertips meet or cross.
        let turn =
            if from.spread.min(to.spread) < 24.0 { 0.0 } else { (to.angle - from.angle + PI).rem_euclid(TAU) - PI };
        // Two fingers that slide up or down together tilt, and stay at it.
        let mode = match self.mode {
            Some(mode) => mode,
            None => {
                // Pointer events arrive separately. Give the trailing finger time
                // to catch up before treating a vertical move as a twist or pinch.
                let [a, b] = [0, 1].map(|i| to.heights[i] - from.heights[i]);
                let vertical = dy.abs() > 1.5 * dx.abs();
                let stretch = (to.spread - from.spread).abs();
                let together = (a - b).abs() < dy.abs();
                let waiting = vertical && a * b >= 0.0 && dy.abs() < 12.0 && stretch <= 2.0 * dy.abs();
                let small = stretch < 6.0 && turn.abs() < 0.08 && dx.abs() < 8.0 && dy.abs() < 8.0;
                if vertical && together && dy.abs() >= 8.0 && stretch < dy.abs() {
                    *self.mode.insert(Mode::Tilt)
                } else if waiting || small {
                    return None;
                } else {
                    *self.mode.insert(Mode::Pinch)
                }
            }
        };
        self.last = to;
        if mode == Mode::Tilt {
            return Some(Change::Tilt(dy));
        }
        // Small turns happen in every pinch. Only a deliberate one counts.
        self.twist += turn;
        if !self.turning && self.twist.abs() > 0.14 {
            self.turning = true;
            self.twist -= self.twist.signum() * 0.14;
        }
        let turn = if self.turning { std::mem::take(&mut self.twist) } else { 0.0 };
        Some(Change::Pinch {
            from: from.middle,
            to: to.middle,
            spread: to.spread.max(24.0) / from.spread.max(24.0),
            turn,
        })
    }
}

/// Where a joystick is held, right and ahead, from the finger's way off its
/// middle in shares of its radius. Little near the middle, for small steps.
pub fn stick([x, y]: Point) -> Point {
    let far = x.hypot(y);
    if far < 0.12 {
        return [0.0; 2];
    }
    let much = far.min(1.0).powi(2);
    [x / far * much, -y / far * much]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_that_slide_together_tilt() {
        let mut g = Gesture::new([[100.0, 100.0], [200.0, 100.0]]);
        assert_eq!(g.step([[100.0, 103.0], [200.0, 103.0]]), None);
        assert_eq!(g.step([[100.0, 120.0], [200.0, 120.0]]), Some(Change::Tilt(20.0)));
        // Even if they spread later.
        assert_eq!(g.step([[80.0, 125.0], [220.0, 125.0]]), Some(Change::Tilt(5.0)));
    }

    #[test]
    fn a_slide_can_start_one_finger_at_a_time() {
        let mut g = Gesture::new([[0.0, 0.0], [100.0, 0.0]]);
        assert_eq!(g.step([[0.0, 14.0], [100.0, 0.0]]), None);
        assert_eq!(g.step([[0.0, 18.0], [100.0, 10.0]]), Some(Change::Tilt(14.0)));
    }

    #[test]
    fn a_vertical_pinch_is_not_a_tilt() {
        let mut g = Gesture::new([[0.0, 0.0], [0.0, 100.0]]);
        assert_eq!(g.step([[0.0, -10.0], [0.0, 100.0]]), None);
        let Some(Change::Pinch { spread, .. }) = g.step([[0.0, -10.0], [0.0, 110.0]]) else { panic!() };
        assert_eq!(spread, 1.2);
    }

    #[test]
    fn closing_a_pinch_does_not_flip_the_map() {
        let mut g = Gesture::new([[0.0, 0.0], [100.0, 0.0]]);
        g.step([[45.0, 0.0], [55.0, 0.0]]);
        let Some(Change::Pinch { spread, turn, .. }) = g.step([[55.0, 0.0], [45.0, 0.0]]) else { panic!() };
        assert_eq!((spread, turn), (1.0, 0.0));
    }

    #[test]
    fn a_pinch_only_turns_on_purpose() {
        let mut g = Gesture::new([[0.0, 0.0], [100.0, 0.0]]);
        let Some(Change::Pinch { spread, turn, .. }) = g.step([[0.0, 0.0], [200.0, 10.0]]) else { panic!("no pinch") };
        assert!((spread - 2.0).abs() < 0.01 && turn == 0.0);
        let Some(Change::Pinch { turn, .. }) = g.step([[0.0, 0.0], [200.0, 100.0]]) else { panic!("no pinch") };
        assert!(turn > 0.3);
    }

    #[test]
    fn a_turn_past_half_a_circle_stays_small() {
        let mut g = Gesture::new([[0.0, 0.0], [100.0, 1.0]]);
        g.step([[0.0, 0.0], [100.0, -30.0]]);
        let Some(Change::Pinch { turn, .. }) = g.step([[0.0, 0.0], [100.0, 30.0]]) else { panic!("no pinch") };
        assert!(turn.abs() < 1.0, "{turn}");
    }

    #[test]
    fn a_joystick_goes_at_most_all_the_way() {
        assert_eq!(stick([0.05, -0.05]), [0.0; 2]);
        assert_eq!(stick([0.0, -3.0]), [0.0, 1.0]);
        assert_eq!(stick([0.5, 0.0]), [0.25, 0.0]);
    }
}
