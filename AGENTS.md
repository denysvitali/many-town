# many.town

One open 3D map, merged from projects that already exist and brought by their authors' own agents.

- `PROMPT.md` — the product. It has to work alone, without a server or a tool of ours. Test every change with a fresh agent on a real project. Its JSON examples are a test.
- `src/` — our side of the check: `rules.mjs` (what is allowed), `check.mjs`, `glb.mjs`, `geo.mjs`. Keep it in step with the prompt. Packages are hostile: execute nothing, follow no links, ask no network. No dependencies.
- `docs/build.md` — what to build, in which order. `docs/design.md` — why.

Checks: `mise install`, then `mise exec -- npm test`. CI runs the same. Trials on other projects stay outside this checkout and are never published.

Never add Google, Bing, Apple or Yandex imagery or anything derived from it, NC or SA models, or a package its author hasn't agreed to.
