//! The geometry subset of Mapbox Vector Tiles used by the globe.
use prost::Message;

#[derive(Message)]
pub struct Tile {
    #[prost(message, repeated, tag = "3")]
    pub layers: Vec<Layer>,
}
#[derive(Message)]
pub struct Layer {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(message, repeated, tag = "2")]
    pub features: Vec<Feature>,
    #[prost(uint32, optional, tag = "5")]
    pub extent: Option<u32>,
}
#[derive(Message)]
pub struct Feature {
    #[prost(uint32, tag = "3")]
    pub kind: u32,
    #[prost(uint32, repeated, tag = "4")]
    pub geometry: Vec<u32>,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Move(f64, f64),
    Line(f64, f64),
    Close,
}

impl Feature {
    // MVT delta coordinates continue across rings. Stop at a malformed command.
    pub fn trace(&self, mut emit: impl FnMut(Step)) -> Option<()> {
        let mut words = self.geometry.iter().copied();
        let (mut x, mut y) = (0i32, 0i32);
        let delta = |v: u32| (v >> 1) as i32 ^ -((v & 1) as i32);
        while let Some(cmd) = words.next() {
            let count = cmd >> 3;
            match cmd & 7 {
                1 | 2 if count > 0 => {
                    for _ in 0..count {
                        x = x.checked_add(delta(words.next()?))?;
                        y = y.checked_add(delta(words.next()?))?;
                        emit(if cmd & 7 == 1 {
                            Step::Move(x.into(), y.into())
                        } else {
                            Step::Line(x.into(), y.into())
                        });
                    }
                }
                7 if count == 1 => emit(Step::Close),
                _ => return None,
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_layer() {
        let tile = Tile::decode(&b"\x1a\x07\x0a\x05water"[..]).unwrap();
        assert_eq!(tile.layers[0].name, "water");
    }
    #[test]
    fn rings_and_truncation() {
        let mut f = Feature { kind: 3, geometry: vec![9, 4, 6, 18, 1, 0, 0, 3, 15, 9, 2, 2] };
        let mut path = vec![];
        assert!(f.trace(|s| path.push(s)).is_some());
        assert_eq!(path, [Step::Move(2., 3.), Step::Line(1., 3.), Step::Line(1., 1.), Step::Close, Step::Move(2., 2.)]);
        f.geometry.push(u32::MAX);
        assert!(f.trace(|_| {}).is_none());
        f.geometry = vec![10, 1];
        assert!(f.trace(|_| {}).is_none());
    }
}
