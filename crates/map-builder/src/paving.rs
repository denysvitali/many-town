//! Look for isolated peaks and steep slopes in sidewalks and paved squares.
//! Use the finished mesh so this works on published maps, including partial pulls.
use crate::{current, store::Result, Options};
use map_core::P;
use map_format::geo::ecef;
use map_format::proto::{Material, RenderTile};
use map_format::{TileId, LEVELS, RENDER_EXTENT, SHARD};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scan {
    Peaks,
    Slopes,
}

#[derive(Debug)]
struct Peak {
    at: [i32; 2],
    low: i32,
    high: i32,
}

impl Peak {
    fn rise(&self) -> f64 {
        (f64::from(self.high) - f64::from(self.low)) / 1000.
    }
}

fn scan(tile: &RenderTile, metres: f64, mode: Scan) -> Result<Vec<Peak>> {
    let min_drop = match mode {
        Scan::Peaks => 1.5,
        Scan::Slopes => 1.,
    };
    // Key by position, including height. Mesh runs can duplicate a vertex,
    // and a bridge can pass directly over another piece of paving.
    let mut sides = BTreeMap::<_, Vec<(P, i32)>>::new();
    let mut higher = HashSet::new();
    for mesh in tile.meshes.iter().filter(|m| m.kind() == Material::Paving) {
        let t = mesh.decode()?;
        for face in t.indices.chunks_exact(3) {
            let v = [face[0], face[1], face[2]].map(|i| t.vertices[i as usize].at);
            let xy = v.map(|[x, y, _]| P::new(f64::from(x), f64::from(y)));
            // South-positive. Ignore vertical faces, bottoms and collapsed slivers.
            if (xy[1] - xy[0]).perp_dot(xy[2] - xy[0]) >= 0. {
                continue;
            }
            for (mut i, mut j) in [(0, 1), (1, 2), (2, 0)] {
                if v[i][2] < v[j][2] {
                    std::mem::swap(&mut i, &mut j);
                }
                let drop = f64::from(v[i][2].abs_diff(v[j][2])) / 1000.;
                if mode == Scan::Peaks && drop > 0.1 {
                    higher.insert(v[j]);
                }
                if drop < min_drop {
                    continue;
                }
                let side = xy[j] - xy[i];
                let length = side.length() * metres / RENDER_EXTENT;
                if length >= 0.25 && drop >= 0.35 * length {
                    sides.entry(v[i]).or_default().push((side.normalize(), v[j][2]));
                }
            }
        }
    }
    let mut found = vec![];
    for (peak, falls) in sides {
        if higher.contains(&peak) {
            continue;
        }
        let [x, y, high] = peak;
        let mut low = high;
        for (i, &(a, h)) in falls.iter().enumerate() {
            // A ramp can climb all the way to a wall without a local peak.
            if mode == Scan::Slopes {
                low = low.min(h);
                continue;
            }
            // Two steep descents at least 120 degrees apart, returning
            // to roughly the same level. Score by the lesser of the drops.
            for &(b, k) in &falls[..i] {
                if a.dot(b) <= -0.5 && h.abs_diff(k) <= 750 {
                    low = low.min(h.max(k));
                }
            }
        }
        if low < high {
            found.push(Peak { at: [x, y], low, high });
        }
    }
    Ok(found)
}

