//! Reads what a check needs from a GLB, trusting nothing in it.
pub mod albedo;
use albedo::Albedo;
use serde_json::Value;
use std::collections::BTreeSet;

type Matrix = [f64; 16];
const ONE: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

pub type Triangle = [[f64; 3]; 3];

/// Surface appearance of one triangle: linear RGB `baseColorFactor` and `doubleSided`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub color: [f32; 3],
    pub double_sided: bool,
    pub material: usize,
    /// In a node named "detail": too small to be seen from afar.
    pub detail: bool,
    /// Shares a corner with the triangle before it, so both shade as one surface.
    pub joined: bool,
}

impl Default for Paint {
    fn default() -> Self {
        Self { color: [0.72, 0.72, 0.70], double_sided: false, material: 0, detail: false, joined: false }
    }
}

/// Triangles with their places in metres, surface paint, and the names of the materials used.
#[derive(Debug)]
pub struct Shape {
    pub triangles: Vec<Triangle>,
    pub paints: Vec<Paint>,
    pub material_names: Vec<String>,
    pub materials: BTreeSet<String>,
}

fn must(ok: bool, text: &str) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(text.into())
    }
}

/// Those that only change how a surface looks. Compressed geometry can't be
/// measured here and isn't accepted yet.
fn harmless(extension: &str) -> bool {
    extension.starts_with("KHR_materials_")
        || ["KHR_texture_transform", "KHR_mesh_quantization", "EXT_texture_webp"].contains(&extension)
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn index(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok())
}

pub fn read(bytes: &[u8], limit: usize) -> Result<Shape, String> {
    parse(bytes, limit, None).map(|(shape, _)| shape)
}

pub fn read_for_viewer(bytes: &[u8], limit: usize) -> Result<(Shape, Albedo), String> {
    parse(bytes, limit, Some(Albedo::default())).map(|(shape, maps)| (shape, maps.unwrap_or_default()))
}

fn parse(bytes: &[u8], limit: usize, maps: Option<Albedo>) -> Result<(Shape, Option<Albedo>), String> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    must(bytes.len() >= 20 && bytes.starts_with(b"glTF"), "not a GLB file")?;
    must(word(4) == Some(2), "not glTF 2.0")?;
    must(word(8).is_some_and(|n| n as usize == bytes.len()), "the length in the header is wrong")?;
    let (mut json, mut bin, mut at) = (None, None, 12);
    while at < bytes.len() {
        let cut = || "a chunk is cut off".to_string();
        let (size, kind) = word(at).zip(word(at + 4)).ok_or_else(cut)?;
        let end = (at + 8).checked_add(size as usize).ok_or_else(cut)?;
        let part = bytes.get(at + 8..end).ok_or_else(cut)?;
        match &kind.to_le_bytes() {
            b"JSON" if json.is_none() => {
                json = Some(serde_json::from_slice::<Value>(part).map_err(|_| "its JSON is broken")?)
            }
            b"BIN\0" if bin.is_none() => bin = Some(part),
            _ => {}
        }
        at = end;
    }
    let json = json.filter(Value::is_object).ok_or("no JSON chunk")?;
    let odd: BTreeSet<&str> = ["extensionsUsed", "extensionsRequired"]
        .iter()
        .flat_map(|k| list(&json[k]))
        .map(|e| e.as_str().unwrap_or("something unnamed"))
        .filter(|e| !harmless(e))
        .collect();
    if !odd.is_empty() {
        let odd = odd.into_iter().collect::<Vec<_>>().join(", ");
        return Err(format!("uses {odd}. Export without compression and without this extension"));
    }
    must(
        ["buffers", "images"].iter().flat_map(|k| list(&json[k])).all(|part| part.get("uri").is_none()),
        "points to a file or address outside. Embed everything",
    )?;
    must(
        ["skins", "animations"].iter().all(|k| list(&json[k]).is_empty()),
        "has bones or animations. Only what stands still belongs on the map",
    )?;

    let mut reader = Reader {
        maps,
        seen: vec![false; list(&json["nodes"]).len()],
        json: &json,
        bin: bin.unwrap_or_default(),
        limit,
        shape: Shape { triangles: vec![], paints: vec![], material_names: vec![], materials: BTreeSet::new() },
    };
    let scene = json.get("scene").map_or(Some(0), index).unwrap_or(usize::MAX);
    for root in list(&json["scenes"][scene]["nodes"]) {
        reader.visit(root, &ONE, 0, false)?;
    }
    must(!reader.shape.triangles.is_empty(), "has no triangles in its scene")?;
    Ok((reader.shape, reader.maps))
}

