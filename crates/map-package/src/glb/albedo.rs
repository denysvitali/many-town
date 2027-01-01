//! Optional base colour maps for the viewer, portraits and map compiler. Geometry-only clients never
//! allocate UVs or copy image data. Unsupported maps retain their material tint.
use super::{index, Column, Reader};
use serde_json::Value;

#[derive(Default)]
pub struct Albedo {
    pub images: Vec<Image>,
    pub faces: Vec<Option<Face>>,
}

pub struct Image {
    texture: usize,
    pub bytes: Vec<u8>,
    pub wrap: [i32; 2],
    pub size: [u32; 2],
}

pub struct Face {
    pub image: usize,
    pub uv: [[f32; 2]; 3],
}

fn dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return Some([
            u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?),
            u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?),
        ]);
    }
    let mut tail = bytes.strip_prefix(&[255, 216])?;
    let word = |a: &[u8]| u16::from_be_bytes([a[0], a[1]]) as usize;
    while let [255, marker, rest @ ..] = tail {
        let len = word(rest.get(..2)?);
        if len < 2 {
            return None;
        }
        if matches!(marker, 0xc0..=0xc2) {
            let frame = rest.get(..len)?;
            return Some([word(frame.get(5..7)?) as u32, word(frame.get(3..5)?) as u32]);
        }
        tail = rest.get(len..)?;
    }
    None
}

fn offset(v: &Value) -> Option<usize> {
    v.get("byteOffset").map_or(Some(0), index)
}

