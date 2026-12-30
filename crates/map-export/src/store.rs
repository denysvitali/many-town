//! Reads channels, snapshots, shard indices and tiles from any `map_runtime::MapSource`.
use map_format::object::MAX_SIZE;
use map_format::proto::{Channel, RenderTile, SemanticTile, Snapshot, Source, TileEntry, TileIndex};
use map_format::{geo, Message, TileId, FORMAT, SHARD, UNIT};
use map_runtime::{Config, Depot, Fetched, Folder, MapSource};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

/// The published map. Only web pages need the Worker in front of it.
pub const DEFAULT_URL: &str = "https://github.com/denysvitali/many-town/releases/download/maps/rolling.fsdmap";

/// Axis-aligned WGS84 bounding box in degrees.
#[derive(Clone, Copy, Debug)]
pub struct Bbox {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl Bbox {
    /// Square box of half-side `radius_m` metres around `(lat, lon)` in degrees.
    pub fn around(lat: f64, lon: f64, radius_m: f64) -> Result<Self, String> {
        if !lat.is_finite() || !lon.is_finite() || !radius_m.is_finite() {
            return Err("coordinates and radius must be finite".into());
        }
        if lat.abs() >= 85.0 || lon.abs() > 180.0 {
            return Err(format!("invalid coordinates ({lat}, {lon})"));
        }
        if radius_m <= 0.0 || radius_m > 50_000.0 {
            return Err(format!("radius must be between 0 and 50000 m, got {radius_m}"));
        }
        let dlat = radius_m / 111_320.0;
        let dlon = radius_m / (111_320.0 * lat.to_radians().cos().max(0.05));
        Ok(Self { south: lat - dlat, west: lon - dlon, north: lat + dlat, east: lon + dlon })
    }

    pub fn from_swne(south: f64, west: f64, north: f64, east: f64) -> Result<Self, String> {
        if ![south, west, north, east].iter().all(|v| v.is_finite()) {
            return Err("bbox values must be finite".into());
        }
        if south >= north || west >= east || south.abs() >= 85.0 || north.abs() >= 85.0 || west < -180.0 || east > 180.0
        {
            return Err(format!("invalid bbox [{south}, {west}, {north}, {east}]"));
        }
        Ok(Self { south, west, north, east })
    }

    pub fn centre(&self) -> (f64, f64) {
        ((self.south + self.north) * 0.5, (self.west + self.east) * 0.5)
    }

    /// All tile IDs at zoom `z` intersecting this bounding box.
    pub fn tiles(&self, z: u8) -> Vec<TileId> {
        let [x0, y0] = geo::mercator(self.north.to_radians(), self.west.to_radians(), z);
        let [x1, y1] = geo::mercator(self.south.to_radians(), self.east.to_radians(), z);
        let max = (1u32 << z) - 1;
        let xa = (x0.floor().max(0.0) as u32).min(max);
        let xb = (x1.floor().max(0.0) as u32).min(max);
        let ya = (y0.floor().max(0.0) as u32).min(max);
        let yb = (y1.floor().max(0.0) as u32).min(max);
        let mut out = Vec::new();
        for y in ya..=yb {
            for x in xa..=xb {
                out.push(TileId { z, x, y });
            }
        }
        out
    }
}

/// Where to read map tiles from.
#[derive(Clone, Debug)]
pub enum StoreSpec {
    Folder(PathBuf),
    Remote { url: String, cache: Option<PathBuf> },
}

/// Synchronous wrapper around any [`MapSource`].
pub struct Store {
    source: Box<dyn MapSource>,
    next_id: u64,
    _depot: Option<Depot>,
}

impl Store {
    pub fn open(spec: &StoreSpec) -> Result<Self, String> {
        match spec {
            StoreSpec::Folder(path) => {
                if !path.is_dir() {
                    return Err(format!("map store folder does not exist: {}", path.display()));
                }
                Ok(Self { source: Box::new(Folder::new(path)), next_id: 1, _depot: None })
            }
            StoreSpec::Remote { url, cache } => {
                let depot = Depot::open(Config {
                    folder: None,
                    cache: cache.clone(),
                    url: Some(url.clone()),
                    ..Config::default()
                })?;
                let counter = depot.source();
                Ok(Self { source: Box::new(counter), next_id: 1, _depot: Some(depot) })
            }
        }
    }

    pub fn from_source(source: Box<dyn MapSource>) -> Self {
        Self { source, next_id: 1, _depot: None }
    }

