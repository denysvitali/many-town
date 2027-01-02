# Map platform

A compiler in Rust turns open geodata into tiles that every viewer can load. 

```mermaid
flowchart LR
  P[providers] --> I[map-ingest] --> R[map-roads]
  R --> M[map-markings] --> B[map-builder]
  R --> E[map-environment] --> B
  M -- detected paint --> E
  L[packages] --> B
  B --> S[(objects + snapshot)]
  S --> T[map-runtime] --> D[map-render] --> X[Explore, Inspector, native]
  D --> C[replay, car pane]
  S -- semantics --> C
```

## Design

- **One renderer for everything.** The replay, the car and the explorer draw a tile's *render* object, triangles ready to upload, with [map-render](../crates/map-render). The replay and the car also read its *semantic* object, which says what is where, to match the drive to the map and to let what the car sees overrule it: the map gives way wherever live observations disagree. A third, *debug*, has provenance and is only fetched by the inspector.
- **Format**: [map.proto](../proto/fsdviz/map/v1/map.proto), Protocol Buffers in Zstandard frames, named by their SHA-256. A new snapshot shares every object that didn't change.
- **Unit of work**: one z14 tile with 250 m around it. Nothing farther away may influence it, so a tile is the same whichever region it was built with. Whatever a decision rests on has to be known in full to both units at an edge, and lengths must be true metres: a frame's differ between rows of tiles ([`Frame::metre`](../crates/map-core/src/frame.rs)). `cargo run --release -p map-roads --example seam REGION.toml CACHE` compares neighbours along their edge.
- **Placement**: tiles hang on their four corners on the WGS84 ellipsoid ([geo.rs](../crates/map-format/src/geo.rs)). Neighbours share corners, so there is no seam and no drift over any distance.
- **Ground**: heights on a global z22 grid. All that lies on the ground is cut along its triangles ([ground.rs](../crates/map-core/src/ground.rs)), so surfaces meet without cracks.
- **Cuts**: one height per node, some 7 m apart, can't hold two levels side by side. A road with a step beside it (a ramp, a terrace, a road under a wall) lies on a sheet of its own on the same nodes, and leaves a hole in the ground ([grade.rs](../crates/map-roads/src/grade.rs)). The builder puts walls between the two. Ask `Ground::floor` where one stands and `Ground::at` for the ground beside.
- **Tunnels**: whatever OpenStreetMap calls one (`tunnel`, `covered` below ground, `location=underground`) has a roof from mouth to mouth, unless `cutting` says open. A negative `layer` alone doesn't make one: it is often on the open road below a bridge. [`Bore`](../crates/map-core/src/world.rs) alone knows the room in a tunnel and what lies on it, for the roads as for the builder. Where the depth it asks for has no room, the ceiling comes down and then the roof shows above the ground. [headroom.rs](../crates/map-builder/src/headroom.rs) looks along every road of a finished tile for ground on it, missing roofs and walls in its way.
- **Dependencies**: `viewer/` keeps its own lockfile and may use `map-format`, `map-runtime` and `map-render`. The compiler's libraries can't reach the car.
- **Evidence**: every feature says whether it was surveyed, detected, mapped, inferred or made up. Don't show an inferred one as measured.

## Full municipal coverage

The [Italian regions](../regions/it/) for Firenze, Genova, Milano, Roma, Trieste and Venezia use `publish = true` and `full_coverage = true`. They include pedestrian islands, canals and other tiles without motor roads. Each job takes a spatial partition before reading OpenStreetMap. The usual road filter and motorway corridor checks still apply to other regions.

