//! What changed between two maps. A new compiler or a move of files gives
//! every object another name, so tiles whose names differ are compared by
//! their triangles.
use crate::compile::spread;
use crate::store::{Result, Store};
use map_format::proto::{Material, RenderTile, TileEntry};
use map_format::TileId;
use std::collections::{BTreeMap, BTreeSet};

/// Corners in the tile's units and centimetres above the sea, and the colour.
type Face = ([[i64; 3]; 3], u32);

#[derive(Default)]
struct Change {
    gone: Vec<Face>,
    new: Vec<Face>,
}

/// Rounded, as each tile counts from a base of its own.
fn faces(tile: &RenderTile) -> Result<BTreeMap<i32, BTreeMap<Face, i32>>> {
    let mut out: BTreeMap<i32, BTreeMap<Face, i32>> = BTreeMap::new();
    for part in &tile.meshes {
        let mesh = part.decode().map_err(|e| e.to_string())?;
        let colours: Vec<u32> =
            mesh.runs.iter().flat_map(|r| std::iter::repeat_n(r.rgb, r.vertices as usize)).collect();
        let all = out.entry(part.material).or_default();
        for t in mesh.indices.chunks_exact(3) {
            let mut corners = [0, 1, 2].map(|i| {
                let [x, y, h] = mesh.vertices[t[i] as usize].at.map(i64::from);
                [x, y, i64::from(tile.base_cm) + (h + 5).div_euclid(10)]
            });
            corners.sort_unstable();
            *all.entry((corners, colours[t[0] as usize])).or_default() += 1;
        }
    }
    Ok(out)
}

/// By material. Faces that only moved by rounding aren't a change.
fn compare(a: &RenderTile, b: &RenderTile) -> Result<BTreeMap<i32, Change>> {
    let (mut old, mut new) = (faces(a)?, faces(b)?);
    let materials: BTreeSet<i32> = old.keys().chain(new.keys()).copied().collect();
    let mut out = BTreeMap::new();
    for m in materials {
        let (old, mut new) = (old.remove(&m).unwrap_or_default(), new.remove(&m).unwrap_or_default());
        let mut change = Change::default();
        for (face, mut n) in old {
            if let Some(k) = new.get_mut(&face) {
                let both = n.min(*k);
                n -= both;
                *k -= both;
            }
            change.gone.extend(std::iter::repeat_n(face, n as usize));
        }
        change.new = new.into_iter().flat_map(|(f, n)| std::iter::repeat_n(f, n as usize)).collect();
        // What is left may have moved by a unit.
        let near = |f: &Face, g: &Face| {
            f.1 == g.1 && f.0.iter().flatten().zip(g.0.iter().flatten()).all(|(a, b)| (a - b).abs() <= 2)
        };
        if change.gone.len() <= 4000 {
            change.gone.retain(|f| match change.new.iter().position(|g| near(f, g)) {
                Some(i) => {
                    change.new.swap_remove(i);
                    false
                }
                None => true,
            });
        }
        if !change.gone.is_empty() || !change.new.is_empty() {
            out.insert(m, change);
        }
    }
    Ok(out)
}

fn where_is(tile: TileId, faces: &[Face]) -> String {
    let (n, mut at) = (faces.len().max(1) as f64 * 3., [0.; 3]);
    for p in faces.iter().flat_map(|f| f.0) {
        for k in 0..3 {
            at[k] += p[k] as f64 / n;
        }
    }
    let (lat, lon) = tile.at(at[0] / 65536., at[1] / 65536.);
    format!("around {:.5}, {:.5}, {:.0} m", lat.to_degrees(), lon.to_degrees(), at[2] / 100.)
}

pub fn run(old: &Store, new: &Store, channel: &str, threads: usize) -> Result<()> {
    let tiles = |s: &Store| -> Result<BTreeMap<TileId, TileEntry>> {
        let id = s.channel(channel)?.ok_or_else(|| format!("{}: no channel {channel}", s.root.display()))?.snapshot;
        s.tiles(&s.snapshot(&id)?)
    };
    let (a, b) = (tiles(old)?, tiles(new)?);
    let all: Vec<TileId> = a.keys().chain(b.keys()).copied().collect::<BTreeSet<_>>().into_iter().collect();
    let lines = spread(threads, &all, |id| {
        let name = |e: &TileEntry| (e.render.clone(), e.semantic.clone());
        let (x, y) = match (a.get(id), b.get(id)) {
            (Some(x), Some(y)) if name(x) == name(y) => return Ok((0, String::new())),
            (Some(x), Some(y)) => (x, y),
            (x, _) => return Ok((3, format!("{id}: only in the {} map", if x.is_some() { "old" } else { "new" }))),
        };
        let load =
            |s: &Store, e: &TileEntry| -> Result<RenderTile> { s.get(e.render.as_ref().ok_or("no render tile")?) };
        let (x, y) = (load(old, x)?, load(new, y)?);
        let mut parts: Vec<String> = compare(&x, &y)?
            .iter()
            .map(|(m, c)| {
                let place = where_is(*id, if c.new.is_empty() { &c.gone } else { &c.new });
                format!("{:?} -{} +{} {place}", Material::try_from(*m).unwrap_or_default(), c.gone.len(), c.new.len())
            })
            .collect();
        let copies =
            |t: &RenderTile| -> BTreeMap<i32, usize> { t.instances.iter().map(|i| (i.model, i.x.len())).collect() };
        let (p, q) = (copies(&x), copies(&y));
        for m in p.keys().chain(q.keys()).copied().collect::<BTreeSet<_>>() {
            let (p, q) = (p.get(&m).unwrap_or(&0), q.get(&m).unwrap_or(&0));
            if p != q {
                parts.push(format!("{:?} {p} → {q}", map_format::proto::Model::try_from(m).unwrap_or_default()));
            }
        }
        Ok(if parts.is_empty() { (1, String::new()) } else { (2, format!("{id}: {}", parts.join(" · "))) })
    })?;
    for (_, line) in lines.iter().filter(|l| !l.1.is_empty()) {
        println!("{line}");
    }
    let count = |kind| lines.iter().filter(|l| l.0 == kind).count();
    println!(
        "{} tiles: {} identical, {} with the same geometry, {} changed, {} in one map only",
        all.len(),
        count(0),
        count(1),
        count(2),
        count(3)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_format::mesh::{Triangles, Vertex};
    use map_format::proto::Run;

    fn tile(base_cm: i32, lift: i32, rgb: u32) -> RenderTile {
        let vertices = [[0, 0, lift], [900, 0, lift], [0, 900, lift]].map(|at| Vertex { at, uv: [0; 2] }).into();
        let mesh =
            Triangles { vertices, indices: vec![1, 2, 0], runs: vec![Run { vertices: 3, rgb, ..Default::default() }] };
        RenderTile { z: 16, base_cm, meshes: vec![mesh.encode(Material::Wall)], ..Default::default() }
    }

    #[test]
    fn only_moved_or_repainted_triangles_count() {
        let old = tile(40_000, 1_000, 7);
        assert!(compare(&old, &tile(40_100, 0, 7)).unwrap().is_empty(), "the same height from another base");
        assert!(compare(&old, &tile(40_000, 1_010, 7)).unwrap().is_empty(), "a centimetre is rounding");
        for other in [tile(40_000, 1_100, 7), tile(40_000, 1_000, 8)] {
            let c = compare(&old, &other).unwrap();
            assert_eq!(c.values().map(|c| (c.gone.len(), c.new.len())).collect::<Vec<_>>(), [(1, 1)]);
        }
    }
}