struct Reader<'a> {
    maps: Option<Albedo>,
    json: &'a Value,
    bin: &'a [u8],
    limit: usize,
    seen: Vec<bool>,
    shape: Shape,
}

impl<'a> Reader<'a> {
    fn visit(&mut self, node: &Value, parent: &Matrix, depth: usize, detail: bool) -> Result<(), String> {
        // Each node once, as glTF asks. Shared children would let a small file
        // unfold without end.
        let broken = || "the node tree is broken".to_string();
        let i = index(node).filter(|i| depth < 64 && self.seen.get(*i) == Some(&false)).ok_or_else(broken)?;
        self.seen[i] = true;
        let json = self.json;
        let node = &json["nodes"][i];
        let m = mul(parent, &local(node)?);
        let detail = detail || node["name"] == "detail";
        if let Some(mesh) = node.get("mesh") {
            let mesh = index(mesh).and_then(|i| json["meshes"].get(i)).ok_or_else(broken)?;
            for part in list(&mesh["primitives"]) {
                self.part(part, &m, detail)?;
            }
        }
        list(&node["children"]).iter().try_for_each(|child| self.visit(child, &m, depth + 1, detail))
    }

    fn part(&mut self, part: &Value, m: &Matrix, detail: bool) -> Result<(), String> {
        must(part.get("mode").is_none_or(|mode| mode == 4), "only plain triangles")?;
        let places = self.column(&part["attributes"]["POSITION"], true)?;
        let order = part.get("indices").map(|i| self.column(i, false)).transpose()?;
        let count = order.as_ref().map_or(places.count, |o| o.count);
        // An empty part would cost time without counting towards the limit.
        must(count >= 3 && count % 3 == 0, "a part whose corners don't make whole triangles")?;
        if self.shape.triangles.len() + count / 3 > self.limit {
            return Err(format!("more than {} triangles", self.limit));
        }
        let corner = |i: usize| {
            let k = order.as_ref().map_or(i, |o| o.whole(i));
            must(k < places.count, "an index points nowhere")?;
            let p = [0, 1, 2].map(|axis| places.float(k, axis));
            let out = [0, 1, 2].map(|r| m[r] * p[0] + m[r + 4] * p[1] + m[r + 8] * p[2] + m[r + 12]);
            must(out.iter().all(|v| v.is_finite()), "a corner is not a number")?;
            Ok::<_, String>(out)
        };
        let mat = part.get("material").and_then(index).and_then(|i| self.json["materials"].get(i));
        let name = mat.and_then(|m| m["name"].as_str()).unwrap_or_default();
        // Some models name the wood finish wood.rrggbb. Resolve it here so
        // validation and export see the same shared timber variant.
        let name = match name.strip_prefix("wood.") {
            Some(rgb) if rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit()) => format!("timber.wood_{rgb}"),
            _ => name.to_owned(),
        };
        let mat_idx = match self.shape.material_names.iter().position(|n| n == &name) {
            Some(idx) => idx,
            None => {
                self.shape.material_names.push(name.clone());
                self.shape.material_names.len() - 1
            }
        };
        let mut paint = material_paint(mat);
        if let Some(maps) = &mut self.maps {
            maps.faces.resize_with(self.shape.triangles.len() + count / 3, || None);
            if let Some(m) = mat {
                if self.albedo(part, m, count, order.as_ref()).is_some()
                    && m["pbrMetallicRoughness"].get("baseColorFactor").is_none()
                {
                    paint.color = [1.; 3];
                }
            }
        }
        (paint.material, paint.detail) = (mat_idx, detail);
        for i in (0..count).step_by(3) {
            paint.joined = i > 0
                && order.as_ref().is_some_and(|o| (i..i + 3).any(|a| (i - 3..i).any(|b| o.whole(a) == o.whole(b))));
            self.shape.triangles.push([corner(i)?, corner(i + 1)?, corner(i + 2)?]);
            self.shape.paints.push(paint);
        }
        self.shape.materials.insert(name);
        Ok(())
    }

    fn column(&self, accessor: &Value, places: bool) -> Result<Column<'a>, String> {
        let odd = "geometry in a form that cannot be read (sparse, signed or missing)";
        let a = index(accessor).and_then(|i| self.json["accessors"].get(i)).ok_or(odd)?;
        let view = index(&a["bufferView"]).and_then(|i| self.json["bufferViews"].get(i)).ok_or(odd)?;
        let kind = a["componentType"].as_u64();
        must(a.get("sparse").is_none(), odd)?;
        let size = if places {
            must(a["type"] == "VEC3" && kind == Some(5126), "positions must be VEC3 of 32 bit floats")?;
            12
        } else {
            must(a["type"] == "SCALAR", odd)?;
            match kind {
                Some(5121) => 1,
                Some(5123) => 2,
                Some(5125) => 4,
                _ => return Err(odd.into()),
            }
        };
        let number = |v: &Value, k: &str, default| v.get(k).map_or(Some(default), index).ok_or(odd);
        let count = index(&a["count"]).ok_or(odd)?;
        let step = number(view, "byteStride", size)?;
        let from = number(view, "byteOffset", 0)?.saturating_add(number(a, "byteOffset", 0)?);
        let end = step.saturating_mul(count.saturating_sub(1)).saturating_add(from).saturating_add(size);
        must(step >= size && (count == 0 || end <= self.bin.len()), "geometry outside of the file")?;
        Ok(Column { data: self.bin, from, step, size, count })
    }
}