The columns come from [ISTAT municipal boundaries, 1 January 2026](https://www.istat.it/storage/cartografia/confini_amministrativi/non_generalizzati/2026/Limiti01012026.zip). Select the comune by `PRO_COM_T` in the detailed municipal layer, transform from EPSG:32632 to EPSG:3857 and keep every z14 tile intersecting the polygon, including detached parts. Group consecutive rows as `[x, first_y, last_y]`. This also covers some land outside each boundary. The planner matches landmarks against these exact tiles.

A tile keeps real-world scale. Building outlines, heights, levels and roof tags depend on OpenStreetMap coverage. Missing details are inferred. The [landmark package](https://github.com/denysvitali/many-town-it) adds individual architectural models.

## Build a region

```sh
map() { mise exec -- cargo run --release -p map-builder -- "$@"; }
map fetch ch-lugano      # regions/ch/lugano.toml. Downloads and pins the sources
map build ch-lugano      # offline from here
map validate             # reads back every object
map inspect 16/34397/23314
```

Sources, earlier work and the store go to `~/.cache/fsdviz-maps`, or `FSDVIZ_MAP_CACHE`. Never keep them in the checkout. `map fixture` builds a made-up town without any download. A build redoes a unit when its sources or the compiler changed.

A region’s `regions/<id>/lock.json` pins the SWISSIMAGE and swissSURFACE3D sheets returned by [STAC](https://docs.geo.admin.ch/download-data/stac-api/overview.html). A runner that discarded the large photos can download the same files and verify their hashes without querying the catalogue again. Remove the lock to request newer flights.

If STAC is unavailable, the builder reads the federal [sheet grids](https://docs.geo.admin.ch/access-data/identify-features.html) for the same bounds. It checks each published file’s SHA-256 before cutting out road photos or extracting heights. [Newer LiDAR flights](https://www.swisstopo.admin.ch/en/height-model-swisssurface3d) may only offer COPC, so for those squares it looks for the original survey’s LAS archive. The lock records the edition actually used.

Configured road surveys and aerial photos are required. A failed fetch stops publication and leaves the last snapshot online. For Swiss roads, swissBOUNDARIES3D identifies the municipalities around each unit. The importer reads the land cover layer from their [official survey archives](https://data.geo.admin.ch/ch.swisstopo-vd.amtliche-vermessung/meta.txt) with HTTP range requests and checks both files against the ZIP directory. Each region keeps only the nearby land cover polygons in its offline cache.

OpenStreetMap supplies the road graph and lane tags. Surveyed polygons locate the kerbs, including the full curve at a junction. A wide street alone cannot add a lane. For a Swiss bus lane continuing into the middle of a street, the compiler checks the adjoining way, consistent kerb widths and both dividers in the aerial photo. On Swiss roads with bus or cycle lanes and on mapped cycle paths, it checks high-resolution imagery for yellow BUS and bicycle stencils. On a cycle lane without a bus tag, BUS requires a bicycle immediately behind it. A mapped asphalt cycle track retains its own surveyed kerbs and can carry a measured centre stripe. The compiler checks the area around bicycle and BUS symbols for lane boundaries and arrows where the road widens. At crossings it traces painted islands and rows of give-way triangles before looking for arrows and stop lines.

The land cover is drawn as seen from above, so it also has the sidewalks and islands on bridges, without a level. [overhead.rs](../crates/map-roads/src/surfaces/overhead.rs) keeps them off the road below. A kerb across all lanes of a motorway or trunk road blocks publication, like missing asphalt.

The survey sets the height and stone edge of traffic islands. Their interiors get paving unless a mapped planting bed overlaps them or [aerial samples](../crates/map-environment/src/land.rs) show a long, straight strip of green between two grey carriageways. The samples extend beyond both kerbs to reject overhanging tree canopies.

Where a region names a laser survey under `scan`, [scan.rs](../crates/map-ingest/src/scan.rs) keeps a half-metre raster of each square kilometre and finds the crowns in it. Along the Lugano waterfront four in five of the hand-checked pilot's trees have one within 2.5 m, with a median height error of 0.4 m. What a scan covers gets no guessed trees. A tree that is green in winter with a wide, shallow crown on a bare trunk becomes an umbrella pine (`umbrella` in [plants.rs](../crates/map-environment/src/plants.rs)), some 250 of 42,000 around Lugano. That goes by shape alone: no mapped species confirms it there. Such a copy is a conifer with `Instances.crown`, so older viewers still show a tree.

The same pass over [swissSURFACE3D](https://www.swisstopo.admin.ch/en/height-model-swisssurface3d) records the highest building return (class 6) above the local ground in each cell. [roofs.rs](../crates/map-ingest/src/scan/roofs.rs) fits flat, gabled and hipped roofs to existing outlines using the same oriented rectangle as the mesh builder. It requires returns over at least three quarters of the interior and rejects incomplete sheets, clipped heights and poor fits. `regions/<id>/roofs.tsv` locks the fit by footprint ID. Mapped heights and roof tags take precedence. The compiler discards a fit after splitting a building into parts or if the height disagrees with the known number of storeys. No point clouds ship to clients.

The builder sets tidal canals, lagoons, harbours and basins at mean sea level. In the Italian lagoon it also treats canals without tide tags within 160 m of a mapped tidal canal as tidal. This keeps the surface level when the terrain samples include tall quays and roofs.

Near these canals, the builder favours traditional plaster façades, pitched tile roofs and paved *fondamente* where map details are missing. [Roof sections and chimney pots](../crates/map-builder/src/solid/rooftops.rs) only affect the rendered buildings. [Pedestrian arches](../crates/map-builder/src/tiles/canals.rs) join mapped stairs and landings across water. The arch profiles and moored launches are estimates.

[map-environment](../crates/map-environment/src/lib.rs) furnishes streets using these rules.

| What | Where |
| --- | --- |
| Quay with a railing | paving within 8 m of water at least 0.8 m below. Open at piers, slipways and steps, and where a fence is mapped |
| Railing or crash barrier | on retaining walls below a walkway, and where the terrain drops 1.3 m within 3 m of a street |
| Tables | cafes and the like tagged `outdoor_seating`, at the wall towards paving, with 1.5 m to walk past. Mapped seating areas |
| Contact wires | above trams, and ways with `trolley_wire`. Spans about every 27 m, to walls or else masts |
| Lamps | mapped ones. Elsewhere on wires between houses, on walls, on masts at the kerb or as lanterns. A street with mapped lamps gets no others within 50 m of them. Lamps of a park or square only count up to 18 m. On a bridge at the railing of its deck, never within reach of a lane, below the ceiling of tunnels from about 70 m that have ground above them |
| Grates, drains, covers | trunks in paving, kerbs and lanes. Always made up |
| Bollards | mapped, at the mouth of pedestrian streets, and along squares without parking or trams |

What a rule derives from mapped things is `INFERRED`, what is merely plausible `PROCEDURAL`: the car leaves that out. To see it from above run `cargo run --release -p map-environment --example environment`.

To add a region write its TOML file and check each provider's coverage and licence. City names and coordinates don't belong in code.

## Motorway coverage

The transit regions follow motorway mainlines, common stretches such as
`A1;A4`, and connected motorway and trunk ramps. Each region lists inclusive
z14 columns `[x, first_y, last_y]` so it can cross the country without
importing the entire rectangle. Both the route audit and the importer trace
segments between nodes, including tiles crossed by a long tunnel or bridge.
The importer splits the corridor into local groups **before** extracting OSM.
For a local build pick a part, for example `map fetch ch-transit@1/48`
followed by `map build ch-transit@1/48` and `map validate`.

| Region | Extract | Route numbers for the audit |
| --- | --- | --- |
| `ch-transit` | Switzerland | A1 A2 A4 A14 |
| `at-transit` | Austria | A1 A2 A9 A10 A11 A13 A14 |
| `si-transit` | Slovenia | A1 A2 A3 A4 A5 |
| `it-transit-nw` | Nord-Ovest | A1 A4 A9 A21 A21racc A58 |
| `it-transit-ne` | Nord-Est | A1 A1var A4 A21 A21dir A22 A23 |
| `it-transit-centre` | Centro | A1 A1dir A1var |
| `it-transit-south` | Sud | A1 A2 A2dir A2dirNA A2dirRC |

The four Italian corridors use [regional extracts](https://download.geofabrik.de/europe/italy.html),
which overlap at their borders. They fetch regional orthophotos within
96 m of toll stops and candidate canopies in Lombardy, South Tyrol, Lazio
and Campania. The rest of the route uses OSM and terrain. Keep the same
photo providers on both sides of an extract boundary. The optional
`plaza_photo_bbox` limits photo requests to plaza centres in
`[west, south, east, north]` in degrees. Supply a single box for all
providers or one per named provider as in [northeast Italy](../regions/it/transit-ne.toml).
Where boxes overlap, `photo` order determines priority. Omit
`plaza_photo_bbox` to include ordinary roads as well.

Check the columns against the pinned country extract after updating its
URL and checksum. Add `--emit` to print replacement columns for review.

```sh
mise exec -- uv run scripts/maps-highways.py regions/ch/transit.toml \
  ~/.cache/fsdviz-maps/osm/switzerland-261226.osm.pbf A1 A2 A4 A14
```

The audit follows matching OSM way numbers, road route relations and
connecting ramps. It treats `A 1` and `A1` alike and keeps named variants
such as `A1var` separate. A shared way counts once in the combined total.
National route prefixes distinguish numbers reused across a border.
An unnumbered motorway gap inherits a number only if there is a unique
directed continuation with that number at both ends. Check forks, missing
route tags and extract boundaries separately.

Run `map highways` on fetched regions to check the road geometry offline.
It accepts the same region names and parts as `map build`. Pass adjacent
parts together to check the joins between them.

```sh
map highways ch-transit@8/48 ch-transit@9/48 --jobs 2
map highways it-a9-grandate it-a1-milano-sud it-a58-paullo at-bosruck si-hrusica
map highways it-a22-brennero it-a1-roma-sud it-a1-napoli-nord
map highways it-a21-cremona it-a21-manerbio
```

This compiles the roads without writing tiles. It checks every motorway,
trunk and link in each unit against the source node IDs, including pieces
between junctions. A missing piece, differing numbers of edge crossings or
a height step over 5 cm at a shared node or tile edge fails the check.
At each edge the two units must agree on lane counts in each direction,
structure, position and pavement width, including toll tapers. Each
reconstructed payment channel gets its own edge check even when the
through road has only one mapped lane. Position, height and width
have a 5 cm tolerance. At grade-separated crossings it samples
the two road surfaces across the lanes. It checks for space for bridge
slabs, tunnel linings and the bore's minimum height, including signed low
tunnels. This geometric check complements the lane-by-lane asphalt and
headroom checks on the finished render tiles.

The Maps workflow checks every transit part and toll plaza before
building. A separate job reads their edge reports on dry runs and before
publication. It rejects missing or duplicate parts and checks the joins
within each corridor. It then uses the same region priority as the map
store to check the visible joins between regions in the run. These files
stay out of the map store. To run the checks with all parts fetched,

```sh
reports=$(mktemp -d)
for i in $(seq 1 19); do
  map highways "si-transit@$i/19" --to "$reports/$i.pb" || break
done
map highway-seams "$reports"/*.pb
```

For overlapping regions, write a report per region or part and pass all
reports to one `map highway-seams` call. Include both sides of a border
in the same build to check it. An unchanged neighbour from an older
snapshot has no report in the run.

Local grades over 15% are listed with coordinates and way IDs for review. A steep reading can come
from just one terrain triangle. Long bridges and tunnels use terrain at
both banks or portals, even across extracts. Fetch again after changing
the source version.

Use `map validate` on the compiled store to see
clipped pieces and carriageway kilometres per road class and structure.
Both directions count. New builds sample the asphalt under each moving
lane at intervals of at most two metres. A run of six metres without a
surface within half a metre of the expected height in one detail tile
blocks publication. Debug notes give the location, way, structure and lane.

[Overhead lines](../crates/map-environment/src/wires.rs) require explicit contact-line electrification on railways. Separate rail bridges use the ballast level. The masts and arms are inferred. Local power lines sag between mapped poles. Pole heights without measurements, cable counts and the sag are visual estimates.

### Toll plazas

One OSM `barrier=toll_booth` node can stand for a whole row of booths.
The compiler keeps through lanes separate from the extra channels that
fan out under a canopy. The build log counts nodes with room for a cabin.
The Maps workflow tests each of these sites with booth labels hidden,
then checks the original layout, lane counts, markings and clearances
on the fetched data. Set `FSDVIZ_TEST_PLAZA` to one region ID to run
`check_plazas` on that site alone. Use both approaches to check the merge.

| Region | What to check in the pinned data |
| --- | --- |
| `it-a1-milano-sud` | 22 and 9 lanes, two groups of transverse bars, coloured guides and the median |
| `it-a1-roma-sud` | The two angled roofs on the A1dir, 15 and 7 payment lanes ([Regione Lazio, AGEA 2020](https://geoportale.regione.lazio.it/catalogue/csw_to_extra_format/r_lazio%3A92b0f7e3-3b75-4feb-ac5e-2382/ortofoto-agea-v-2020.html)) |
| `it-a1-napoli-nord` | 20 channels across four roads under one roof, a central divider on both approaches and a lane reduction on departure ([Regione Campania, AGEA 2020](https://geomaps.regione.campania.it/server/rest/services/AGEA/sinfonia_ambiente_sde_agea_2020/ImageServer)) |
| `it-a9-grandate` | 11 lanes opposite two through lanes that fan into nine payment channels |
| `it-a21-cremona` | Five westbound and three eastbound payment channels, seven internal islands and two marked outer edges |
| `it-a21-manerbio` | Two northeast and four southwest payment channels, with one through lane in each direction |
| `it-a22-brennero` | 13 and 6 motorway lanes, a five-lane link and a change in speed limit at the gate ([Provincia Autonoma di Bolzano, 2023](https://data.civis.bz.it/it/dataset/ortofoto-2023)) |
| `it-a58-paullo` | Two single-lane links, three and five payment channels, nine islands including one shared in the middle |
| `at-bosruck` | Five and six through lanes feeding six northbound and seven southbound passages between the A9 bridges and tunnel portals |
| `si-hrusica` | Three broad warning bars, four through lanes widening to seven channels and a separate service lane (GURS DOF 2023) |

The [canopy classifier](../crates/map-ingest/src/plazas.rs) looks for missing
booth nodes using roof depth, road alignment, lane counts and structural
tags. A toll fee alone is insufficient.
The [paint classifier](../crates/map-core/src/toll_photo.rs) checks lines in
open aerial imagery. Inferring extra channels requires repeated island
positions and independent paint evidence. When the lane count is known
but the stripes have faded, the road builder also checks the spacing of
the island tips and the contrast of the equipment on **both** sides of
the roof. This can align a bank and measure its width. It cannot add
lanes or replace an explicit width. The asphalt, terrain, divider lines
and clearance checks follow the same taper on each approach.

On a pair of slow one-way links a single through lane can feed several
payment channels. Both links must agree on the through count or omit it.
An explicit width, lane assignment or marking prohibition prevents this
fit. Where there are no outside islands, the [divided plaza
detector](../crates/map-core/src/toll_photo/curbs.rs) requires continuous
edge paint, the complete row of inside islands and a raised median
visible beyond both ends of the row. The median sets the directional
split. The two banks share one island there and end at paint on the
outside. The through lanes return to their mapped paths before the forks.
For each side of the canopy the compiler looks for white taper markings
on at least three dividers across both banks. Matching tapers set the
ends of the concrete islands and their painted tips. A row of coloured
chevrons can continue onto the narrowing approach beyond the island tips.
Where the two rims of a bending median stay visible, the barrier follows
them. Only pavement can extend the approach to the barrier. A short yellow
mark needs bare pavement beyond it before the taper can continue.

A long canopy can span two main carriageways and both links. The
[shared row detector](../crates/map-core/src/toll_photo/shared.rs) requires
island tips on both sides of the canopy and a painted divider trace at
each group. A lane reduction at a gate can move to the first suitable
road node beyond the islands. The tapers share pavement where the photo
shows continuous asphalt. At least three white Vs on each of three
neighbouring dividers can locate the ends of longer islands. The full
footprint must still clear traffic and side roads. Signs, fees and live
lane availability cannot be inferred from this layout.

Three narrowing transverse bars
can establish the paved width of an approach without adding lanes. Inferred
white guides stop at ambiguous forks. Repeated coloured chevrons can colour the overhead
panels. The tiles carry no live lane availability or payment information.

At Bosruck the aerial survey caught temporary lanes. The
[2026 completion report](https://www.asfinag.at/ueber-uns/presse/pressemeldungen/fertigstellung-mautstelle-bosruck/)
gives the new counts and approximately 3.5 m of clear width per lane.
A [survey point](../regions/at/bosruck-2026.geojson) records both directions
relative to a compass bearing in degrees. It only applies after finding
both toll stops under the same roof. The counts must fit the roof, the
road directions, the mapped widths and the unobstructed approaches as a
pair. Where the aerial image shows both ends of the concrete slab, paired
white guides follow the passages across it. On the asphalt, the road builder
traces the actual approach ways and narrows the markings back to the through
lanes. It stops at ambiguous forks and obstacles. Green paint on the incoming
left lane requires an explicit record. The roof uses the registered height
and materials where the building tags allow them. Island widths, the central
gap, stripe positions and the solar panel layout remain estimates.

Run the following from the repository root. The first test masks the
mapped booths, checks the inferred positions, then restores the source
and checks lane widths, islands, paint and clearance. The second evaluates
the paint model on held-out synthetic images. The canopy tests refit the
model with geographic cross-validation, check the committed weights and
evaluate them on three separate Italian extracts. The separate evaluation excludes roofs seen in training, all z14 training
tiles and their eight neighbours. A labelled booth up to 5 m from the roof counts
toward that roof. Up to 12 m away, it must also be a node of a road
passing under the roof.

```sh
export FSDVIZ_MAP_CACHE=${FSDVIZ_MAP_CACHE:-$HOME/.cache/fsdviz-maps}
for site in it-a1-milano-sud it-a1-roma-sud it-a1-napoli-nord it-a9-grandate it-a21-cremona it-a21-manerbio it-a22-brennero it-a58-paullo at-bosruck si-hrusica
do
  map fetch "$site"
done
mise exec -- cargo test --locked -p map-builder check_plazas -- --ignored --nocapture
mise exec -- cargo test --locked -p map-core toll_photo::training::held_out -- --ignored --nocapture
map fetch ch-transit@1/48
map fetch it-transit-south@1/11
mise exec -- cargo test --locked -p map-ingest train_plazas -- --ignored --nocapture
mise exec -- cargo test --locked -p map-ingest evaluate_plazas -- --ignored --nocapture
```

Of the 331 held-out Italian roofs, 317 had a nearby mapped booth. The
classifier identified 283 of those and flagged one of the other 14.
The mean squared error of its probabilities (Brier score) was 0.0348.
Requiring suitable roads and roof geometry kept 158 positives and
excluded all 14 negatives. These figures measure canopy recognition
before photo analysis. The map builder tests individual channels separately.

The [paint training script](../scripts/maps-train-toll.rs) describes how
to refit that model. Normal builds use the checked-in weights. Run
`map build` and `map validate` to check the finished triangles too.

## Landmarks

Models and the layout of places come from packages. `many-town plan` writes them as a [protobuf text catalogue](../proto/fsdviz/map/v1/landmarks.proto) with OBJ files into `assets/landmarks/`, which stays out of git. The builder reads it from the folder it runs in, and won't build a region without one.

Detail tiles preserve embedded GLB base colour images and transformed UVs on solid landmarks. The compiler stores JPEG or PNG data inline in the generated OBJ and shares each image across tints in the tile. A tile holds up to 12 images and 3 MiB of encoded data. Models with more textured faces get priority. The worker prepares 512 × 512 sRGB layers and their mipmaps. Overview tiles and faces outside the budget keep the procedural material. The object viewer reads the full model directly, so it can show a newer revision while a map rebuild is pending.

- Each model goes into one z16 tile and the matching part of the z14 overview, where parts in a node named `detail` are left out.
- A building takes the place of the ways and relations in `same`. `validate` says which one didn't fit and why. The ordinary building then stays.
- What isn't a house but has a height above the sea, such as a bridge, a platform or a wall, gets a footprint that streets pass below.
- Where a road bridge runs through a flat modelled `asphalt` surface for more than half its longest map extent, the builder lowers the model as needed to leave 5 cm below the lowest matching road surface. A vertical gap of 5 m or more below the model counts as a separate crossing. Sloped and multi-level asphalt models keep their authored height. Lane positions and evidence still come from the road builder. Inferred paint is unsuitable for precise lane guidance.
- `site` in a feature lays out a `pool`, a `pitch`, `grounds` or a `promenade`, or adds a `layout` with furniture, planting, lamps and walks to a building, in the schema's words. The builder stops at values that make no sense, so only packages of our own repositories may use it ([site.rs](../crates/map-package/src/site.rs)).
- The tests go through a made-up site of each kind. For the real ones set `MAP_LANDMARKS` to a planned `assets/landmarks` and run `cargo test -p map-builder landmarks`.

Where the facts about each place are from says its package, for ours [many-town-ch](https://github.com/denysvitali/many-town-ch/blob/main/SOURCES.md).

## Look at it

- **Explore Map**: `?explore` on the site, `pnpm run dev` locally with the store linked or served at `?maps=URL`.
- **Map Inspector**: `?inspect`, a developer tool with tile borders, provenance and notes. No car build contains it.
- **Without a window**: `cargo run --release -p map-explorer --bin map-shot`. `--zoom 5,20,60,400,3000` takes a picture at each height of one zoom.
- **As CI does**: `node scripts/check-explore.mjs STORE` opens the built site with the store of `map fixture`, and without any.
- **In the car's view**: `pnpm run capture FILE --offline --maps DIR`, or `FSDVIZ_MAPS=DIR` for the native pane ([car.md](https://github.com/denysvitali/fsdviz/blob/main/docs/car.md)).

Before publishing a new region compare it with Street View from both approaches of its main crossings and junctions. Write down the panorama's date and what differs. Street View is for looking only: nothing from it may enter a source, a rule or a test.

### Checking tunnel and bridge levels

By default `map-shot --at` keeps the requested altitude above sea level while the detailed tiles load. Use `--above-ground` for the top surface or `--above-lowest` for the lower surface inside a tunnel or below a bridge. At a single level the two give the same view. For a road with several stacked decks, specify the absolute altitude to inspect an intermediate level.

Capture both directions at eye height. Check the side openings, markings, transition to daylight and the parapets where the upper road continues over the entrance.

```sh
mise exec -- cargo run --release -p map-explorer --bin map-shot -- --maps "$STORE" \
  --above-lowest --at 46.7239118,8.6207001,1.7,208,0 \
  --at 46.7238488,8.6208426,1.7,28,0 --out /tmp/gallery.png
```

### Checking pavement peaks and slopes

`map-builder paving` looks for pyramid-shaped spikes in the finished sidewalks and squares. Run it on a built store, or pull a neighbourhood first. Use the same area flags for both commands. They select whole tiles, including any that only partly overlap the area.

```sh
store=$(mktemp -d)
area=47.3703986,8.5431464,1.8
mise exec -- cargo run --locked -p map-builder -- pull https://many-town.denys-358.workers.dev/rolling.fsdmap --around "$area" --to "$store"
mise exec -- cargo run --locked -p map-builder -- paving --store "$store" --around "$area"
mise exec -- cargo run --locked -p map-builder -- paving slopes --store "$store" --around "$area"
```

Each line gives the rise, lower and upper elevations in metres, the detail tile and an overhead view on the live map. For peaks the lower elevation is the higher of the two feet. Use `map-shot` on the same store to check a particular version. For example, look south along Limmatquai at the shops below Grossmünsterterrasse.

```sh
mise exec -- cargo run --locked -p map-explorer --bin map-shot -- --maps "$store" \
  --at 47.3703986,8.5431464,420.7,139.6,-15 --out /tmp/limmatquai.png
```

The default check looks within each detail tile for two paved edges descending from a local high point at least 120° apart. Both must fall at least 1.5 m at a grade of 35% or more and end within 75 cm of the same elevation. A peak split between tiles can escape detection.

Use `paving slopes` for ramps against walls. It reports the endpoint heights of a single edge falling at least 1 m at a grade of 35% or more. A slope split into short edges can escape detection. Both checks use upward-facing paving triangles, skip edges shorter than 25 cm horizontally and keep the strongest finding within 10 m. Treat the results as candidates for review. They can include steps, bridges, real terraces and paving hidden under buildings. Check the surrounding ground and street photos before changing a grade.

### Road marking checks

Run the compiler on the actual sources before reviewing the render. The `look` example puts the aerial photo beside the same photo with the compiled polygons outlined. Green shows detections, orange shows other paint and blue follows the asphalt. Each triple is latitude, longitude and side length in metres. Keep the output outside the checkout.

```sh
cache=${FSDVIZ_MAP_CACHE:-$HOME/.cache/fsdviz-maps}
look() { mise exec -- cargo run --release -p map-markings --example look -- "$@"; }
# After fetching ch-ticino-south. The two roundabouts, long median,
# side junction, separate crossings, bus approach and ordinary street.
look regions/ch/ticino-south.toml "$cache" /tmp/paint at \
  46.03154 8.92222 72  46.03240 8.92191 56  46.03186 8.92252 60 \
  46.03222 8.92271 58  46.03125 8.92280 46  46.03114 8.92176 50 \
  46.03278 8.92324 64  46.03196 8.92201 55
# A shaded turn pocket. The straight arrows in the through lane must
# leave no extra divider between the pocket and the eastern kerb.
look regions/ch/ticino-south.toml "$cache" /tmp/pocket at 46.0044 8.95561 64
# LAC roundabout, causeway ramps and bridge across the Cassarate.
look regions/ch/ticino-south.toml "$cache" /tmp/bridges at \
  45.998775 8.948725 50  45.99856 8.94837 55  45.99887 8.94835 46 \
  45.95354 8.95838 175  45.95353 8.95865 82  45.95363 8.95728 110 \
  46.00585 8.96089 95  46.00567 8.96043 50  46.00607 8.96137 60
```

Check that diagonal bars meet both borders, gaps stay open through way splits, refuges stay clear of zebra stripes and each entry gets just one row of teeth. Inspect the same locations in Explore from both directions. For a wider sample replace `at` and the triples with `roads 0 24` for straightened streets around the region start, `sites` for crossings or `decoys` for possible false positives.

For Melide, check the actual tile meshes as well. The motorway shoulder should continue over both abutments, the median should stay closed and the railway and footbridge should have their own spans. Look for paint crossing the kerb, duplicate edge stripes and arrows at way splits. Run against a rebuilt store containing southern Ticino.

```sh
mise exec -- cargo run --release -p map-explorer --bin map-shot -- --maps "$STORE" \
  --at 45.9534620,8.9593534,361.0,276.5,-38.0 \
  --at 45.953499,8.959336,280.8,276,-12 \
  --at 45.953695,8.957443,280.8,99,-12 --out /tmp/causeway.png
```

At the Cassarate bridge, inspect the white straight arrow and lane divider where the approach meets the deck. Both should run straight through the joint from either direction. A height step here can hide part of the shaft even when the paint looks continuous from above.

```sh
mise exec -- cargo run --release -p map-explorer --bin map-shot -- --maps "$STORE" \
  --at 46.005744,8.960661,292.5,57,-40 \
  --at 46.0056508,8.9603757,312.3,56.7,-31.6 \
  --at 46.005871,8.961031,290,262,-24 --out /tmp/cassarate.png
```

### Compare the finished tiles with aerial imagery

After fetching and building a region, run the offline paint audit against the same cache and store. Each site gives the centre latitude, longitude and width of a north-up square in metres (8–200). Use the junction coordinates, which can be some distance from the Explore camera.

```sh
target/release/map-builder compare ch-ticino-south --store "$STORE" --to /tmp/paint-review \
  46.00594,8.96106,76 46.00584,8.96084,18 46.006195,8.961078,9 \
  46.0059234,8.961315,10 46.005955,8.96104,10 46.005888,8.960930,10 \
  46.005924,8.961202,30 46.006105,8.961145,20 \
  45.998775,8.948725,50 46.03154,8.92222,72 45.95354,8.95838,100
```

Open `index.html` to switch between the orthophoto, road mesh and overlay or blend them. Pink marks possible missing paint, orange marks rendered paint without photo support and turquoise shows other rendered paint. `differences.csv` gives the location, colour, estimated pixel area and bounds of each cluster. Site numbers start at zero.

The audit projects the highest surface of the detailed render triangles onto a 10 cm grid. It compares white and yellow road paint against bright stripes with darker flanks on both sides. It allows 30 cm of registration error and reports groups of at least 30 pixels spanning at least 1.2 m on one axis. For compact yellow symbols under 1.2 m it also reports groups of at least 16 pixels spanning 60 cm on both axes. A wrong colour can register in both directions. Vehicles, shadows, bright kerbs, worn paint and changes between surveys can confound the comparison. It cannot verify missing roads outside the rendered pavement or paint hidden from the aircraft.

Exit status 0 means no findings, 2 requests visual review, and 1 indicates a failed check such as missing tiles or insufficient imagery. A partitioned build checks only the sites in its part. The Southern Ticino Maps workflow posts a warning on 2 and uploads the report as a `paint-region-*` artifact. The warning allows publication while the imagery still needs human interpretation. Input failures stop the job.

### Controls

| | Keys and mouse | Touch |
| --- | --- | --- |
| Zoom between the street and a bird's eye view | wheel, trackpad pinch, Q E | pinch or tap + / − |
| Look around on the street or during a ride | drag | one finger |
| Pan above the roofs | right-drag | one finger |
| Turn and tilt from above | drag | twist or slide two fingers vertically |
| Move | W A S D or arrows, Shift for faster | hold ▲ to go ahead |
| A step closer. On the street, go there | double-click | double-tap |
| Ride along the street, stop | 1 or Space, A D choose the turn | Ride |
| Down to the street, roofs, bird's eye | 2 3 4 | Street, Bird's eye |
| Usual view | R | |

[camera.rs](../crates/map-explorer/src/camera.rs) is one camera, and buttons and keys only move it as fingers would:

- **Height decides the pitch**: level on the street, steeper above. What a drag chose besides wears off while zooming.
- **Above 90 m** the ground sticks to the fingers. **Below** it trades that for the nearest street to the point ([town.rs](../crates/map-explorer/src/town.rs)) and is above it at 22 m, clear of roofs. From there it goes straight down, turning along the street. It waits at 22 m until the streets are loaded.
- **`setFree(true)`** is for pages that don't want streets chosen for them, such as [many.town](https://many.town): the zoom goes to the very point, pans, twists and tilts work alike at any height, and a chosen tilt stays. Only the shortcuts still land on a street.
- Zooming out remembers the spot on the street. Zooming back in without moving the map returns there.
- On a ride, the camera follows the car from any height.

The lighting selector keeps the camera in place. Links include `&light=sunset` or `&light=night` when selected. Default daylight leaves existing links alone. The same three setups work in `map-shot`, with no flag, `--sunset` or `--night`. Replay follows its own clock.

The camera lives in the address as `#latitude,longitude,height above sea level,heading,pitch`. Without a height, or with `-` for it, it is a place on the ground.

### The first seconds

A link to a street without a height, and the page without a link, begin 350 m above it. A plain curtain with the count of tiles hides the page until the z14 tiles there have come. Then the camera glides down as soon as the street's own z16 tiles are there too, unless someone touches it. Those tiles are asked for before any others (`View.first`).

### Older pages

The welcome screen and bare `?map` links open `?explore`. Zooming out keeps you in the 3D explorer.

Saved aerial views (`?map#zoom/lat/lon/bearing/pitch`) and the street picker open directly. Zooming in below 1.2 km on the aerial map opens Explore where the published map has streets. **Street** and the list of cities still open Explore where it has coverage ([coverage.ts](https://github.com/denysvitali/fsdviz/blob/main/src/explore/coverage.ts)).

### Performance

The browser unpacks tiles in a Web Worker ([decoder.ts](https://github.com/denysvitali/fsdviz/blob/main/src/explore/decoder.ts)): checking, decoding, packing for the GPU and the ground's heights. The page copies the result and uploads it in parts of 256 KB, for up to 2 and 1.5 ms per frame, or 8 % of slow frames. If the worker breaks, the page does it all itself, slower. Building the inspector's wireframe is not split.

`map-shot --bench` measures processor time only. With `--zoom M` it goes up to M metres and back. Otherwise it flies 15 s at 12 m with Shift held, at first with nothing loaded, on a stand-in for the GPU that draws nothing. So these say nothing about frame rates, and a real driver's share is missing. AMD Ryzen 7 5825U limited to 4 threads, 960×540, December 2026, p50 / p95 / p99:

| | ch-zurich | ch-lugano |
| --- | --- | --- |
| Update, ms | 0.18 / 0.24 / 0.30 | 0.13 / 0.18 / 0.22 |
| Upload, ms | 0 / 0 / 9.6 | 0 / 0 / 1.5 |
| Encode, ms | 1.1 / 3.0 / 3.7 | 0.37 / 0.74 / 2.9 |
| All, ms | 1.3 / 3.6 / 10.7 | 0.52 / 1.6 / 3.2 |
| Draw calls | 110 / 216 / 251 | 91 / 92 / 215 |
| Triangles, millions | 2.6 / 5.5 / 7.0 | 1.3 / 1.3 / 3.3 |
| Tiles on the GPU, MB | 81 | 47 |

Fixed buffers and targets take another 70 MB. The upload peaks (up to 15 ms) come from the stand-in, which clears each new buffer. Writing a part takes about 0.1 ms.

## How it is drawn

The goal is a photo, not a model. The reference is the [waterfront pilot](https://github.com/denysvitali/fsdviz/blob/main/docs/surfaces.md#riva-vincenzo-vela-street-pilot).

- [Eight textures](../crates/map-render/src/texture.rs) total about 2.1 MB. The host decodes them for `MapRenderer::new`. [ground.webp](../assets/landscape/ground.webp) packs the small grains of [Asphalt 02](https://polyhaven.com/a/asphalt_02) in red, weathering from [Aerial Asphalt 01](https://polyhaven.com/a/aerial_asphalt_01) in green and displacement from [Ground 059](https://ambientcg.com/view?id=Ground059) in blue. [lawn.webp](../assets/landscape/lawn.webp) uses [Grass 006](https://ambientcg.com/view?id=Grass006). These scans are CC0. [shops.webp](../assets/landscape/shops.webp) contains original illustrative interiors made with OpenAI image generation.
- [relief.webp](../assets/landscape/relief.webp) packs three [CC0 scans](https://polyhaven.com/license) into one texture. Red holds [board-formed concrete](https://polyhaven.com/a/wood_textured_concrete) turned 90°, green [brushed concrete](https://polyhaven.com/a/brushed_concrete_2) and blue [painted plaster](https://polyhaven.com/a/painted_plaster_wall). Each channel is a 512² greyscale diffuse image stretched around 0.217 linear grey, with 32 steps before lossless WebP compression. Gradients in the shader give the material relief at its scale in metres.
- **Walls**: the compiler says how a building looks (`Run.front`), how many storeys it has, and which walls have shops or neighbours. For a shop on a slope, the builder measures windows from the lowest ground at the ends and middle of that wall. This keeps the sill level even when the back of the building stands a storey downhill. The roof and footprint stay in place. [facade.rs](../crates/map-render/src/facade.rs) fits bays and storeys to each wall. The shader paints them, and [trim.rs](../crates/map-render/src/trim.rs) puts sills, shutters and balconies in front of those within 75 m. Both read the same `Design`. [shops.webp](../assets/landscape/shops.webp) is a 4 × 4 grid of original, generated interior studies. The facade seed and bay number choose from a group of interiors matching `Run.ground`. These room layouts and the pattern of lights behind individual windows are illustrative.
- The host sets the sun or moon, sky, haze, exposure and lamps in [`Light`](../crates/map-render/src/light.rs). Two shadow maps follow the sun. An overhead view records depth and colour to estimate how much sky a surface sees and what nearby surfaces reflect. [filter.wgsl](../crates/map-render/src/shaders/filter.wgsl) averages this light over patches of 8 × 8 texels. The viewer's own colour target and depth stay untouched.
- [Daylight](../crates/map-render/src/shaders/common.wgsl) uses the same sky exposure at the horizon, in windows and on the water. For [water](../crates/map-render/src/shaders/tile.wgsl) the angle to each ripple sets the Fresnel reflection and the refracted path to the pool floor. Its 1.8 m depth is an optical approximation for all pools.
- Nearby [broadleaf trees](../crates/map-render/src/models.rs) have tapered twigs supporting their outer clusters of leaves. The same models feed all views. Keep the holes in the crown consistent in the colour, shadow and reflection passes.
- High quality adds ambient occlusion within a metre of nearby surfaces. A cached depth view sees under balconies and ledges. Seven steps towards the sun pick up short shadows under rails and window frames. These fade out from 9 to 19 m. Comparing depths before blending keeps shadows on their own surfaces. For water, the worker records the area and height of patches in each tile. Where one covers enough of the view, [water.rs](../crates/map-render/src/water.rs) mirrors the eye about its surface and renders the surroundings at 512 × 256. Other levels reflect the sky. The overhead and reflected views share the sun's shadows. Looking into the low sun, eight samples along the line of sight give the amount of lit haze between the eye and the first surface.
- Balanced quality keeps 1024² shadows per cascade and the overhead view. Low quality skips the extra passes. Explore reduces resolution first, then steps through these settings after sustained slow frames. Use `?explore&quality=high` or `?explore&quality=low` to compare at a fixed camera.
- [Replay](https://github.com/denysvitali/fsdviz/blob/main/viewer/src/render/layers/world.rs) tries Balanced after 2.5 seconds of sustained frame pressure. If frames still take over 65 ms, it tries Low after 1.5 seconds and falls back to basic scenery at five seconds. Recovery restarts this timer. The live car has a separate frame budget.
- [`Run.finish`](../proto/fsdviz/map/v1/map.proto) travels in the high byte of the packed colour on solid meshes. [tile.wgsl](../crates/map-render/src/shaders/tile.wgsl) combines photographs, procedural stone veining and filtered joints. Roughness controls the width of the sun's reflection. Exposed metal also reflects the sky and nearby surfaces, with colour and depth from the overhead view. Glazing shows a room behind the pane and mirrors the skyline. The shader scales dark colours by luminance and compresses bright highlights sooner in daylight. `Light::dark` blends in the night response.
- [lamps.rs](../crates/map-render/src/lamps.rs) keeps separate layers for the open street and the level below. Each 256 × 256 layer spans 384 m. When shadows are enabled, the upper half of mip 1 holds another view of the open street, 128 × 128 texels over 768 m. From 115 to 160 m the shader blends into that wider view, which fades out by 350 m. All three layers share a budget of 900 lamps. Lamp density also controls the glow above town. With shadows enabled, up to 3,200 light sources including the nearby ones stay visible as points out to 900 m. A lamp can reflect in water even when it falls outside the direct view.
- **Paving**: slabs lie in rows along the kerb, round every bend, for the 3.3 m next to it. `Lanes` in [pack.rs](../crates/map-render/src/pack.rs) counts the metres along each kerb and splits triangles where it bends. The count is a whole number of slabs where a kerb crosses the border of a tile, the one place that both sides know, so the rows fit (`slabs_go_on_across_a_border`). Farther away one direction holds for all paving that hangs together.
- [sectors.rs](../crates/map-render/src/sectors.rs) groups opaque triangles and runs of window and roof details by location. Each pass culls these groups and individual model instances against its own view. When tiles arrive or leave, the renderer checks their bounds and any change in their parents’ coverage before redrawing cached shadows. At high quality [grass.rs](../crates/map-render/src/grass.rs) grows blades near the camera. The explorer, replay and car share the [finishing pass](../crates/map-render/src/shaders/post.wgsl). Use `MapRenderer::within` for a host that needs cutaways around its car and applies the finish once to the combined image. The standalone `MapRenderer::new` leaves those cutaways out of opaque shaders so the GPU can reject hidden surfaces early.
- [pack.rs](../crates/map-render/src/pack.rs) groups the height field, water and other ground surfaces into separate index ranges. This keeps road paint and paving out of the terrain shader. Land with aerial colour shares the water shader because level, dark parts of the photo can be lakes. Shadow and reflection passes still draw the contiguous opaque ranges together. Only the private worker message carries these offsets. Published map tiles stay unchanged.
- **Shaders** must also compile in Chrome, which is stricter than naga. Compile and draw every pipeline in `warm`.

The replay and the car of [fsdviz](https://github.com/denysvitali/fsdviz) draw the same tiles: see its [docs/map.md](https://github.com/denysvitali/fsdviz/blob/main/docs/map.md).

## Levels

| Level | Edge at 46° N | Shows from | Holds |
| --- | --- | --- | --- |
| z12 | 6.8 km | 2.5 km, 5 km from high above | Terrain with colours from the air, also around the units |
| z14 | 1.7 km | 300 m | Streets, land, buildings and trees, as far as they show from there (`overview` in [tiles.rs](../crates/map-builder/src/tiles.rs)): outlines within 0.9 m, no kerbs, rails, paint or furniture. Plain terrain outside the units |
| z16 | 425 m | 0 | Everything |

Each child replaces its sixteenth of a tile, for itself and as soon as it has loaded. The map holds a tile, its parents and nothing else of their families. It loads those at the camera first, level by level, then full detail outward, then the rest.

- The renderer leaves out what finer tiles in its list fill, without more draws. Every vertex carries the sixteenth it goes with ([pack.rs](../crates/map-render/src/pack.rs)), and the vertex shader drops those that are gone, also from the shadows.
- What lies on the ground is cut along the sixteenths. A building goes whole, with the one its middle is in (`Run.part`), and a tree with its foot. In both levels the same tile owns it, so it neither vanishes nor stands twice.
- Along the sixteenths the ground of a coarse tile goes down 13 m, made while packing, for the finer one beside it can lie lower.
- `validate` still asks for all children of a tile: one that is lost for good is filled by them.

## Scale

Measured in December 2026 with full detail (photo, laser scan, survey), 4 cores:

| z14 unit, 2.8 km² | Road, km | z16 tiles, MB | Mean z16 tile, KB | Build, s |
| --- | --- | --- | --- | --- |
| Alpine valley | 13 | 1.9 | 118 | 16 |
| Motorway in the country | 19 | 2.6 | 160 | 30 |
| Village | 32 | 3.8 | 240 | 49 |
| Lugano | 42 | 6.6 | 410 | 60 |

Of central Zurich all render tiles take 3.5 MB per km², z14 alone 0.35, and of Lugano 3.0 and 0.26. A unit takes about 0.9 MB + 0.125 MB per km of road, all levels. Applied to every unit with a public road in OpenStreetMap: Switzerland 9,800 units and 22 GB, north-west Italy 15,300 and 35 GB, Slovenia 6,700 and 13 GB, the Stuttgart district 4,300 and 9 GB. By the size of its extract Europe comes to 1.5 to 2 TB. These are estimates, good to about a third. A [seekable release](hosting.md#seekable-releases) can serve a country to the car. Browsers stream the same packs through the Worker.

A drive needs only a strip. With one z16 tile on either side of the road that is 1 to 2 MB per km, 3.5 in a dense city: under 0.5 Mbit/s at any legal speed, and nothing the second time. [Measured drives](hosting.md#measured) add the coarse tiles around it.

## Releases

The [osm release](https://github.com/many-town/many-town/releases/tag/osm) holds the build inputs from [Geofabrik](https://download.geofabrik.de/) (© OpenStreetMap contributors, [ODbL 1.0](https://www.openstreetmap.org/copyright)). The newest `generation-*.json` by GitHub asset ID names the index by SHA-256 and each extract by its upstream URL and MD5. The files are `geofabrik-<sha256>.json` and `osm-<md5>-<filename>`. Region jobs use the checksums pinned by the plan, including every extract needed on a border.

The read-only plan stages only new or changed extracts. A separate job on main verifies uploads before adding the manifest and retains the previous generation. Unchanged files are shared. If a refresh fails, the planner retries with the previous index and checksums without advancing the refresh date. A new area still needs its source to be available once. [Follow map sources](../.github/workflows/follow.yml) checks for changes daily after a week. Run World map with `refresh` enabled to request a refresh sooner.

Scheduled and manual Maps checks resolve matching extracts from the same release once per run. Sources outside its coverage keep their dated URLs and checksums. Disable `mirror` on a manual check to reproduce the original region files.

[world.yml](../.github/workflows/world.yml) builds the regions with `publish = true` in their file and those around the packages, joins them with what is published, validates the result and moves the rolling channel. A broken tile stops it. Local flaws (△ in the run's summary) are only listed, up to one in a hundred tiles, and roads with something in the way (`headroom`) up to one in four. Several observations on the same OpenStreetMap way count as one affected road. Each observation stays in the debug tiles.

The planner queues the heaviest batches first. Up to 16 run at once. It shares them out by the seconds each part took last time, which `times.json` in the `maps` release records, and guesses for new parts from their size. Of a laser scan sheet only the trees and roof heights are kept between builds, in the Actions cache. [scan.rs](../crates/map-ingest/src/scan.rs) names them by a digest of the scans around, the houses and its own code, so a new flight, outline or algorithm evaluates just those sheets again. Every complete publication records a fingerprint of the builder, generated plan, packages, source checksums and build scripts in `osm.json`, together with the checksum of `rolling.fsdmap`. A push skips the region builds and publication only when both match. Dispatching the workflow always rebuilds, including surveys and imagery that have no local version stamp.

- `parts = 12` in a region's file cuts it into as many jobs. `map build ch-ticino-south@3/12` builds one of them.
- Before a risky change goes live compare: `map diff OLDSTORE --store NEWSTORE` lists the tiles whose triangles differ.
- To go back put `Maps: rollback SNAPSHOT` on a line of a commit message, with one of the two snapshots that the release holds. [maps.yml](../.github/workflows/maps.yml) then moves the channel. `Maps: pack` writes the packs again, `Maps: drop REGION` removes a region. The same workflow checks regions that aren't on the map, such as the motorway corridors.
- [maps-release.sh](../scripts/maps-release.sh) reuses unchanged shards, checks asset digests and probes a range in the largest pack through the public redirect before it moves `rolling.fsdmap`. It retires files from the previous inventory only when neither retained snapshot needs them.
- GitHub serves release files without CORS, so web pages read them through our Worker. Pages contains no map store. The site and skate demo request just the tile ranges they need. See [hosting.md](hosting.md).
