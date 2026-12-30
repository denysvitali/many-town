# many.town Skate

A live Three.js street-skating game built directly on top of the streaming **many.town** 3D world — no static city cutouts or baked `.glb` slices.

- Streams real 3D tiles (Zürich, Lugano, Bissone, and any region on `many.town`) directly from `rolling.fsdmap` via `Explorer` (`crates/map-explorer`).
- Syncs a transparent `Three.js` scene 1:1 with `map-render`'s exact WGS84 camera pose and projection (`geo.js`).
- Queries live ground heights, downhill slopes, paved vs off-road surfaces, building wall collisions, line-of-sight occlusion, and street-following waypoints (`roadAhead`) directly from the streamed map tiles.

## Running locally

Build the site (which compiles `map-page` WebAssembly + copies `dist/skate/`) and serve `dist/`:

```bash
cargo run --locked -p site
python3 -m http.server -d dist 8080
# Open http://localhost:8080/skate/
```

Run the math unit tests:

```bash
node --test examples/skate/skate.test.mjs
```
