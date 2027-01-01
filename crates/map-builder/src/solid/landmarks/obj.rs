//! Deliberately small Wavefront subset for checked-in models. Reject
//! unsupported records instead of quietly dropping faces or materials.
use super::{Material, Model, Paint, P, V};
use map_format::proto::Finish;
use base64::prelude::*;
use sha2::{Digest, Sha256};

struct Image {
    key: [u8; 32],
    bytes: Vec<u8>,
    wrap: u32,
}

pub(super) struct Geometry {
    vertices: Vec<V>,
    faces: Vec<Face>,
    shell: usize,
    images: Vec<Image>,
}

struct Face {
    indices: [usize; 3],
    paint: Paint,
    image: Option<usize>,
    uv: [[i32; 2]; 3],
    connected: bool,
    asphalt: bool,
}

impl Geometry {
    pub fn read(text: &str) -> Result<Self, usize> {
        let mut vertices = vec![];
        let mut faces = vec![];
        let mut texture = vec![];
        let mut images = vec![];
        let mut image = None;
        let mut shell = None;
        let mut finish = None;
        let mut asphalt = false;
        let mut smooth = false;
        let mut connected = false;
        for (i, line) in text.lines().enumerate() {
            let n = i + 1;
            let mut words = line.split_ascii_whitespace();
            let Some(record) = words.next() else { continue };
            let mut next = || words.next().ok_or(n);
            match record {
                "#" => continue,
                "v" => {
                    let mut value = || next()?.parse::<f64>().map_err(|_| n);
                    let v = V::new(value()?, value()?, value()?);
                    // The unit margin limits horizontal reach. Towers can be taller.
                    if !v.is_finite() || v.truncate().abs().max_element() > map_core::MARGIN || v.z.abs() > 1000. { return Err(n); }
                    vertices.push(v);
                }
                "albedo" => {
                    let wrap = next()?.parse::<u32>().ok().filter(|&w| w < 9).ok_or(n)?;
                    let bytes = BASE64_STANDARD.decode(next()?).map_err(|_| n)?;
                    images.push(Image { key: Sha256::digest(&bytes).into(), bytes, wrap });
                }
                "vt" => {
                    let mut coordinate = || next()?.parse::<f64>().ok().filter(|v| (-32.0..=32767.0 / 1024.).contains(v)).ok_or(n);
                    texture.push([coordinate()?, coordinate()?]);
                }
                // A smoothing group shares vertices across adjacent faces.
                // A new statement, material or detail level starts a new patch.
                "s" => {
                    smooth = match next()? {
                        "off" | "0" => false,
                        v => v.parse::<u32>().map_err(|_| n)? != 0,
                    };
                    connected = false;
                }
                "usemtl" => {
                    connected = false;
                    image = None;
                    let (name, rgb) = next()?.split_once('_').ok_or(n)?;
                    asphalt = name == "asphalt";
                    let (kind, surface) = match name {
                        "timber" => (Material::Wall, Finish::Timber),
                        "wood" => (Material::Wall, Finish::Wood),
                        "boards" => (Material::Wall, Finish::VerticalTimber),
                        "formwork" => (Material::Wall, Finish::BoardFormed),
                        "fabric" => (Material::Wall, Finish::Fabric),
                        "lamp" => (Material::Wall, Finish::Luminaire),
                        "wall" => (Material::Wall, Finish::Unspecified),
                        "riprap" => (Material::Wall, Finish::Riprap),
                        "cascade" => (Material::Translucent, Finish::Cascade),
                        "water" => (Material::Water, Finish::Unspecified),
                        "roof" => (Material::RoofFlat, Finish::Unspecified),
                        "metal" => (Material::Metal, Finish::Unspecified),
                        "tread" => (Material::Metal, Finish::Tread),
                        "ribbed" => (Material::Metal, Finish::Ribbed),
                        "paving" => (Material::Paving, Finish::Unspecified),
                        "stone" | "asphalt" => (Material::Concrete, Finish::Unspecified),
                        "tiles" => (Material::RoofTile, Finish::Unspecified),
                        "ashlar" => (Material::Wall, Finish::Ashlar),
                        "showcase" => (Material::Wall, Finish::Showcase),
                        "backlit" => (Material::Wall, Finish::Backlit),
                        "glass" => (Material::Wall, Finish::Glass),
                        "marble" => (Material::Wall, Finish::Marble),
                        "frosted" => (Material::Wall, Finish::Frosted),
                        _ => return Err(n),
                    };
                    if rgb.len() != 6 { return Err(n); }
                    if let Ok(id) = next() {
                        image = Some(id.parse::<usize>().ok().filter(|&i| i < images.len()).ok_or(n)?);
                    }
                    finish = Some((kind, u32::from_str_radix(rgb, 16).map_err(|_| n)?, surface));
                }
                "f" => {
                    let paint = finish.ok_or(n)?;
                    let index = |s: &str, len: usize| s.parse::<usize>().ok().filter(|i| (1..=len).contains(i)).map(|i| i - 1).ok_or(n);
                    let mut corner = || {
                        let key = next()?;
                        let (position, uv) = if image.is_some() || paint.2 == Finish::Showcase {
                            let (v, t) = key.split_once('/').ok_or(n)?;
                            let pair = texture[index(t, texture.len())?];
                            if image.is_none() && !pair.iter().all(|v| (0.0..=1.0).contains(v)) { return Err(n); }
                            let scale = if image.is_some() { 1024. } else { 65535. };
                            (v, pair.map(|x| (x * scale).round() as i32))
                        } else { (key, [0; 2]) };
                        Ok::<_, usize>((index(position, vertices.len())?, uv))
                    };
                    let corners = [corner()?, corner()?, corner()?];
                    let indices = corners.map(|c| c.0);
                    let [a, b, c] = indices;
                    if a == b || a == c || b == c { return Err(n); }
                    faces.push(Face { asphalt, indices, paint, image, uv: corners.map(|c| c.1), connected });
                    connected = smooth;
                }
                "g" if next()? == "detail" && shell.is_none() => {
                    shell = Some(faces.len());
                    connected = false;
                }
                _ => return Err(n),
            }
            if words.next().is_some() { return Err(n); }
        }
        let shell = shell.unwrap_or(faces.len());
        if shell == 0 { return Err(text.lines().count() + 1); }
        Ok(Self { vertices, faces, shell, images })
    }