pub(super) fn run(o: &Options, args: &[String]) -> Result<()> {
    let mode = match args {
        [] => Scan::Peaks,
        [arg] if arg == "slopes" => Scan::Slopes,
        _ => return Err("usage: map-builder paving [slopes]".into()),
    };
    let touches = |id| o.areas.is_empty() || o.areas.iter().any(|a| a.touches(id));
    let mut snapshot = current(o)?;
    snapshot.shards.retain(|s| touches(TileId { z: SHARD, x: s.x, y: s.y }));
    let mut hits = vec![];
    let mut count = 0;
    for (id, entry) in o.store.tiles(&snapshot)? {
        if id.z != LEVELS[2] || !touches(id) {
            continue;
        }
        let tile: RenderTile = o.store.get(entry.render.as_ref().ok_or("missing render tile")?)?;
        if (tile.z, tile.x, tile.y) != (u32::from(id.z), id.x, id.y) {
            return Err(format!("wrong render tile for {id}").into());
        }
        count += 1;
        for peak in scan(&tile, id.metres(), mode)? {
            let [u, v] = peak.at.map(|x| f64::from(x) / RENDER_EXTENT);
            let (lat, lon) = id.at(u, v);
            let low = f64::from(tile.base_cm) / 100. + f64::from(peak.low) / 1000.;
            hits.push((peak.rise(), lat, lon, low, id));
        }
    }
    if count == 0 {
        return Err("no detail tiles in this area".into());
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Report the strongest finding within ten metres, including across tile edges.
    let mut shown = vec![];
    for (rise, lat, lon, low, id) in hits {
        let p = ecef(lat, lon, 0.);
        if shown.iter().any(|&q| p.distance(q) < 10.) {
            continue;
        }
        shown.push(p);
        let (lat, lon, high) = (lat.to_degrees(), lon.to_degrees(), low + rise);
        println!("{rise:.2} m  {low:.2}–{high:.2}  {id}  https://many.town/#{lat:.7},{lon:.7},{:.1},0,-90", high + 15.);
    }
    println!("{} candidates in {count} detail tiles", shown.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_format::mesh::{Triangles, Vertex};
    use map_format::proto::Run;

    // Two faces share an apex but no indices. XY in centimetres, heights in millimetres.
    fn ridge(left: i32, right: i32, kind: Material) -> RenderTile {
        let face = |points: [[i32; 3]; 3], material| {
            Triangles {
                vertices: points.map(|at| Vertex { at, uv: [0; 2] }).to_vec(),
                indices: vec![0, 1, 2],
                runs: vec![Run { vertices: 3, ..Default::default() }],
            }
            .encode(material)
        };
        let (top, back) = ([600, 100, 4000], [600, 600, 3950]);
        RenderTile {
            meshes: vec![
                face([top, [0, 100, left], back], Material::Paving),
                face([top, back, [1200, 100, right]], kind),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn sharp_peak_with_two_low_sides() {
        let metres = RENDER_EXTENT / 100.;
        let peaks = |left, right| scan(&ridge(left, right, Material::Paving), metres, Scan::Peaks).unwrap();
        let result = peaks(100, 200);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].at, [600, 100]);
        assert_eq!(result[0].rise(), 3.8);
        for (a, b) in [(4000, 4000), (3880, 3880), (0, 4000), (0, 1200), (2000, 2000)] {
            assert!(peaks(a, b).is_empty());
        }
        assert!(scan(&ridge(0, 0, Material::Concrete), metres, Scan::Peaks).unwrap().is_empty());
        assert!(scan(&ridge(0, 0, Material::Paving), metres / 100., Scan::Peaks).unwrap().is_empty());
    }

    #[test]
    fn one_sided_slope() {
        let metres = RENDER_EXTENT / 100.;
        let mut tile = ridge(4000, 2800, Material::Paving);
        let slopes = |tile: &RenderTile, scale| scan(tile, scale, Scan::Slopes).unwrap();
        assert!(scan(&tile, metres / 2., Scan::Peaks).unwrap().is_empty());
        let result = slopes(&tile, metres / 2.);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].at, [600, 100]);
        assert_eq!(result[0].rise(), 1.2);
        assert!(slopes(&tile, metres).is_empty()); // 20% grade
        assert!(slopes(&tile, metres / 100.).is_empty()); // tiny edge
        assert!(slopes(&ridge(4000, 2800, Material::Concrete), metres / 2.).is_empty());

        let mut face = tile.meshes[1].decode().unwrap();
        face.indices.reverse();
        tile.meshes[1] = face.encode(Material::Paving);
        assert!(slopes(&tile, metres / 2.).is_empty()); // underside
    }
}
