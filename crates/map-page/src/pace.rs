//! How finely to draw: as finely as the device keeps up with while something
//! moves, and as finely as anyone can see once it stands still.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effects {
    High,
    /// Smaller shadows and coarser models.
    Balanced,
    /// No shadows.
    Low,
}

/// Millions of pixels, and the effects, from the finest to the least.
type Level = (f64, Effects);
const LEVELS: [Level; 6] = [
    (6.0, Effects::High),
    (2.5, Effects::High),
    (2.5, Effects::Balanced),
    (1.0, Effects::Balanced),
    (0.6, Effects::Balanced),
    (0.6, Effects::Low),
];
/// One picture that stays: millions of pixels, and device pixels for each CSS
/// pixel at most.
const REST: (f64, f64) = (6.0, 3.0);

/// Frames that take longer on average are too slow. Many phones that save
/// power draw 30 a second whatever there is to draw, so that has to pass.
const SLOW: f64 = 42.0;
/// So long it has to be too slow before anything changes.
const PATIENCE: f64 = 1000.0;

#[derive(Default)]
pub struct Pace {
    level: usize,
    average: f64,
    last: Option<f64>,
    slow_since: Option<f64>,
}

impl Pace {
    /// For graphics without a graphics card.
    pub fn least(&mut self) {
        self.level = LEVELS.len() - 1;
    }

    pub fn effects(&self, resting: bool) -> Effects {
        // Restore cast shadows for a still picture. Balanced uses the same
        // model detail as Low, so stopping doesn't change the tile selection.
        match (LEVELS[self.level].1, resting) {
            (Effects::Low, true) => Effects::Balanced,
            (effects, _) => effects,
        }
    }

    /// Device pixels for each CSS pixel, on a stage of so many CSS pixels.
    pub fn sharp(&self, [w, h]: [f64; 2], ratio: f64, resting: bool) -> f64 {
        let (millions, most) = if resting { REST } else { (LEVELS[self.level].0, 2.0) };
        (millions * 1e6 / (w * h)).sqrt().max(1.0).min(ratio.min(most))
    }

    /// Something else than drawing took the time: the next frame doesn't count.
    pub fn skip(&mut self) {
        (self.last, self.slow_since) = (None, None);
    }

    /// Takes note of a frame. Returns whether to draw less from now on.
    pub fn frame(&mut self, time: f64, display: impl FnOnce() -> ([f64; 2], f64)) -> bool {
        let Some(last) = self.last.replace(time) else { return false };
        if self.average == 0.0 {
            self.average = 1000.0 / 60.0;
        }
        self.average += ((time - last).min(250.0) - self.average) * 0.1;
        if self.average < SLOW {
            self.slow_since = None;
            return false;
        }
        if self.level == LEVELS.len() - 1 || time - *self.slow_since.get_or_insert(time) < PATIENCE {
            return false;
        }
        // Reading the stage size can force a browser layout.
        let (stage, ratio) = display();
        let before = (self.sharp(stage, ratio, false), self.effects(false));
        // On a small window some levels are the same.
        while self.level < LEVELS.len() - 1 {
            self.level += 1;
            if self.effects(false) != before.1 || self.sharp(stage, ratio, false) < 0.9 * before.0 {
                (self.average, self.slow_since) = (0.0, None);
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: [f64; 2] = [390.0, 760.0];

    /// Seconds of frames that take so long. Returns how often less was drawn.
    fn run(pace: &mut Pace, from: f64, seconds: f64, each: f64) -> usize {
        let frames = (seconds * 1000.0 / each) as usize;
        (0..frames).filter(|i| pace.frame(from + *i as f64 * each, || (PHONE, 2.75))).count()
    }

    #[test]
    fn a_phone_that_saves_power_stays_sharp() {
        let mut pace = Pace::default();
        assert_eq!(run(&mut pace, 0.0, 60.0, 1000.0 / 30.0), 0);
        assert_eq!((pace.sharp(PHONE, 2.75, false), pace.effects(false)), (2.0, Effects::High));
    }

    #[test]
    fn a_slow_device_draws_less_but_never_a_blur() {
        let mut pace = Pace::default();
        assert_eq!(run(&mut pace, 0.0, 60.0, 90.0), 3);
        assert_eq!(pace.effects(true), Effects::Balanced);
        assert_eq!(pace.effects(false), Effects::Low);
        assert!(pace.sharp(PHONE, 2.75, false) > 1.3);
        assert_eq!(pace.sharp(PHONE, 2.75, true), 2.75);
        // Not even in a window of 8 million pixels.
        assert_eq!(pace.sharp([3840.0, 2160.0], 1.0, false), 1.0);
    }

    #[test]
    fn only_reads_layout_when_considering_a_change() {
        let mut pace = Pace::default();
        for i in 0..100 {
            assert!(!pace.frame(i as f64 * 16.0, || panic!("smooth frame")));
        }
        pace.least();
        for i in 0..100 {
            assert!(!pace.frame(1600.0 + i as f64 * 90.0, || panic!("already at minimum")));
        }
    }

    #[test]
    fn one_long_frame_changes_nothing() {
        let mut pace = Pace::default();
        run(&mut pace, 0.0, 2.0, 16.0);
        assert!(!pace.frame(4000.0, || (PHONE, 2.75)));
        assert_eq!(run(&mut pace, 4016.0, 10.0, 16.0), 0);
    }
}