    fn fetch(&mut self, path: &str, max: u32) -> Result<Option<Vec<u8>>, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.source.start(id, path, max);
        let mut done = Vec::new();
        loop {
            self.source.poll(&mut done);
            if let Some((_, result)) = done.pop() {
                return match result {
                    Fetched::Bytes(bytes) => Ok(Some(bytes)),
                    Fetched::Missing => Ok(None),
                    Fetched::Failed => Err(format!("failed to fetch {path}")),
                };
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Loads the active snapshot for `channel` (e.g. `"rolling"`).
    pub fn snapshot(&mut self, channel: &str) -> Result<(String, Snapshot), String> {
        let ch_path = format!("channels/{channel}.pb");
        let ch_bytes = self
            .fetch(&ch_path, 64 << 10)?
            .ok_or_else(|| format!("channel '{channel}' not found in store ({ch_path})"))?;
        let ch = Channel::decode(ch_bytes.as_slice()).map_err(|e| format!("bad channel {ch_path}: {e}"))?;
        let snap_path = format!("snapshots/{}.pb", ch.snapshot);
        let snap_bytes = self
            .fetch(&snap_path, MAX_SIZE)?
            .ok_or_else(|| format!("snapshot '{}' not found ({snap_path})", ch.snapshot))?;
        let snap = Snapshot::decode(snap_bytes.as_slice()).map_err(|e| format!("bad snapshot {snap_path}: {e}"))?;
        if snap.format != FORMAT {
            return Err(format!("unsupported map format {} (expected {FORMAT})", snap.format));
        }
        Ok((ch.snapshot, snap))
    }

    /// Loads all shard `TileEntry` records intersecting `bbox`.
    pub fn entries_in(&mut self, snapshot: &Snapshot, bbox: &Bbox) -> Result<BTreeMap<TileId, TileEntry>, String> {
        let wanted_shards: BTreeSet<(u32, u32)> = bbox.tiles(SHARD).into_iter().map(|t| (t.x, t.y)).collect();
        let mut out = BTreeMap::new();
        for shard in &snapshot.shards {
            if !wanted_shards.contains(&(shard.x, shard.y)) {
                continue;
            }
            let Some(obj) = &shard.index else { continue };
            let Some(bytes) = self.fetch(&obj.path(), obj.size.max(1))? else { continue };
            let index: TileIndex = obj.open(&bytes).map_err(|e| format!("shard {}/{}: {e}", shard.x, shard.y))?;
            for entry in index.tiles {
                let Some(id) = TileId::new(entry.z as u8, entry.x, entry.y) else { continue };
                out.insert(id, entry);
            }
        }
        Ok(out)
    }

    pub fn render_tile(&mut self, entry: &TileEntry) -> Result<Option<RenderTile>, String> {
        let Some(obj) = &entry.render else { return Ok(None) };
        let Some(bytes) = self.fetch(&obj.path(), obj.size.max(1))? else { return Ok(None) };
        let tile: RenderTile =
            obj.open(&bytes).map_err(|e| format!("render tile {}/{}/{}: {e}", entry.z, entry.x, entry.y))?;
        Ok(Some(tile))
    }

    pub fn semantic_tile(&mut self, entry: &TileEntry) -> Result<Option<SemanticTile>, String> {
        let Some(obj) = &entry.semantic else { return Ok(None) };
        let Some(bytes) = self.fetch(&obj.path(), obj.size.max(1))? else { return Ok(None) };
        let tile: SemanticTile =
            obj.open(&bytes).map_err(|e| format!("semantic tile {}/{}/{}: {e}", entry.z, entry.x, entry.y))?;
        Ok(Some(tile))
    }
}

/// Collects the `Source` credits for the regions covering `bbox` (or all sources if no region matches).
pub fn credits_for(snapshot: &Snapshot, bbox: &Bbox) -> Vec<Source> {
    let units: BTreeSet<(u32, u32)> = bbox.tiles(UNIT).into_iter().map(|t| (t.x, t.y)).collect();
    let mut indices = BTreeSet::new();
    for region in &snapshot.regions {
        let hits = region.units.chunks_exact(2).any(|xy| units.contains(&(xy[0], xy[1])));
        if hits {
            indices.extend(region.sources.iter().copied());
        }
    }
    if indices.is_empty() {
        return snapshot.sources.clone();
    }
    indices.into_iter().filter_map(|i| snapshot.sources.get(i as usize).cloned()).collect()
}
