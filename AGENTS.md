# many.town

One open 3D map, merged from projects that already exist and brought by their authors' own agents.

- `PROMPT.md` — the product. It has to work alone, without a server or a tool of ours. Test every change with a fresh agent on a real project. Its JSON examples are a test.
- `crates/map-package` — our side of it: `rules.rs` (what is allowed), `check.rs`, `glb.rs`, `geo.rs`, `render.rs` (offline PNG previews for cities and models), and the program `many-town`. Keep it in step with the prompt. Packages are hostile: execute nothing, follow no links, ask no network. Every new way to break it gets a test. Few dependencies.
- `.github/workflows/world.yml` — the whole map from `towns/`: `many-town towns|unpack|check|extracts|plan` fetch, check, blend and plan, then fsdviz's `map-builder` (at the commit `map-page` pins) builds each region, lays them over fsdviz's published map (still the base for Ticino) and publishes the `maps` release, which `main.yml` then puts on the site. PRs run only the plan. A town names a `commit`, which a person reviewed, or, only for our own repositories (`towns.rs` enforces it), a `branch`: `follow.yml` looks every half hour and rebuilds the map when it moved. `crates/map-package` has `towns.rs` (discovery, safe unpacking), `blend.rs` (matching and choosing, order-independent, `decisions.toml` overrides it, and a region's bounds), `compile.rs` (regions, landmark catalogue, OSM overlays), `pbf.rs`.
- `crates/site` — writes the website to `dist/`: `cargo run -p site`. Its pages are in `pages/`. The prompt on it comes from `PROMPT.md`, never by hand.
- `crates/map-page` — the live map, which starts with "Explore" (the home page itself only shows `zurich.webp`, drawn beforehand). Quality and speed come first. In Rust around fsdviz's `map-explorer`, taken at a pinned commit. It reads `many.town/maps/`, a copy of our latest `maps` release that CI takes along with each deploy. When fsdviz changes its format, raise the commit.
- `docs/build.md` — what to build, in which order. `docs/design.md` — why.

All code is Rust, the visualizer above all. JavaScript only starts it: the loader in `index.html` and `decoder.js`. Crates follow fsdviz's workspace, whose map platform moves here in milestone 4.

Checks: `mise install`, then `mise exec -- cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked`. CI runs the same, lints `map-page` for wasm32 and publishes the site from `main`. For a change of the site look at the title, the text below it and the controls, wide and on a phone. Trials on other projects stay outside this checkout and are never published.

Never add Google, Bing, Apple or Yandex imagery or anything derived from it, NC or SA models, models or packages themselves (git can't forget them), or a package its author hasn't agreed to.
