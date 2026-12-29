# Design

A proposal, as of 29 December 2026. Nothing here is built unless it says so. [maps.md](https://github.com/denysvitali/fsdviz/blob/main/docs/maps.md) describes what exists.

**In short**

1. **Paste a prompt, join the map.** People already build cities with agents. The same agent brings the work over: it knows the code, the frame and the sources, and can ask the author. [The prompt](#the-prompt) is the product.
2. **Blend features, not cities, and draw them all alike.** Finished models share no frame, height datum, format, IDs or licence. The agent takes them apart into buildings, facts and sources, the map picks the best of each, and [one renderer](#one-look-for-the-whole-world) gives them one look.
3. **Aim where incumbents can't follow:** a map to own, use offline, put into a game or a car, and correct, in which each object says how it is known. Photoreal global coverage and live traffic are out of reach.
4. **Clear licences from the start.** fsdviz has none yet, so nothing moves from there before it does.

## What people are building

Some 70 projects looked at, most only weeks old. They fall into five groups:

| Group | Examples | What a shared map can take |
| --- | --- | --- |
| Shared maps and directories | OpenCities, [True Scale Earth](https://truescale.earth), [OpenWorld](https://github.com/Open3DWorld/openworld-standard), [Living World](https://world.pja.fyi), [Open City Streets](https://github.com/rami-maalouf/open-city-streets) | Data and conventions in both directions |
| Open pipelines (MIT) | [TokyoRT](https://github.com/threert/TokyoRT), [Slop Zürich](https://github.com/colorfield/slop-zurich), [Slop Geneva](https://github.com/emmanpi/slop-geneva), [Ride Around SF](https://github.com/asadbekdev/ride-around-sf), [Bogotown](https://github.com/juliannunezbarrero/bogotown), [Knox3D](https://github.com/tomvonclef/knox3d) (CC0) | Source adapters, some models |
| Real places, closed or without a licence | Barcelona, Toronto, Addis Ababa, Austin, Murcia, Zaporizhzhia, Dartmouth, High Pass, Montpellier, Sofia, Ho Chi Minh City, Hamburg, Tokyo (Shibuya), Zermatt | Their public sources. Landmarks if the author agrees |
| Live layers | [OVNL](https://ovnl.app), Zürich HB on the SBB timetable | Nothing to store. They are users of the map |
| Not a real place | Auranthe, Endless Road, RealCityJapan, the Fuji race | Nothing |

What we found in them:

- **The same work again and again:** fetch OSM, guess heights, drape roads, cut tiles, invent façades. Zürich alone has at least four besides ours.
- **The good ones rest on national data:** swisstopo, PLATEAU, 3DBAG, IGN, USGS, city massing models. An adapter for a country helps every town in it. A model of a town helps that town.
- **Frames differ.** Barcelona and Tokyo use local equirectangular metres, Toronto a transverse Mercator, Murcia UTM. Moved as a rigid block, the far corners of Barcelona would be roughly 12 m off (an estimate). Heights count from different zeros, and Murcia's streets are flat.
- **Real and invented detail look alike** in most of them, and baked files have mostly lost their source IDs.
- **Few can be reused.** A public site or repository without a licence grants nothing.

### The three closest

| | OpenCities | True Scale Earth | fsdviz |
| --- | --- | --- | --- |
| Licence | MIT, data mostly ODbL | AGPL-3.0 with a mandatory author credit, data ODbL | **None** |
| Coverage | 323 places, none in Switzerland | Vancouver, about 60 km² | Parts of Switzerland and samples in five other countries |
| Contributors | 73 | Mostly its founder | Us |
| Form | JSON for each place, GLB landmarks | Data, and models as JavaScript | Binary tiles |
| World grid | z15/13/11, two cities on a test page | Each city by itself | z16/14/12 on the ellipsoid, in use |
| Kerbs, lanes, paint | Typical, not recorded | Streets measured | **Surveyed kerbs, paint detected in aerial photos** |
| Evidence | Sources for each place | Measured, mapped, estimated | Six levels for each feature |
| Runs in | Browser, npm, MCP | Browser | Browser and native, offline |

OpenCities is ahead in community, coverage and ease of use. We are ahead in streets, seams, provenance and offline use.

Both also invite agents, but to **build in their repository, in their form**. Nobody takes in a project that already exists. That is the gap. OpenCities' data is ODbL, so its places can be the first source here, with credit, and improvements can go back.

## What exists elsewhere

| | Strong | Closed to us because |
|---|---|---|
| Google 3D Tiles | Photoreal, 2,500+ cities | [No offline use, extraction or derived data](https://developers.google.com/maps/documentation/tile/policies). [Main terms](https://cloud.google.com/maps-platform/terms) exclude embedded vehicle systems. Not available to new EEA projects |
| HERE, TomTom | Lanes, freshness from fleets | Proprietary |
| Mapbox, Cesium | Tools and hosting | Paid, vehicles need a separate licence at Mapbox |
| [Overture](https://docs.overturemaps.org/) | 2.5 billion buildings, stable GERS IDs, monthly | **No lanes.** Few heights measured. A source, not a rival |
| OSM | Roads and names everywhere | At most 4 % of buildings have a height. A source, not a rival |
| [GlobalBuildingAtlas](https://github.com/zhu-xlab/GlobalBuildingAtlas) | 2.7 billion heights | Heights are non-commercial |
| [3D Model Repository](https://wiki.openstreetmap.org/wiki/3D_Model_Repository) | Landmarks tied to OSM | 134 uses. Hardly any renderer showed them |

Google's own community modelling ended in 2013 because automation scaled better. So people should do what automation can't: judge, correct, and model the few hundred buildings of a city that everyone knows.

**Gaps nobody fills:** open 3D streets with lanes and kerbs. Heights and roofs for commercial use. A landmark library that renderers actually show. Provenance and licence down to the object. 3D edits that can be reviewed and taken back.

### What "better" can mean

"Better than any paid or open solution" holds only for measurable claims. These are the ones worth making:

| Claim | Measure | Today |
| --- | --- | --- |
| Truest open streets | Kerb and paint error against survey and photo, share of lanes right | `map compare`, `map highways`. No published score |
| Works offline | Full detail through a tunnel, MB per km | [Measured](https://github.com/denysvitali/fsdviz/blob/main/docs/hosting.md#measured) |
| Honest | Share of features with source, date and evidence | In debug tiles, not in the public ones |
| Easy to correct | Time from a correction to the public tile | By us alone |
| Usable anywhere | Same place in a browser, Unreal, Unity and Blender | Ours only |

We should not claim more photoreal, more complete, more current, or safe to navigate by.

## Architecture

```mermaid
flowchart LR
  subgraph S[Sources]
    A[Open data adapters]
    O[OpenCities places]
    H[Projects, brought by their agents]
  end
  S --> C[(Claims<br/>value · evidence · date · licence)]
  C --> R[Resolve] --> B[map-builder]
  M[(Models<br/>GLB, own licence)] --> B
  B --> T[(Tiles<br/>snapshot)]
  T --> N[Car, replay, explorer]
  T --> X[3D Tiles + glTF] --> G[Unreal, Unity, Cesium, Blender]
  T --> Q[GeoParquet, lanes] --> K[Routing, simulation, research]
```

The meshes are build output. A better source or rule rebuilds them, and no contribution is lost in a bake.

### Claims

A claim says one thing about one feature:

```proto
message Claim {
  string feature = 1;     // our ID
  string property = 2;    // "height", "roof.shape", "lanes", "model", "gone"
  Value value = 3;
  Evidence evidence = 4;  // exists in map.proto
  string observed = 5;    // when it was true, not when it was entered
  uint32 source = 6;      // brings credit and licence
  string author = 7;
}
```

- **IDs.** An OSM ID changes when somebody splits a way, GERS doesn't cover building parts. So a feature gets an ID of ours, with a table to OSM, GERS and national registers. When an ID vanishes, match by overlap and list what stays ambiguous.
- **Resolving.** For each property: a reviewed correction, then the best evidence that still holds, then the newer one. A laser scan from 2018 loses against a demolition mapped in 2026. The rule is code, the same everywhere, and the losers stay visible in the inspector.
- **Owned by neighbourhood, not region.** Today the first region in the alphabet wins an overlap. With many authors that must become a decision for each feature.
- **What belongs in OSM goes to OSM,** by a person and under its rules for automated edits. We don't hoard corrections to streets and names.

### Models

glTF (GLB) beside today's OBJ. Each file has a small manifest: position in WGS84, height above the sea with its datum, heading, the features it replaces, author, licence, evidence, observed date. It is close to what `catalog.textproto` holds today.

Models stay separate objects, referred to by tiles. Only then can licences differ, a wrong one be withdrawn quickly, and a game leave them out. OpenCities' two steps, light and close-up, fit our z14 and z16.

### Licences

The part that can sink the project. Not legal advice: ask OSMF's Licensing Working Group about meshes with semantics before launch. No guideline mentions them.

| What | Proposed |
| --- | --- |
| Code | MIT or Apache-2.0, as in most of the projects to join |
| Tiles, semantics, claims mixed with OSM | ODbL 1.0, with the database offered for download |
| Claims from open surveys alone | A separate layer under their own terms, never mixed with OSM |
| Contributed models | CC0 or CC BY 4.0. Not SA or NC |
| Never | Google tiles and Street View, NC data, a game's assets, anything without a licence |

- Contributors keep their copyright and grant the licence for good. A record of who agreed to what comes with each change.
- Buildings themselves can be protected, for example in France and Italy. That needs a way to take down a model from day one, and no logos by default.
- **fsdviz needs sorting first.** It has no licence, and some of its landmarks derive from swisstopo's survey, which asks for credit.

### The prompt

[PROMPT.md](../PROMPT.md) is what somebody pastes into Claude Code, Codex or any other agent, inside their own project. It works alone: the agent understands the project, tests its frame, sorts out what is real and made for it, writes a package, checks it, asks the author and publishes.

**Uploading needs no server.** The package goes to a public repository of the author, and a pull request here adds its address and a commit to `towns/`. The check, the review, the consent and the history are then in one place, and the author's account vouches for them. A topic to search for would need a harvester, and nobody would see why a town is missing. Whole packages in the pull request would be simpler still, but every model would stay in the history of this repository for good: too large, and impossible to delete after a rights complaint.

**Why anyone would:** credit on every building, a pin on the globe that leads to their game, and `pull`, which gives the project what it lacks: true streets, terrain and the neighbouring town, in its own frame. Giving has to pay off the same day.

### Blending

Ten Manhattans become one, feature by feature:

- **Place.** Convert each model by itself, never the city as a block. Compare its footprint with the best outline: small offsets are corrected, larger ones go back to the agent.
- **Match** by ID, then by overlap. Split and merged buildings are the hard part.
- **Choose** by measured fit first (outline, height against scan or survey), then evidence, date and detail. Close calls go to people. What lost is kept as an alternative that can win later.
- **Ground and streets come from one compiler,** for the whole world. Projects contribute facts about them, not meshes. That removes the seams, the usual giveaway.
- **Stand** every model on that ground, whatever height its project had.
- **One look.** Models bring what a surface is, the renderer decides how it looks. See below.

### One look for the whole world

Projects bring shapes and meaning, never shaders, light or colour grading. A wall arrives as "brick, this red, built around 1900, four storeys, shops below", and one renderer draws it like every other brick wall. Better brick then improves every city the same day.

The tiles of fsdviz work like that already: 25 materials, 19 finishes, façades drawn from use, age and storeys. [map-render](https://github.com/denysvitali/fsdviz/blob/main/crates/map-render) draws them alike in a browser and natively, with the same sun, shadows, water, lamps and night, and needs no more than WebGL2 offers. It is the base for the shared renderer.

| Layer | Shared by all | May differ by place |
| --- | --- | --- |
| Materials | A versioned library, each with one meaning and real size | Colour, wear, local kinds added to the library: azulejos, red sandstone, tatami |
| Façades | One generator | Rules for a region and an age. Haussmann isn't Shibuya |
| Plants, lamps, signs, street furniture | One catalogue, one level of detail | The species and models of the country |
| Light, sky, weather, water, grading | One system | Sun and season of the place |
| Landmarks | Library materials | A texture of their own where the library can't say it, such as a mural: albedo only, no baked light, limited size |

**The same everywhere must not mean that everywhere is the same.** Consistent light, scale and materials make one world. Consistent houses would make every town the same one. What makes a place comes in as data and rules.

The importing agent does the translation: it maps the project's materials to the library, takes baked shadows out of textures, and renders the result beside the original at fixed cameras. What finds no match becomes a proposal for the library, not a private shader.

**Three ways to use it**

1. **The renderer itself**, in a page or a native program. The reference: previews and reviews show this picture.
2. **The material library for other engines**, first three.js, where most projects live, then Unreal and Unity. wgpu can't simply draw inside a three.js scene, so this is a port of the materials. Fixed test scenes compare each port with the reference.
3. **Plain glTF** with ordinary PBR materials and the library's names in the metadata. Works in anything, looks simpler.

A game may restyle the world: snow, neon, pixels. It does so on the material names, for the whole map, and nothing of it flows back.

**Missing in map-render:** textures from contributors, a library that grows without a new enum value and build, façade rules for more countries, the ports. It also only knows our tiles.

### Trust

Agents make uploads cheap, wrong ones too.

- **Uploads are data, never code.** Unpack and check them in isolation. No scripts, shaders or links to load.
- **Claims are checked, not believed.** "Measured" without a source that can be looked up becomes estimated. Whatever fails against an independent source waits for review.
- **Only a person can state authorship and licence.** The agent asks and doesn't guess. Known unusable sources are asked about by name.
- **The prompt asks for trust as well.** It changes nothing in the project, publishes only after a yes, never asks for keys and has a public history.
- **Merging by itself** is for new features and clear improvements that pass all checks. Replacing a person's work, famous landmarks and new authors' first uploads are looked at. Limits for each account, everything can be taken back, and there is a way to have a model removed.

Adapters for national data, rules and corrections come the same way, but reach further: they are code or change many places, so they are pull requests with pictures from fixed cameras.

### Getting it out

1. **Our tiles** for the car, the replay and the explorer. Unchanged.
2. **3D Tiles 1.1 with glTF** and feature IDs. Cesium's plugins load them in Unreal and Unity. Our [material library](#one-look-for-the-whole-world) comes later, for those who want the same look there.
3. **GeoParquet** for each region: roads, kerbs, lanes, paint, buildings with evidence.
4. **OpenDRIVE or Lanelet2** once somebody needs it.

Routing stays with Valhalla and OSM. We keep the way IDs, so a route finds its lanes. Trains, traffic and weather are layers on top and never enter the map.

### Coverage

| Tier | From | Where |
| --- | --- | --- |
| 0 | Copernicus terrain, Overture outlines | World, coarse, only if it proves cheap |
| 1 | OSM streets with inferred widths and heights | Wherever somebody asks for it |
| 2 | Survey, laser scan, aerial photo | Switzerland, then the Netherlands, France, Japan, parts of the US |
| 3 | Landmarks and corrections by people | Where they live |

A tier is shown on the map, so tier 1 never passes for tier 2.

### Publishing

**GitHub Releases first.** They are free, keep each file by its hash, and files can really be deleted. fsdviz already publishes its map there as packs that are read by byte range. The limits: 2 GiB for a file, 1,000 files for a release, and **no CORS headers, so a web page can't read them directly**. Native programs, games and downloads can.

For now the site carries a copy of the whole map, which GitHub Pages allows up to 1 GB. Beyond that there are two ways out, both for the same packs: fsdviz's small Cloudflare Worker, which adds the headers, or a copy on R2. Start with the Worker. Move to R2 when its free quota or the 1,000 files run out. Nothing but an address changes.

### Cost

By [our own sizes](https://github.com/denysvitali/fsdviz/blob/main/docs/maps.md#scale), good to about a third:

| | Storage | R2 at $0.0185 per GB-month |
| --- | --- | --- |
| Switzerland | 22 GB | $0.40 |
| Europe | 1.5–2 TB | $28–37 |

Downloads are free there and a billion reads cost some $360. Computing is dearer: at 16 to 60 s for a unit on 4 cores, Switzerland's 9,800 take 2 to 7 days on one such machine. Review by people is dearest of all. That limits growth, not storage.

## What is missing here

| Have | Missing |
| --- | --- |
| Tiles by hash, immutable snapshots, packs, byte ranges | More than one publisher |
| Units that build alone and fit their neighbours | Claims, matching and choosing by feature |
| Evidence and source in debug tiles | Evidence, source and date in an export |
| Landmarks matched by OSM ID and size | GLB, separate objects, lasting IDs |
| Swiss survey, scan and photo adapters | An adapter interface for others. Rules for more countries |
| One renderer for browser and native, light and materials included | Contributed textures, an open material library, ports |
| The compiler | Import by prompt. Any export another engine can read |
| Checks for seams, headroom and paint | Published accuracy |

## Order of work

See [build.md](build.md). The riskiest step, blending two projects of one place, comes before any service.

**Stop or change course** if agents can't pass on the prompt alone, if the blended street looks like a patchwork, or if authors see no use in what they get back.

### Guardrails that stay

The replay and the car come first: any step has to make them better or leave them alone. Drive recordings never feed the map. Lanes seen by many cars would be the strongest source of all, but would need consent, aggregation and a separate decision.

## How this was checked

Read in the source: OpenCities' plan, vision and Chicago data, True Scale Earth's guides and licences, the OpenWorld text. Other projects were read through their sites and repositories, without running their pipelines. No browser with a graphics card was at hand, so nothing here judges how they look. Platform prices and terms come from their public pages on the same day and need a second reading before a contract depends on them.
