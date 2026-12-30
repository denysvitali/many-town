# many.town Skate

A live Three.js street-skating game built directly on top of the streaming **many.town** 3D world — no static city cutouts or baked `.glb` slices.

- Streams real 3D tiles (Zürich, Lugano, Bissone, and any region on `many.town`) directly from `rolling.fsdmap` via `Explorer` (`crates/map-explorer`).
- Syncs a transparent `Three.js` scene 1:1 with `map-render`'s exact WGS84 camera pose and projection (`geo.js`).
- Queries live ground heights, downhill slopes, paved vs off-road surfaces, building wall collisions, line-of-sight occlusion, and street-following waypoints (`roadAhead`) directly from the streamed map tiles.

## Controls

Push with W or ↑, brake with S or ↓, and turn with A/D or ←/→. Hold and release Space to ollie. In the air, steer to spin or use J/K/L for a kickflip, shuvit or backflip. Hold Q for a manual or E/Shift to grind along a wall. R respawns. Esc opens and closes the pause menu. Touch controls use the same actions.

The game waits for a clear street before spawning. Every move sweeps the board against mapped building footprints and upright street objects, including during jumps and grinds. Street furniture uses approximate dimensions. Scenery without a building footprint or prop in the semantic tiles has no collision shape.

## Running locally

Build the site (which compiles `map-page` WebAssembly + copies `dist/skate/`) and serve `dist/`:

```bash
cargo run --locked -p site
python3 -m http.server -d dist 8080
# Open http://localhost:8080/skate/
```

Run the movement and coordinate tests:

```bash
node --test examples/skate/skate.test.mjs
```
