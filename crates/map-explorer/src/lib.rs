//! Walking, driving and flying through the map: "FSDViz — Explore Map" in a
//! browser, with the `inspector` feature the Map Inspector, and `map-shot`
//! without a window. Drawing is map-render's, loading map-runtime's.
pub mod camera;
#[cfg(feature = "inspector")]
pub mod inspect;
pub mod piece;
pub mod pictures;
pub mod place;
pub mod roads;
pub mod scene;
pub mod town;
#[cfg(target_arch = "wasm32")]
mod web;

/// What a store shows by default.
pub const CHANNEL: &str = "rolling";

/// Keep the viewer and map-shot on the same tile limits. The runtime reserves
/// up to half the CPU budget for one decode (111 MiB at Piazza San Marco).
pub fn tile_budget(low: bool) -> map_runtime::Budget {
    map_runtime::Budget { cpu: 256 << 20, gpu: if low { 160 } else { 320 } << 20, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_format::object::seal;
    use map_format::proto::{Object, Shard, Snapshot, TileEntry, TileIndex};
    use map_runtime::{fixture, Decoder, Map, Memory, Select, Tile, View};

    #[test]
    fn san_marco_detail_survives_indexing_on_low_quality() {
        // Published tile sizes suffice to test admission without shipping the meshes.
        let entry = |z, x, y, size, raw| TileEntry {
            z, x, y, render: Some(Object { sha256: vec![z as u8; 32], size, raw }), ..Default::default()
        };
        let (index, bytes) = seal(&TileIndex { tiles: vec![
            entry(14, 8753, 5865, 1_989_012, 14_304_585),
            entry(16, 35014, 23462, 1_306_894, 10_029_888),
        ] });
        let mut files = Memory::default();
        files.files.insert(index.path(), bytes);
        let shard = Shard { x: 547, y: 366, index: Some(index) };
        fixture::publish(&mut files, &Snapshot { format: map_format::FORMAT, shards: vec![shard], ..Default::default() });
        let mut map = Map::<Tile>::new(Box::new(files), Select::Channel(CHANNEL.into()), tile_budget(true), Decoder::inline(1e9));
        let (place, drop) = place::Place::parse("#45.4341662,12.3393232,3.6,334.6,7.9").unwrap();
        let camera = camera::Camera::new(&place, drop);
        let view = View::new(camera.eye(), camera.direction());
        for frame in 0..10 {
            map.update(&view, f64::from(frame));
            if map.stats().known > 0 { break; }
        }
        assert!(map.stats().known > 0);
        for z in [14, 16] {
            assert!(map.awaits(camera.lat, camera.lon, z), "dropped z{z}");
        }
    }
}