impl Reader<'_> {
    pub(super) fn albedo(&mut self, part: &Value, mat: &Value, count: usize, order: Option<&Column<'_>>) -> Option<()> {
        let maps = self.maps.as_mut()?;
        let info = &mat["pbrMetallicRoughness"]["baseColorTexture"];
        let tex = index(&info["index"])?;
        let tr = &info["extensions"]["KHR_texture_transform"];
        let set = tr.get("texCoord").or_else(|| info.get("texCoord")).map_or(Some(0), index)?;
        let accessor = index(&part["attributes"][format!("TEXCOORD_{set}")])?;
        let a = self.json["accessors"].get(accessor)?;
        if a["type"] != "VEC2" || a.get("sparse").is_some() {
            return None;
        }
        let width = match index(&a["componentType"])? {
            5126 => 4,
            5123 if a["normalized"] == true => 2,
            5121 if a["normalized"] == true => 1,
            _ => return None,
        };
        let view = |v: &Value| {
            let b = self.json["bufferViews"].get(index(&v["bufferView"])?)?;
            if index(&b["buffer"])? != 0 {
                return None;
            }
            let data = self.bin.get(offset(b)?..)?.get(..index(&b["byteLength"])?)?;
            Some((b, data))
        };
        let (b, data) = view(a)?;
        let stride = b.get("byteStride").map_or(Some(2 * width), index)?;
        if stride < width * 2 {
            return None;
        }
        let data = data.get(offset(a)?..)?;
        let len = index(&a["count"])?;
        let pair = |field: &str, default: f32| [0, 1].map(|i| tr[field][i].as_f64().map_or(default, |x| x as f32));
        let [sx, sy] = pair("scale", 1.);
        let [dx, dy] = pair("offset", 0.);
        let (sin, cos) = (tr["rotation"].as_f64().unwrap_or_default() as f32).sin_cos();
        let uv = |i: usize| {
            let j = order.map_or(i, |o| o.whole(i));
            if j >= len {
                return None;
            }
            let row = data.get(j.checked_mul(stride)?..)?.get(..width * 2)?;
            let read = |v: &[u8]| match width {
                1 => v[0] as f32 / 255.,
                2 => u16::from_le_bytes([v[0], v[1]]) as f32 / 65535.,
                _ => f32::from_le_bytes([v[0], v[1], v[2], v[3]]),
            };
            let (u, v) = (sx * read(row), sy * read(&row[width..]));
            let p = [dx + cos * u - sin * v, dy + sin * u + cos * v];
            p.iter().all(|c| c.is_finite()).then_some(p)
        };
        // Avoid partial texturing when just the last index is invalid.
        let coords = (0..count).map(uv).collect::<Option<Vec<_>>>()?;
        let image = if let Some(i) = maps.images.iter().position(|im| im.texture == tex) {
            i
        } else {
            let t = self.json["textures"].get(tex)?;
            let source = self.json["images"].get(index(&t["source"])?)?;
            let (_, data) = view(source)?;
            // Bound both compressed copies and the GPU allocation, even for
            // textures referring to overlapping ranges of the same buffer.
            if maps.images.len() >= 16
                || data.len() + maps.images.iter().map(|i| i.bytes.len()).sum::<usize>() > 20_000_000
            {
                return None;
            }
            let size = dimensions(data)?;
            if !size.iter().all(|n| (1..=2048).contains(n))
                || size[0] * size[1] + maps.images.iter().map(|i| i.size[0] * i.size[1]).sum::<u32>() > 8_388_608
            {
                return None;
            }
            let sampler = index(&t["sampler"]).and_then(|i| self.json["samplers"].get(i));
            let wrap = ["wrapS", "wrapT"].map(|k| match sampler.and_then(|s| index(&s[k])) {
                Some(x @ (33071 | 33648)) => x as i32,
                _ => 10497,
            });
            maps.images.push(Image { texture: tex, bytes: data.to_vec(), wrap, size });
            maps.images.len() - 1
        };
        for i in (0..count).step_by(3) {
            maps.faces[self.shape.triangles.len() + i / 3] =
                Some(Face { image, uv: [coords[i], coords[i + 1], coords[i + 2]] });
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glb::{read, read_for_viewer};
    use serde_json::json;

    fn model(width: u32, uv_size: usize) -> Vec<u8> {
        let mut bin = vec![0; 36];
        bin[12..16].copy_from_slice(&1f32.to_le_bytes());
        bin[28..32].copy_from_slice(&1f32.to_le_bytes());
        bin.extend([2, 0, 1, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0]);
        bin.extend(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        bin.extend(width.to_be_bytes());
        bin.extend(8u32.to_be_bytes());
        let mut data=json!({
            "asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_1":2},"indices":1,"material":0},
            {"attributes":{"POSITION":0}}]}],
            "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0,
                "extensions":{"KHR_texture_transform":{"texCoord":1,"offset":[0.5,0],"scale":[2,1]}}}}}],
            "textures":[{"source":0,"sampler":0}],"samplers":[{"wrapS":33071}],
            "images":[{"bufferView":3,"mimeType":"image/png"}],
            "buffers":[{"byteLength":bin.len()}],
            "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":3},
              {"buffer":0,"byteOffset":40,"byteLength":uv_size,"byteStride":4},{"buffer":0,"byteOffset":52,"byteLength":24}],
            "accessors":[{"bufferView":0,"count":3,"componentType":5126,"type":"VEC3"},
              {"bufferView":1,"count":3,"componentType":5121,"type":"SCALAR"},
              {"bufferView":2,"count":3,"componentType":5121,"type":"VEC2","normalized":true}]
        }).to_string().into_bytes();
        data.resize(data.len().next_multiple_of(4), b' ');
        let mut bytes = b"glTF\x02\0\0\0".to_vec();
        bytes.extend(((28 + data.len() + bin.len()) as u32).to_le_bytes());
        for (kind, chunk) in [(b"JSON", data), (b"BIN\0", bin)] {
            bytes.extend((chunk.len() as u32).to_le_bytes());
            bytes.extend(kind);
            bytes.extend(chunk);
        }
        bytes
    }

    #[test]
    fn follows_indices_stride_and_texture_transform() {
        let bytes = model(16, 12);
        let (shape, maps) = read_for_viewer(&bytes, 2).unwrap();
        assert_eq!(read(&bytes, 2).unwrap().triangles, shape.triangles);
        assert_eq!(maps.images[0].size, [16, 8]);
        assert_eq!(maps.images[0].wrap, [33071, 10497]);
        assert_eq!(maps.faces[0].as_ref().unwrap().uv, [[0.5, 1.], [0.5, 0.], [2.5, 0.]]);
        assert_eq!(shape.paints[0].color, [1.; 3]);
        assert!(maps.faces[1].is_none());
    }

    #[test]
    fn portrait_samples_the_embedded_image_and_falls_back_on_truncation() {
        let (shape, mut maps) = read_for_viewer(&model(16, 12), 2).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portrait.png");
        let draw = |maps: &Albedo| {
            crate::render::portrait(&shape, maps, 0., &path).unwrap();
            let file = std::io::BufReader::new(std::fs::File::open(&path).unwrap());
            let mut reader = png::Decoder::new(file).read_info().unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut pixels).unwrap();
            pixels
        };
        let fallback = draw(&maps);
        assert!(fallback.chunks_exact(4).any(|p| p[1] > 100 && p[3] == 255));
        let bytes = &mut maps.images[0].bytes;
        bytes.clear();
        let mut encoder = png::Encoder::new(bytes, 16, 8);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&[255, 0, 0].repeat(16 * 8)).unwrap();
        let textured = draw(&maps);
        assert!(textured.chunks_exact(4).any(|p| p[0] > 100 && p[1..] == [0, 0, 255]));
        assert!(textured.iter().skip(3).step_by(4).eq(fallback.iter().skip(3).step_by(4)));
    }

    #[test]
    fn map_conversion_keeps_the_image_and_transformed_corner_order() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.glb"), model(16, 12)).unwrap();
        let obj = crate::compile::glb_to_obj(dir.path(), "test.glb", 0.).unwrap();
        assert!(obj.contains("albedo 1 iVBOR"));
        assert!(obj.contains("vt 0.5 1\nvt 0.5 0\nvt 2.5 0"));
        assert!(obj.contains("usemtl wall_ffffff 0"));
        assert_eq!(obj.lines().filter(|line| line.starts_with("f ") && line.contains('/')).count(), 1);
    }

    #[test]
    fn skip_oversize_and_truncated_views() {
        for bytes in [model(2049, 12), model(16, 9)] {
            let (_, maps) = read_for_viewer(&bytes, 2).unwrap();
            assert!(maps.images.is_empty());
            assert!(maps.faces.iter().all(Option::is_none));
        }
        assert_eq!(dimensions(&[255, 216, 255, 192, 0, 7, 8, 0, 5, 0, 10]), Some([10, 5]));
        assert_eq!(dimensions(&[255, 216, 255, 192, 0, 7, 8]), None);
    }
}
