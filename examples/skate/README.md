# Limmat Line — Three.js Skate Demo on `many.town`

A small downhill street-skating & trick-combo demo built directly on [many.town](https://many.town) exports (`many-town-export`) and [`sdk/three/materials.js`](../../sdk/three/materials.js). Zero build step, zero npm install.

**[Play it live on many.town/skate/](https://many.town/skate/)**

## Run locally

1. Export an area from `many.town` (for example Grossmünster → Limmatquai in Zürich — real downhill slope from the church terrace down to the Limmat river):

   ```sh
   cargo run --release -p map-export --bin many-town-export -- glb \
     --lat 47.3701 --lon 8.5441 --radius 180 \
     --url https://many.town/maps/ \
     --elevation ground \
     --out examples/skate/map
   ```

2. Serve the repository root over HTTP:

   ```sh
   python3 -m http.server 8000
   ```

3. Open **http://localhost:8000/examples/skate/** and hit **Drop In**!

## Skate any other town on `many.town`

Export any covered place (e.g. Lugano waterfront `--lat 46.0039 --lon 8.9535 --radius 180`) into `examples/skate/map-lugano` and open `http://localhost:8000/examples/skate/?map=./map-lugano`.

## Controls

| Key | Action |
| --- | --- |
| `W` / `↑` | Push / accelerate |
| `A` / `D` or `←` / `→` | Carve (ground), Spin 180°/360° (air), Balance (grind/manual) |
| `Space` (hold & release) | Crouch & Ollie |
| `J` / `1` (air) | Kickflip |
| `K` / `2` (air) | 360 Shuvit |
| `L` / `3` (air) | Backflip |
| `E` / `Shift` | Snap to nearby kerb for a 50-50 Grind |
| `S` / `↓` | Brake, or hold on landing for a Manual |
| `T` | Toggle Day / Sunset / Night (`map-render` lighting presets) |
| `M` | Mute / unmute procedural Web Audio |
| `R` | Respawn at the top of the hill |
