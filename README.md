# many.town

*Many towns. One Earth.*

The goal is one 3D copy of the real world that games, simulations and any other software may use freely. Many people already rebuild their town in 3D with AI agents, each in a world of its own. [many.town](https://many.town) merges them into one open map.

**[The prompt](PROMPT.md)** is how a town joins: paste it into your agent, inside your project. It makes a package of what is real and yours, checks it, asks you, publishes it in your own repository and opens a pull request here.

**State:** Zürich and Southern Ticino are [built here](docs/maps.md) from open geodata and the packages in `towns/`, and [the site](https://many.town) shows them. [What comes next](docs/build.md).

`cargo run -- check map-package` checks a package from our side. `cargo run -- render map-package render` renders city and per-object PNG previews (or pass a single `.glb`). `cargo test` tests both. `cargo run -p site` writes the site to `dist/`.

Code: [MIT](LICENSE), but not the files in `assets/landscape/`: the Swiss border there is swissBOUNDARIES3D © swisstopo, the scans are [CC0](docs/maps.md#how-it-is-drawn), and `facades.webp` and `shops.webp` were made with OpenAI image generation. Map data: [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). Models: CC0 or CC BY 4.0, as their authors choose.
