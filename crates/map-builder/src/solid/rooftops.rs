//! Venetian blocks frequently share a footprint across many narrow houses.
//! Keep the survey intact in the semantic map and partition only the shell.
use super::{geom, mesh, Building, Local, Material, Meshes, Polygon, Shape, P};

pub(super) fn wings(b: &Building) -> Option<Vec<Building>> {
    let (o, u, half) = geom::oriented_box(&b.polygon.rings[0]);
    if half.x < 15. || half.x > 90. || half.y > 50. || b.min_height != 0. {
        return None;
    }
    let (nx, ny) = ((half.x / 9.).round() as usize, (half.y / 11.).round().max(1.) as usize);
    let point = |x: usize, y: usize| {
        o + u * (half.x + 0.05) * (2. * x as f64 / nx as f64 - 1.) + u.perp() * (half.y + 0.05) * (2. * y as f64 / ny as f64 - 1.)
    };
    let whole = Shape::from(b.polygon.clone());
    let mut wings = vec![];
    for x in 0..nx {
        for y in 0..ny {
            let lot = Polygon::quad([point(x, y), point(x + 1, y), point(x + 1, y + 1), point(x, y + 1)]);
            for polygon in whole.and(&lot.into()).0 {
                let depth = geom::oriented_box(&polygon.rings[0]).2.y;
                // No sliver houses on the diagonal of an irregular block.
                if depth < 1.7 || polygon.area() < 22. {
                    return None;
                }
                let seed = map_environment::hash(b.id.0, wings.len() as u64);
                let rise = b.roof_height.min(depth * 0.42);
                let delta = (seed >> 60) as f64 * 0.12 - 0.9;
                wings.push(Building { polygon, height: b.height - b.roof_height + rise + delta, roof_height: rise, ..b.clone() });
            }
        }
    }
    (!wings.is_empty()).then_some(wings)
}

/// Brick flues with flared caps, set inside the hips. Sample the actual
/// roof at each flue to keep them seated on an irregular wing.
pub(super) fn chimneys(meshes: &mut Meshes, local: &Local, b: &Building, top: &impl Fn(P) -> f64) {
    if b.levels < 2 || b.polygon.area() < 65. {
        return;
    }
    let (o, u, half) = geom::oriented_box(&b.polygon.rings[0]);
    let v = u.perp();
    let count = (half.x / 7.).round().clamp(1., 5.) as usize;
    for i in 0..count {
        let seed = map_environment::hash(b.id.0, i as u64);
        if seed >> 61 == 0 {
            continue;
        }
        let x = ((2. * i as f64 + 0.6 + (seed % 9) as f64 * 0.1) / count as f64 - 1.) * half.x;
        let y = (half.y - 1.45).max(0.) * if seed & 16 == 0 { -1. } else { 1. };
        let centre = o + u * x + v * y;
        let corners = [u + v, v - u, -u - v, u - v];
        if !corners.iter().all(|&d| b.polygon.contains(centre + d * 0.61)) {
            continue;
        }
        let out = mesh(meshes, Material::Concrete);
        out.part(0);
        let base = top(centre);
        let h = 1.3 + (seed % 7) as f64 * 0.13;
        let section = |r: f64, z: f64| corners.map(|d| local.at(centre + d * r, base + z));
        let profile = [(0.31, -0.6), (0.31, h - 0.72), (0.51, h - 0.13), (0.51, h), (0.35, h)];
        for (pair, rgb) in profile.windows(2).zip([0xa56349, 0xb27558, 0x86432e, 0xcd967a]) {
            let a = section(pair[0].0, pair[0].1);
            let c = section(pair[1].0, pair[1].1);
            for j in 0..4 {
                let k = (j + 1) % 4;
                out.edge();
                out.face([a[j], a[k], c[k]], rgb);
                out.face([a[j], c[k], c[j]], rgb);
            }
        }
        let [a, b, c, d] = section(0.35, h);
        out.edge();
        out.face([a, b, c], 0x423735);
        out.face([a, c, d], 0x423735);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_preserves_the_courtyard_and_outer_footprint() {
        let mut b = super::super::tests::house(map_core::Roof::Hipped);
        let block = Shape::from(Polygon::rectangle([P::ZERO, P::new(54., 42.)]));
        let yard = Polygon::rectangle([P::new(13., 11.), P::new(41., 31.)]);
        let footprint = block.minus(&yard.into());
        b.polygon = footprint.0[0].clone();
        let pieces = wings(&b).unwrap();
        let total: f64 = pieces.iter().map(|w| w.polygon.area()).sum();
        assert!((total - footprint.area()).abs() < 0.1);
        let merged = Shape::union(pieces.into_iter().map(|w| w.polygon));
        assert!(footprint.minus(&merged).area() < 0.1 && merged.minus(&footprint).area() < 0.1);
    }
}
