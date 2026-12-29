# many.town

*Many towns. One Earth.*

The goal is one 3D copy of the real world that games, simulations and any other software may use freely. Many people already rebuild their town in 3D with AI agents, each in a world of its own. [many.town](https://many.town) merges them into one open map.

**[The prompt](PROMPT.md)** is how a town joins: paste it into your agent, inside your project. It makes a package of what is real and yours, checks it, asks you, publishes it in your own repository and opens a pull request here.

**State:** the prompt comes first. [The site](https://many.town) explains it and shows the base map. Merging the packages into it is [designed](docs/design.md), not built.

`cargo run -- check map-package` checks a package from our side. `cargo run -- render map-package render` renders city and per-object PNG previews (or pass a single `.glb`). `cargo test` tests both. `cargo run -p site` writes the site to `dist/`.

Code: [MIT](LICENSE). Map data: [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). Models: CC0 or CC BY 4.0, as their authors choose.