/// An accessor whose range has been checked against the file.
struct Column<'a> {
    data: &'a [u8],
    from: usize,
    step: usize,
    size: usize,
    count: usize,
}

impl Column<'_> {
    fn whole(&self, i: usize) -> usize {
        let at = self.from + i * self.step;
        self.data[at..at + self.size].iter().rev().fold(0, |n, b| n << 8 | usize::from(*b))
    }

    fn float(&self, i: usize, axis: usize) -> f64 {
        let at = self.from + i * self.step + axis * 4;
        f64::from(f32::from_le_bytes([self.data[at], self.data[at + 1], self.data[at + 2], self.data[at + 3]]))
    }
}

fn material_paint(mat: Option<&Value>) -> Paint {
    let Some(mat) = mat else { return Paint::default() };
    let color = mat
        .get("pbrMetallicRoughness")
        .and_then(|p| p.get("baseColorFactor"))
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .and_then(|a| Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?]))
        .filter(|c| c.iter().all(|v| v.is_finite()))
        .map(|c| c.map(|v| v.clamp(0.0, 1.0) as f32))
        .unwrap_or(Paint::default().color);
    let double_sided = mat.get("doubleSided").and_then(Value::as_bool).unwrap_or(false);
    Paint { color, double_sided, ..Paint::default() }
}

fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| (0..4).map(|k| a[i % 4 + 4 * k] * b[i / 4 * 4 + k]).sum())
}

fn numbers<const N: usize>(v: Option<&Value>, default: [f64; N]) -> Result<[f64; N], String> {
    let Some(v) = v else { return Ok(default) };
    let all: Option<Vec<f64>> = list(v).iter().map(Value::as_f64).collect();
    all.and_then(|n| n.try_into().ok()).ok_or_else(|| "a node's place is not made of numbers".into())
}

fn local(node: &Value) -> Result<Matrix, String> {
    if let Some(m) = node.get("matrix") {
        return numbers(Some(m), ONE);
    }
    let [x, y, z, w] = numbers(node.get("rotation"), [0.0, 0.0, 0.0, 1.0])?;
    let [a, b, c] = numbers(node.get("scale"), [1.0; 3])?;
    let [t, u, v] = numbers(node.get("translation"), [0.0; 3])?;
    Ok([
        (1.0 - 2.0 * (y * y + z * z)) * a,
        2.0 * (x * y + z * w) * a,
        2.0 * (x * z - y * w) * a,
        0.0,
        2.0 * (x * y - z * w) * b,
        (1.0 - 2.0 * (x * x + z * z)) * b,
        2.0 * (y * z + x * w) * b,
        0.0,
        2.0 * (x * z + y * w) * c,
        2.0 * (y * z - x * w) * c,
        (1.0 - 2.0 * (x * x + y * y)) * c,
        0.0,
        t,
        u,
        v,
        1.0,
    ])
}