    /// Match original paint once so even a two-way swap is well defined.
    pub fn repaint(&mut self, colours: &[super::catalog::Repaint]) -> bool {
        if colours.is_empty() { return true; }
        let mut used = vec![false; colours.len()];
        for face in &mut self.faces {
            if let Some(i) = colours.iter().position(|c| c.source == face.paint.1) {
                face.paint.1 = colours[i].rgb;
                used[i] = true;
            }
        }
        used.into_iter().all(|u| u)
    }

    pub fn bounds(&self) -> [P; 2] {
        self.vertices.iter().fold([P::INFINITY, P::NEG_INFINITY], |[lo, hi], v| [lo.min(v.truncate()), hi.max(v.truncate())])
    }

    /// Allow for eaves. At large complexes OSM may also include
    /// adjoining open areas such as the ends of a station concourse.
    pub fn fits(&self, bounds: [P; 2], checked: bool) -> Result<(), String> {
        let model = self.bounds();
        let span = (model[1] - model[0]).max_element();
        // A package has already passed the triangle/footprint overlap
        // check. Allow projecting balconies and observation decks.
        let tolerance = if checked { (0.16 * span).clamp(3.5, 20.) } else { (0.12 * span).clamp(2., 20.) };
        let [low, high] = [model[0] - bounds[0], model[1] - bounds[1]];
        let sides = [("west", -low.x), ("south", -low.y), ("east", high.x), ("north", high.y)];
        let (side, off) = sides.into_iter().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap();
        if off.abs() <= tolerance { return Ok(()); }
        Err(format!("the model ends {:.1} m {} the mapped outline in the {side}, more than the {tolerance:.1} m allowed",
            off.abs(), if off > 0. { "beyond" } else { "short of" }))
    }

    // The road owns the running surface, including its elevation and paint.
    // Seat a flat modelled slab just below it, keeping the structure rigid.
    // Never move a sloping or multi-level model based on a single crossing.
    pub fn seat_bridge(&mut self, centre: P, foot: f64, decks: &[map_core::Deck]) {
        use map_core::{geom, Polygon, Shape, Structure};
        let mut level = None;
        let mut triangles = vec![];
        for face in self.faces.iter().filter(|f| f.asphalt) {
            let corners = face.indices.map(|i| self.vertices[i]);
            for v in corners {
                let z = *level.get_or_insert(v.z);
                if (z - v.z).abs() > 0.001 { return; }
            }
            triangles.push(Polygon::new(vec![corners.map(|v| centre + v.truncate()).to_vec()]));
        }
        let Some(z) = level else { return };
        let slab = Shape::union(triangles);
        let bounds = slab.bounds();
        let span = (bounds[1] - bounds[0]).max_element();
        let mut drop = 0_f64;
        for deck in decks {
            if deck.structure != Structure::Bridge || !geom::overlaps(bounds, deck.asphalt.bounds()) { continue; }
            for run in slab.clip(&deck.line, true) {
                // A road passing across the bridge cannot set its level.
                if run[0].distance(run[run.len() - 1]) <= span * 0.5 { continue; }
                let low = run.iter().map(|&p| deck.height(p)).fold(f64::INFINITY, f64::min);
                // A full road clearance below the slab is another storey.
                if foot + z - low < 5. { drop = drop.max(foot + z - low + 0.05); }
            }
        }
        for v in &mut self.vertices { v.z -= drop; }
    }

