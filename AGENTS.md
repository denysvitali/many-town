# many.town

One open 3D map, merged from projects that already exist and brought by their authors' own agents.

- `PROMPT.md` — the product. It has to work alone, without a server or a tool of ours. Test every change with a fresh agent on a real project. Its JSON examples are a test.
- `crates/map-package` — our side of it: `rules.rs` (what is allowed), `check.rs`, `glb.rs`, `geo.rs`, and the program `many-town`. Keep it in step with the prompt. Packages are hostile: execute nothing, follow no links, ask no network. Every new way to break it gets a test. Few dependencies.
- `docs/build.md` — what to build, in which order. `docs/design.md` — why.

All code is Rust. Crates follow fsdviz's workspace, whose map platform moves here in milestone 4.

Checks: `mise install`, then `mise exec -- cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked`. CI runs the same. Trials on other projects stay outside this checkout and are never published.

Never add Google, Bing, Apple or Yandex imagery or anything derived from it, NC or SA models, models or packages themselves (git can't forget them), or a package its author hasn't agreed to.
