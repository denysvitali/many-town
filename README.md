# many.town

*Many towns. One Earth.*

Many people rebuild their town in 3D with AI agents, each in a world of its own. [many.town](https://many.town) merges them into one open 3D map.

**[The prompt](PROMPT.md)** is how a town joins: paste it into your agent, inside your project. It makes a package of what is real and yours, checks it, asks you, and publishes it in your own repository under the topic `many-town`.

**State:** the prompt comes first. Merging the packages into one map is [designed](docs/design.md), not built.

`node bin/many-town.mjs check map-package` checks a package from our side. `npm test` tests that check.

Code: [MIT](LICENSE). Map data: [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). Models: CC0 or CC BY 4.0, as their authors choose.