    pub fn mapped_faces(&self) -> usize {
        self.faces.iter().filter(|f| f.image.is_some()).count()
    }

    pub fn draw(&self, m: &mut Model<'_>) {
        self.draw_scaled(m, 1.);
    }

    pub fn draw_scaled(&self, m: &mut Model<'_>, scale: f64) {
        let count = if m.part == 0 { self.faces.len() } else { self.shell };
        for group in self.faces[..count].chunk_by(|a, b| a.paint == b.paint && a.image == b.image) {
            let mut paint = group[0].paint;
            if let Some(i) = group[0].image.filter(|_| m.part == 0) {
                let image = &self.images[i];
                let out = super::mesh(m.meshes, Material::Wall);
                out.part(m.part);
                if out.albedo(paint.1, image.key, &image.bytes, image.wrap) {
                    paint = (Material::Wall, paint.1, Finish::Albedo);
                }
            }
            for face in group {
                m.facet(paint, face.indices.map(|i| self.vertices[i] * scale), face.connected, face.uv);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_checked_outline_allows_a_projecting_tower_deck() {
        let tower = Geometry::read("v -6 -6 55\nv 6 6 55\nv 0 0 187\nusemtl metal_aabbcc\nf 1 2 3").unwrap();
        let base = [P::splat(-2.9), P::splat(2.9)];
        assert!(tower.fits(base, true).is_ok());
        assert!(tower.fits(base, false).is_err());
        assert!(tower.fits(base.map(|p| p + 10.), true).is_err());
    }

    #[test]
    fn a_tall_tower_still_fits_inside_the_unit_margin() {
        let read = |top: &str| Geometry::read(&format!("v 0 0 0\nv 1 0 0\nv {top}\nusemtl metal_aabbcc\nf 1 2 3"));
        assert!(read("0.3099 -0.0013 250.1300").is_ok());
        assert!(read("251 0 1").is_err());
        assert!(read("0 0 1001").is_err());
    }

    #[test]
    fn display_coordinates_are_explicit_and_checked_at_the_model() {
        let panel = "v 1 0 0\nv 1 1 0\nv 1 1 1\nvt 0 0\nvt 0.2 0\nvt 0.2 1\nusemtl showcase_aabbbb\n";
        let parse = |face: &str| Geometry::read(&format!("{panel}f {face}"));
        let model = parse("1/1 2/2 3/3").unwrap();
        assert_eq!(model.faces[0].uv, [[0, 0], [13107, 0], [13107, 65535]]);
        for f in ["1 2 3", "1/1 2/0 3/3", "1/1 2/2 3/4", "1/1/1 2/2 3/3"] { assert!(parse(f).is_err()); }
        assert!(Geometry::read(&format!("{panel}f 1/1 2/2 3/3").replace("0.2", "NaN")).is_err());
    }

    #[test]
    fn a_flat_bridge_model_leaves_both_carriageways_exposed() {
        use map_core::{geom, Bore, Deck, Structure};
        let obj = "v -100 -10 4.76\nv 100 -10 4.76\nv 100 10 4.76\nv -100 10 4.76\nusemtl asphalt_555555\nf 1 2 3\nf 1 3 4";
        let centre = P::new(180., 70.);
        let deck = |a, b, z| {
            let line = vec![centre + a, centre + b];
            let asphalt = geom::stroke(&line, 7., geom::Cap::Butt);
            Deck { structure: Structure::Bridge, layer: 1, line, heights: vec![z; 2], outline: asphalt.clone(), asphalt, roads: vec![], bore: Bore::default() }
        };
        let mut tunnel = deck(P::X * -110., P::X * 110., -5.);
        tunnel.structure = Structure::Tunnel;
        let below = deck(P::X * -110., P::X * 110., -1.);
        let cross = deck(P::Y * -110., P::Y * 110., 0.);
        let east = deck(P::new(-130., -4.), P::new(130., -4.), 4.);
        let west = deck(P::new(130., 4.), P::new(-130., 4.), 3.);
        let mut model = Geometry::read(obj).unwrap();
        model.seat_bridge(centre, 1., &[tunnel, cross, below]);
        assert_eq!(model.vertices[0].z, 4.76);
        model.seat_bridge(centre, 1., &[east, west]);
        assert!(model.vertices.iter().all(|v| (v.z + 1. - 2.95).abs() < 1e-6));
    }
}
