//! Sample embedded base colour maps for the software renderer. As in the
//! object viewer, UVs start at the top left and the material tint is linear.
use crate::glb::albedo::{Face, Image};
use zune_jpeg::{
    zune_core::{bytestream::ZCursor, options::DecoderOptions},
    JpegDecoder,
};

struct Level {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
}

pub(super) struct Texture {
    wrap: [i32; 2],
    levels: Vec<Level>,
}

impl Texture {
    // glb::albedo bounds the total number of pixels across the model.
    // Check the decoder agrees with the header before allocating its output.
    pub fn decode(image: &Image) -> Option<Self> {
        let [width, height] = image.size.map(|n| n as usize);
        let bytes = &image.bytes[..];
        let (pixels, channels) = if bytes.starts_with(b"\x89PNG") {
            let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
            decoder.set_transformations(png::Transformations::normalize_to_color8());
            let mut reader = decoder.read_info().ok()?;
            if reader.info().size() != (image.size[0], image.size[1]) {
                return None;
            }
            let mut data = vec![0; reader.output_buffer_size()?];
            let frame = reader.next_frame(&mut data).ok()?;
            if frame.buffer_size() != data.len() {
                return None;
            }
            (data, frame.color_type.samples())
        } else {
            let options = DecoderOptions::default().set_max_width(width).set_max_height(height);
            let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
            decoder.decode_headers().ok()?;
            if decoder.dimensions()? != (width, height) {
                return None;
            }
            let channels = decoder.output_colorspace()?.num_components();
            (decoder.decode().ok()?, channels)
        };
        if pixels.len() != width * height * channels {
            return None;
        }
        let linear: [f32; 256] = std::array::from_fn(|i| {
            let s = i as f32 / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        });
        let pixels = pixels
            .chunks_exact(channels)
            .map(|c| {
                let rgb = if channels < 3 { [c[0]; 3] } else { [c[0], c[1], c[2]] };
                rgb.map(|i| linear[i as usize])
            })
            .collect();
        Some(Self::filtered(Level { width, height, pixels }, image.wrap))
    }

    fn filtered(source: Level, wrap: [i32; 2]) -> Self {
        let mut levels = vec![source];
        // A single pixel on a model card can cover dozens of bricks.
        while let Some(src) = levels.last().filter(|s| s.width > 1 || s.height > 1) {
            let (width, height) = (src.width.div_ceil(2), src.height.div_ceil(2));
            let mut pixels = Vec::with_capacity(width * height);
            for y in (0..src.height).step_by(2) {
                let row = y * src.width;
                let next = (y + 1).min(src.height - 1) * src.width;
                for x in (0..src.width).step_by(2) {
                    let right = (x + 1).min(src.width - 1);
                    let [a, b, c, d] = [row + x, row + right, next + x, next + right].map(|i| src.pixels[i]);
                    pixels.push([0, 1, 2].map(|k| (a[k] + b[k] + c[k] + d[k]) * 0.25));
                }
            }
            levels.push(Level { width, height, pixels });
        }
        Self { wrap, levels }
    }

    pub fn sampler(&self, face: &Face, twice_area: f64) -> impl Fn([f64; 3]) -> [f32; 3] + '_ {
        let [a, b, c] = face.uv;
        let uv_area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
        let ratio = uv_area * self.levels[0].pixels.len() as f32 / twice_area.abs() as f32;
        let mip = (0.5 * ratio.log2()).round() as usize;
        let level = &self.levels[mip.min(self.levels.len() - 1)];
        move |weights| {
            let [u, v] = [0, 1].map(|i| weights[0] * a[i] as f64 + weights[1] * b[i] as f64 + weights[2] * c[i] as f64);
            let (x0, x1, fx) = axis(u, level.width, self.wrap[0]);
            let (y0, y1, fy) = axis(v, level.height, self.wrap[1]);
            let row = |y: usize| {
                let a = level.pixels[y * level.width + x0];
                let b = level.pixels[y * level.width + x1];
                [0, 1, 2].map(|i| a[i] + fx * (b[i] - a[i]))
            };
            let (lo, hi) = (row(y0), row(y1));
            [0, 1, 2].map(|i| lo[i] + fy * (hi[i] - lo[i]))
        }
    }
}

fn axis(t: f64, size: usize, wrap: i32) -> (usize, usize, f32) {
    let n = size as i32;
    let u = match wrap {
        33071 => t.clamp(0., 1.),
        33648 => 1. - (t.rem_euclid(2.) - 1.).abs(),
        _ => t.rem_euclid(1.),
    } * size as f64
        - 0.5;
    let index = |i: i32| (if wrap == 10497 { i.rem_euclid(n) } else { i.clamp(0, n - 1) }) as usize;
    let i = u.floor() as i32;
    (index(i), index(i + 1), (u - u.floor()) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gltf_wrap_modes_at_texel_centres_and_seams() {
        assert_eq!(axis(-0.125, 4, 10497), (3, 0, 0.));
        assert_eq!(axis(0., 4, 10497), (3, 0, 0.5));
        assert_eq!(axis(1.375, 4, 33648), (2, 3, 0.));
        assert_eq!(axis(1.375, 4, 33071), (3, 3, 0.5));
    }

    #[test]
    fn distant_tiles_average_instead_of_sampling_a_single_texel() {
        let source = Level { width: 2, height: 2, pixels: vec![[1.; 3], [0.; 3], [0.; 3], [1.; 3]] };
        let texture = Texture::filtered(source, [10497; 2]);
        let face = Face { image: 0, uv: [[0.25, 0.25], [1.25, 0.25], [0.25, 1.25]] };
        assert_eq!(texture.sampler(&face, 64.)([1., 0., 0.]), [1.; 3]);
        assert_eq!(texture.sampler(&face, 64.)([0.75, 0.25, 0.]), [0.5; 3]);
        assert_eq!(texture.sampler(&face, 1.)([1., 0., 0.]), [0.5; 3]);
    }
}
