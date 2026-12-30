//! Translates a [`BlendResult`] into auto-discovered geographic regions,
//! a landmark catalogue (`assets/landmarks/catalog.textproto` + `*.obj`),
//! and companion `.osm.pbf` claim/footprint overlays for `map-builder`.

use crate::blend::{BlendResult, ModelBase, ResolvedFeature, ResolvedModel};
use crate::geo::{inside, Plane};
use crate::glb;
use crate::pbf::{encode_osm_pbf, md5_hex, PbfNode, PbfWay};
use crate::rules::MAX_TRIANGLES;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const UNIT_Z: u8 = 14;
const MAX_LAT_RAD: f64 = 1.484_422_229_745_332;
/// Maximum z14 units per CI shard before cutting a region into `REGION@I/N` jobs.
const UNITS_PER_JOB: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct PlannedRegion {
    pub id: String,
    pub name: String,
    pub country: String,
    pub bbox: [f64; 4],
    pub start: [f64; 3],
    pub units: usize,
    pub parts: usize,
    pub osm_url: String,
    pub osm_md5: String,
    pub overlay_file: String,
    pub overlay_md5: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldPlan {
    pub regions: Vec<PlannedRegion>,
    pub jobs: Vec<String>,
    pub extracts: Vec<(String, String)>,
    pub landmarks: usize,
    pub overlays: usize,
}

impl WorldPlan {
    pub fn to_json(&self) -> Value {
        json!({
            "jobs": self.jobs,
            "landmarks": self.landmarks,
            "overlays": self.overlays,
            "extracts": self.extracts.iter().map(|(url, md5)| json!({ "url": url, "md5": md5 })).collect::<Vec<_>>(),
            "regions": self.regions.iter().map(|r| json!({
                "id": r.id,
                "name": r.name,
                "country": r.country,
                "bbox": r.bbox,
                "start": r.start,
                "units": r.units,
                "parts": r.parts,
                "osm_url": r.osm_url,
                "osm_md5": r.osm_md5,
                "overlay_file": r.overlay_file,
                "overlay_md5": r.overlay_md5,
            })).collect::<Vec<_>>(),
        })
    }
}

#[derive(Clone)]
struct GeoExtract {
    id: String,
    name: String,
    parent: Option<String>,
    iso2: Option<String>,
    pbf_url: String,
    /// List of outer polygon rings in `[lat, lon]`.
    polygons: Vec<Vec<[f64; 2]>>,
    area_deg2: f64,
}

/// Plans and writes the full `map-builder` workspace into `out_dir`:
/// - `out_dir/regions/<cc>/<place>.toml`
/// - `out_dir/assets/landmarks/catalog.textproto` and `*.obj`
/// - `out_dir/osm/overlay-<region>.osm.pbf`
/// - `out_dir/plan.json` and `out_dir/blend-report.json`
pub fn plan_world(
    blended: &BlendResult,
    geofabrik_index: &Value,
    osm_md5s: &BTreeMap<String, String>,
    decisions: &BTreeMap<String, String>,
    out_dir: &Path,
) -> Result<WorldPlan, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let extracts = parse_geofabrik_index(geofabrik_index);

    // 1. Group active features into geographic town clusters on the z14 grid.
    let mut clusters = build_clusters(&blended.features, &extracts)?;
    for (key, value) in decisions {
        if let Some(id) = key.strip_prefix("bbox:") {
            let cluster = clusters.iter_mut().find(|c| c.id == id);
            let cluster = cluster.ok_or_else(|| format!("decisions.toml: \"{key}\": there is no such region"))?;
            set_bounds(cluster, value, &blended.features).map_err(|e| format!("decisions.toml: \"{key}\": {e}"))?;
        }
    }

    // 2. Write landmark OBJs, catalog.textproto, overlay PBFs, and region TOMLs.
    let landmarks_dir = out_dir.join("assets/landmarks");
    let osm_dir = out_dir.join("osm");
    fs::create_dir_all(&landmarks_dir).map_err(|e| format!("{}: {e}", landmarks_dir.display()))?;
    fs::create_dir_all(&osm_dir).map_err(|e| format!("{}: {e}", osm_dir.display()))?;

    let mut catalog = String::new();
    let mut emitted_credits = BTreeSet::new();
    for pkg in &blended.packages {
        let cid = sanitize_slug(&pkg.id);
        if emitted_credits.insert(cid.clone()) {
            let url = if pkg.project_url.is_empty() { "https://many.town".to_owned() } else { pkg.project_url.clone() };
            let _ = writeln!(
                catalog,
                "credit {{\n  id: {cid:?} version: \"1\" credit: {:?}\n  url: {url:?}\n  license: {:?}\n}}\n",
                pkg.credit, pkg.licence
            );
        }
    }

    let mut planned_regions = Vec::new();
    let mut jobs = Vec::new();
    let mut unique_extracts: BTreeMap<String, String> = BTreeMap::new();
    let mut total_landmarks = 0usize;
    let mut total_overlays = 0usize;
    let mut next_synth_node: i64 = 9_100_000_000_000;
    let mut next_synth_way: i64 = 9_000_000_000_000;
    let mut used_osm_ids: BTreeSet<String> = BTreeSet::new();

    for cluster in clusters {
        let osm_md5 = osm_md5s
            .get(&cluster.pbf_url)
            .cloned()
            .ok_or_else(|| format!("missing MD5 checksum for Geofabrik extract {}", cluster.pbf_url))?;
        unique_extracts.insert(cluster.pbf_url.clone(), osm_md5.clone());

        let mut pbf_nodes: Vec<PbfNode> = Vec::new();
        let mut pbf_ways: Vec<PbfWay> = Vec::new();

        for &fi in &cluster.feature_indices {
            let feat = &blended.features[fi];

            // Case A: Demolished building (`gone: true`) -> emit non-building way override
            if feat.gone {
                for wid in osm_ways_of(&feat.same) {
                    if let Some(ring) = &feat.outline {
                        add_subdivided_way(
                            wid as i64,
                            ring,
                            vec![("demolished:building".into(), "yes".into()), ("many_town:gone".into(), "yes".into())],
                            &mut next_synth_node,
                            &mut pbf_nodes,
                            &mut pbf_ways,
                        );
                        total_overlays += 1;
                    }
                }
                continue;
            }

            // Case B: Feature with a 3D GLB model -> translate to OBJ + catalog.textproto
            if let Some(model) = &feat.model {
                let slug = format!("{}-{}", total_landmarks + 1, sanitize_slug(&feat.id));
                let rel_obj = format!("{}/{slug}.obj", cluster.id);
                let obj_text = glb_to_fsdviz_obj(model)?;
                let obj_path = landmarks_dir.join(&rel_obj);
                if let Some(p) = obj_path.parent() {
                    fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
                }
                fs::write(&obj_path, obj_text).map_err(|e| format!("{}: {e}", obj_path.display()))?;

                let credit_id = sanitize_slug(&model.package);
                let name = feat.claims.get("name").and_then(|c| c.value.as_str()).unwrap_or(&feat.id);

                // Point furniture linked to an existing OSM node (e.g. drinking fountain)
                if feat.kind == "furniture" {
                    if let Some(nid) = osm_nodes_of(&feat.same).into_iter().next() {
                        let key = format!("node/{nid}");
                        if used_osm_ids.insert(key) {
                            let _ = writeln!(
                                catalog,
                                "poi {{\n  name: {name:?} lat: {:.7} lon: {:.7}\n  point {{ node: {nid} model: DRINKING_FOUNTAIN obj: {rel_obj:?} }}\n}}\n",
                                model.at[0], model.at[1]
                            );
                            total_landmarks += 1;
                            continue;
                        }
                    }
                }

                let mut ways: Vec<u64> = osm_ways_of(&feat.same)
                    .into_iter()
                    .filter(|w| !used_osm_ids.contains(&format!("way/{w}")))
                    .collect();
                let rels: Vec<u64> = osm_relations_of(&feat.same)
                    .into_iter()
                    .filter(|r| !used_osm_ids.contains(&format!("rel/{r}")))
                    .collect();

                // Ground-based models in fsdviz require a single-way `building=yes` with `min_height == 0`.
                // Also, unlinked models (without OSM ways/relations) need a synthetic `building=yes` footprint,
                // and so do bridges and the like: their ways are tracks or streets, not buildings.
                // A building that OSM has in several ways may have parts, which hide its outline. fsdviz
                // leaves a model out unless every way it names is shown, so one footprint replaces them.
                let in_ways = ways.len() > 1 && rels.is_empty() && feat.outline.is_some();
                let needs_synth_or_override = (ways.is_empty() && rels.is_empty())
                    || in_ways
                    || feat.kind != "building"
                    || (matches!(model.base, ModelBase::Ground) && (ways.len() != 1 || !rels.is_empty()));

                if needs_synth_or_override {
                    // The model stands in for the tracks, walls and platforms it names. Under their IDs
                    // go ways without a meaning, or the builder would draw both.
                    if let (true, Some(ring)) = (feat.kind != "building" || in_ways, &feat.outline) {
                        for &w in &ways {
                            let tags = vec![("many_town:replaced_by".into(), feat.id.clone())];
                            add_subdivided_way(
                                w as i64,
                                ring,
                                tags,
                                &mut next_synth_node,
                                &mut pbf_nodes,
                                &mut pbf_ways,
                            );
                            used_osm_ids.insert(format!("way/{w}"));
                            total_overlays += 1;
                        }
                    }
                    ways.clear();
                    let wid = next_synth_way;
                    next_synth_way += 1;
                    let ring = feat.outline.clone().unwrap_or_else(|| bbox_ring_for_model(model));
                    add_subdivided_way(
                        wid,
                        &ring,
                        vec![("building".into(), "yes".into()), ("many_town:id".into(), feat.id.clone())],
                        &mut next_synth_node,
                        &mut pbf_nodes,
                        &mut pbf_ways,
                    );
                    ways.push(wid as u64);
                    total_overlays += 1;
                } else if matches!(model.base, ModelBase::Ground) && ways.len() == 1 {
                    // Ensure single-way ground-relative building (including `building=roof` canopies)
                    // has `min_height == 0` so `ground_height` places it reliably on the terrain.
                    if let Some(ring) = &feat.outline {
                        add_subdivided_way(
                            ways[0] as i64,
                            ring,
                            vec![("building".into(), "yes".into()), ("many_town:id".into(), feat.id.clone())],
                            &mut next_synth_node,
                            &mut pbf_nodes,
                            &mut pbf_ways,
                        );
                        total_overlays += 1;
                    }
                }

                for &w in &ways {
                    used_osm_ids.insert(format!("way/{w}"));
                }
                for &r in &rels {
                    used_osm_ids.insert(format!("rel/{r}"));
                }

                let mut poi_head = format!("poi {{\n  name: {name:?} lat: {:.7} lon: {:.7}", model.at[0], model.at[1]);
                if !rels.is_empty() {
                    let list = rels.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
                    let _ = write!(poi_head, " relation: [{list}]");
                }
                if !ways.is_empty() {
                    let list = ways.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
                    let _ = write!(poi_head, " way: [{list}]");
                }
                let anchor = match &model.base {
                    ModelBase::SeaLevel { height, .. } => format!("altitude: {height:.3}"),
                    ModelBase::Ground => format!("ground_height: {:.3}", model.max_y.clamp(0.2, 250.0)),
                };
                let _ = writeln!(
                    catalog,
                    "{poi_head}\n  building {{ obj: {rel_obj:?} {anchor} credit: {credit_id:?} }}\n}}\n"
                );
                total_landmarks += 1;
                continue;
            }

            // Case C: Non-model building claims -> emit OSM tag overlay on the linked way
            let tags = claims_to_osm_tags(feat);
            if !tags.is_empty() {
                if let Some(ring) = &feat.outline {
                    for wid in osm_ways_of(&feat.same) {
                        add_subdivided_way(
                            wid as i64,
                            ring,
                            tags.clone(),
                            &mut next_synth_node,
                            &mut pbf_nodes,
                            &mut pbf_ways,
                        );
                        total_overlays += 1;
                    }
                }
            }
        }

        // Always write a valid (even if empty) companion overlay PBF so Region TOMLs are uniform.
        let overlay_name = format!("overlay-{}.osm.pbf", cluster.id);
        let overlay_bytes = encode_osm_pbf(pbf_nodes, pbf_ways);
        let overlay_md5 = md5_hex(&overlay_bytes);
        fs::write(osm_dir.join(&overlay_name), &overlay_bytes).map_err(|e| format!("osm/{overlay_name}: {e}"))?;

        let region_toml = render_region_toml(&cluster, &osm_md5, &overlay_name, &overlay_md5);
        let cc_lower = cluster.country.to_ascii_lowercase();
        let region_path = out_dir.join("regions").join(&cc_lower).join(format!("{}.toml", cluster.place_slug));
        if let Some(p) = region_path.parent() {
            fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        fs::write(&region_path, region_toml).map_err(|e| format!("{}: {e}", region_path.display()))?;

        let parts = cluster.unit_count.div_ceil(UNITS_PER_JOB).max(1);
        if parts == 1 {
            jobs.push(cluster.id.clone());
        } else {
            for i in 1..=parts {
                jobs.push(format!("{}@{i}/{parts}", cluster.id));
            }
        }

        planned_regions.push(PlannedRegion {
            id: cluster.id,
            name: cluster.display_name,
            country: cluster.country,
            bbox: cluster.bbox,
            start: cluster.start,
            units: cluster.unit_count,
            parts,
            osm_url: cluster.pbf_url,
            osm_md5,
            overlay_file: overlay_name,
            overlay_md5,
        });
    }

    fs::write(landmarks_dir.join("catalog.textproto"), catalog).map_err(|e| format!("catalog.textproto: {e}"))?;

    let plan = WorldPlan {
        regions: planned_regions,
        jobs,
        extracts: unique_extracts.into_iter().collect(),
        landmarks: total_landmarks,
        overlays: total_overlays,
    };

    fs::write(out_dir.join("plan.json"), serde_json::to_string_pretty(&plan.to_json()).unwrap() + "\n")
        .map_err(|e| format!("plan.json: {e}"))?;
    fs::write(
        out_dir.join("blend-report.json"),
        serde_json::to_string_pretty(&blended.to_report_json()).unwrap() + "\n",
    )
    .map_err(|e| format!("blend-report.json: {e}"))?;

    Ok(plan)
}

/// The Geofabrik extracts [`plan_world`] will need, so that their checksums can be fetched first.
pub fn needed_extracts(blended: &BlendResult, geofabrik_index: &Value) -> Result<Vec<String>, String> {
    let extracts = parse_geofabrik_index(geofabrik_index);
    let urls: BTreeSet<String> = build_clusters(&blended.features, &extracts)?.into_iter().map(|c| c.pbf_url).collect();
    Ok(urls.into_iter().collect())
}

struct Cluster {
    id: String,
    place_slug: String,
    display_name: String,
    country: String,
    pbf_url: String,
    bbox: [f64; 4],
    start: [f64; 3],
    unit_count: usize,
    feature_indices: Vec<usize>,
}

fn build_clusters(features: &[ResolvedFeature], extracts: &[GeoExtract]) -> Result<Vec<Cluster>, String> {
    if features.is_empty() {
        return Ok(Vec::new());
    }

    struct Item {
        fi: usize,
        tile: [u32; 2],
        country: String,
        pbf_url: String,
        hint_slug: String,
        hint_name: String,
    }

    let mut items = Vec::with_capacity(features.len());
    for (fi, f) in features.iter().enumerate() {
        let tile = z14_tile(f.at[0], f.at[1]);
        let matched = best_extract(f.at[0], f.at[1], extracts)
            .ok_or_else(|| format!("feature \"{}\" at {:?}: no Geofabrik extract covers this point", f.id, f.at))?;
        let country = matched.iso2.clone().or_else(|| country_from_id(&f.id)).unwrap_or_else(|| "XX".into());
        let (hint_slug, hint_name) = place_hint_from_id(&f.id, &matched.name);
        items.push(Item { fi, tile, country, pbf_url: matched.pbf_url.clone(), hint_slug, hint_name });
    }

    // Connected components of features in the same country within 4 z14 tiles (~6.8 km).
    let n = items.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let find = |p: &mut [usize], mut x: usize| {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    };
    for i in 0..n {
        for j in (i + 1)..n {
            if items[i].country == items[j].country
                && items[i].tile[0].abs_diff(items[j].tile[0]) <= 4
                && items[i].tile[1].abs_diff(items[j].tile[1]) <= 4
            {
                let (ra, rb) = (find(&mut parent, i), find(&mut parent, j));
                if ra != rb {
                    parent[rb.max(ra)] = ra.min(rb);
                }
            }
        }
    }

    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }

    let mut used_ids = BTreeSet::new();
    let mut clusters = Vec::new();

    for member_is in groups.into_values() {
        let country = items[member_is[0]].country.clone();
        let cc_lower = country.to_ascii_lowercase();

        // Most frequent place hint in this cluster
        let mut counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        let mut url_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for &mi in &member_is {
            *counts.entry((&items[mi].hint_slug, &items[mi].hint_name)).or_default() += 1;
            *url_counts.entry(&items[mi].pbf_url).or_default() += 1;
        }
        let ((base_slug, base_name), _) = counts.into_iter().max_by_key(|(_, c)| *c).unwrap();
        let (pbf_url, _) = url_counts.into_iter().max_by_key(|(_, c)| *c).unwrap();

        let mut place_slug = sanitize_slug(base_slug);
        if place_slug.is_empty() || place_slug == cc_lower {
            place_slug = "town".into();
        }
        let mut candidate_id = format!("{cc_lower}-{place_slug}");
        let mut suffix = 2usize;
        while !used_ids.insert(candidate_id.clone()) {
            let next_slug = format!("{place_slug}-{suffix}");
            candidate_id = format!("{cc_lower}-{next_slug}");
            suffix += 1;
        }
        let final_slug = candidate_id.strip_prefix(&format!("{cc_lower}-")).unwrap().to_owned();

        // Bounding box of feature z14 tiles padded by ±1 tile halo on every side.
        let min_x = member_is.iter().map(|&i| items[i].tile[0]).min().unwrap().saturating_sub(1);
        let max_x = (member_is.iter().map(|&i| items[i].tile[0]).max().unwrap() + 1).min((1 << UNIT_Z) - 1);
        let min_y = member_is.iter().map(|&i| items[i].tile[1]).min().unwrap().saturating_sub(1);
        let max_y = (member_is.iter().map(|&i| items[i].tile[1]).max().unwrap() + 1).min((1 << UNIT_Z) - 1);

        let (bbox, unit_count) = tile_bounds([min_x, min_y], [max_x, max_y]);

        // Pick start camera at the highest-triangle landmark (or first feature) in the cluster.
        let start_fi = member_is
            .iter()
            .map(|&i| items[i].fi)
            .max_by_key(|&fi| features[fi].model.as_ref().map_or(0, |m| m.triangles))
            .unwrap();
        let start_at = features[start_fi].at;

        clusters.push(Cluster {
            id: candidate_id,
            place_slug: final_slug,
            display_name: title_case(base_name),
            country,
            pbf_url: pbf_url.to_owned(),
            bbox,
            start: [round6(start_at[0]), round6(start_at[1]), 60.0],
            unit_count,
            feature_indices: member_is.into_iter().map(|i| items[i].fi).collect(),
        });
    }

    clusters.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(clusters)
}

/// Replaces the planned bounds with `"west, south, east, north"`, rounded out to whole z14 tiles.
/// For a region whose border would otherwise cut through something that must stay in one piece.
fn set_bounds(cluster: &mut Cluster, value: &str, features: &[ResolvedFeature]) -> Result<(), String> {
    let edges: Vec<f64> = value.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let [west, south, east, north] = edges[..] else {
        return Err("should be \"west, south, east, north\" in degrees".into());
    };
    if !(-180.0..east).contains(&west) || !(-85.0..north).contains(&south) || east >= 180.0 || north >= 85.0 {
        return Err("should be \"west, south, east, north\" in degrees, in this order".into());
    }
    let ([min_x, min_y], [max_x, max_y]) = (z14_tile(north, west), z14_tile(south, east));
    for &i in &cluster.feature_indices {
        let [x, y] = z14_tile(features[i].at[0], features[i].at[1]);
        if !(min_x..=max_x).contains(&x) || !(min_y..=max_y).contains(&y) {
            return Err(format!("leaves out \"{}\"", features[i].id));
        }
    }
    (cluster.bbox, cluster.unit_count) = tile_bounds([min_x, min_y], [max_x, max_y]);
    Ok(())
}

/// The box around these z14 tiles and their number.
fn tile_bounds([min_x, min_y]: [u32; 2], [max_x, max_y]: [u32; 2]) -> ([f64; 4], usize) {
    // Inset tile outer edges slightly so `TileId::containing` hits exact [min_x..=max_x] × [min_y..=max_y].
    let (north, west) = z14_unmercator(f64::from(min_x) + 0.05, f64::from(min_y) + 0.05);
    let (south, east) = z14_unmercator(f64::from(max_x) + 0.95, f64::from(max_y) + 0.95);
    let units = ((max_x - min_x + 1) * (max_y - min_y + 1)) as usize;
    ([round6(west), round6(south), round6(east), round6(north)], units)
}

fn render_region_toml(c: &Cluster, osm_md5: &str, overlay_name: &str, overlay_md5: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "id = {:?}", c.id);
    let _ = writeln!(out, "name = {:?}", c.display_name);
    let _ = writeln!(out, "country = {:?}", c.country);

    if c.country == "CH" {
        if c.bbox[1] < 46.2 {
            let _ = writeln!(out, "neighbour = \"IT\"");
        } else if c.bbox[3] > 47.45 {
            let _ = writeln!(out, "neighbour = \"DE\"");
        }
    }

    let parts = c.unit_count.div_ceil(UNITS_PER_JOB).max(1);
    if parts > 1 {
        let _ = writeln!(out, "parts = {parts}");
    }

    let _ = writeln!(out, "start = [{:.6}, {:.6}, {:.1}]", c.start[0], c.start[1], c.start[2]);
    let _ = writeln!(out, "bbox = [{:.6}, {:.6}, {:.6}, {:.6}]", c.bbox[0], c.bbox[1], c.bbox[2], c.bbox[3]);

    // Auto-attach Tier-2 Swiss national open data surveys when in Switzerland
    if c.country == "CH" {
        let _ = writeln!(out, "photo = [\"swissimage\"]");
        if let Some(canton) = swiss_canton(c.start[0], c.start[1]) {
            let _ = writeln!(out, "survey = [\"av-{canton}\", \"gwr-{canton}\"]");
        }
        let _ = writeln!(out, "scan = [\"swisssurface3d\"]");
    }

    let _ = writeln!(out, "\n[[osm]]\nurl = {:?}\nmd5 = {osm_md5:?}", c.pbf_url);
    let overlay_url = format!("https://many.town/overlays/{overlay_name}");
    let _ = writeln!(out, "\n[[osm]]\nurl = {overlay_url:?}\nmd5 = {overlay_md5:?}");
    out
}

fn swiss_canton(lat: f64, lon: f64) -> Option<&'static str> {
    if (45.80..=46.55).contains(&lat) && (8.35..=9.20).contains(&lon) {
        Some("ti")
    } else if (47.15..=47.70).contains(&lat) && (8.35..=8.98).contains(&lon) {
        Some("zh")
    } else if (46.60..=47.30).contains(&lat) && (7.00..=8.00).contains(&lon) {
        Some("be")
    } else {
        None
    }
}

fn add_subdivided_way(
    way_id: i64,
    ring: &[[f64; 2]],
    mut tags: Vec<(String, String)>,
    next_node_id: &mut i64,
    nodes_out: &mut Vec<PbfNode>,
    ways_out: &mut Vec<PbfWay>,
) {
    if ring.len() < 3 {
        return;
    }
    // Insert edge midpoints (2*N vertices) so `(refs.len(), tags.len())` strictly dominates
    // the base OSM extract's way during `Extract::merge` while preserving exact geometry.
    let mut refs = Vec::with_capacity(ring.len() * 2 + 1);
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        for pt in [a, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]] {
            let nid = *next_node_id;
            *next_node_id += 1;
            nodes_out.push(PbfNode { id: nid, lat: pt[0], lon: pt[1], tags: Vec::new() });
            refs.push(nid);
        }
    }
    if let Some(&first) = refs.first() {
        refs.push(first);
    }
    tags.push(("many_town:overlay".into(), "1".into()));
    ways_out.push(PbfWay { id: way_id, refs, tags });
}

fn bbox_ring_for_model(m: &ResolvedModel) -> Vec<[f64; 2]> {
    let plane = Plane::new(m.at[0], m.at[1]);
    [[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]].into_iter().map(|[e, n]| plane.degrees(e, n)).collect()
}

fn claims_to_osm_tags(feat: &ResolvedFeature) -> Vec<(String, String)> {
    let mut tags = BTreeMap::new();
    if feat.kind == "building" {
        tags.insert("building".into(), "yes".into());
    }
    for (prop, cl) in &feat.claims {
        match prop.as_str() {
            "name" => {
                if let Some(s) = cl.value.as_str() {
                    tags.insert("name".into(), s.to_owned());
                }
            }
            "height" => {
                if let Some(n) = cl.value.as_f64() {
                    tags.insert("height".into(), format!("{n:.2}"));
                }
            }
            "levels" => {
                if let Some(n) = cl.value.as_f64() {
                    tags.insert("building:levels".into(), format!("{n}"));
                }
            }
            "roof.shape" => {
                if let Some(s) = cl.value.as_str() {
                    tags.insert("roof:shape".into(), s.to_owned());
                }
            }
            "roof.colour" => {
                if let Some(s) = cl.value.as_str() {
                    tags.insert("roof:colour".into(), s.to_owned());
                }
            }
            "wall.colour" => {
                if let Some(s) = cl.value.as_str() {
                    tags.insert("building:colour".into(), s.to_owned());
                }
            }
            "ground.use" => {
                if let Some(s) = cl.value.as_str() {
                    tags.insert("shop".into(), s.to_owned());
                    if matches!(s, "shop" | "retail" | "supermarket") {
                        tags.insert("building".into(), "retail".into());
                    }
                }
            }
            "built" => {
                if let Some(y) = cl.value.as_i64() {
                    tags.insert("start_date".into(), y.to_string());
                }
            }
            _ => {}
        }
    }
    if tags.len() <= usize::from(feat.kind == "building") {
        Vec::new()
    } else {
        tags.into_iter().collect()
    }
}

/// Converts a verified GLB model (`X` east, `Y` up, `Z` south) into `fsdviz`'s
/// Wavefront OBJ subset (`x` east, `y` north, `z` up, `usemtl <finish>_<rrggbb>`).
pub fn glb_to_fsdviz_obj(model: &ResolvedModel) -> Result<String, String> {
    let path = model.package_folder.join(&model.file);
    let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let shape = glb::read(&bytes, MAX_TRIANGLES).map_err(|e| format!("{}: {e}", path.display()))?;

    let (sin, cos) = model.heading.to_radians().sin_cos();
    let mut out = String::new();
    let _ = writeln!(out, "# Converted by many-town from {}:{}", model.package, model.file);

    // Group triangles by target `usemtl <finish>_<rrggbb>` to keep the OBJ compact.
    let mut by_mtl: BTreeMap<String, Vec<[[f64; 3]; 3]>> = BTreeMap::new();
    for (tri, paint) in shape.triangles.iter().zip(&shape.paints) {
        let mat_name = shape.material_names.get(paint.material).map_or("plaster", String::as_str);
        let finish = map_material_to_finish(mat_name);
        let hex = linear_rgb_to_srgb_hex(paint.color);
        let mtl_key = format!("{finish}_{hex}");
        let enu = tri.map(|[x, y, z]| [x * cos - z * sin, -x * sin - z * cos, y]);
        // Skip degenerate triangles that collapse after f32 rounding
        let u = [enu[1][0] - enu[0][0], enu[1][1] - enu[0][1], enu[1][2] - enu[0][2]];
        let v = [enu[2][0] - enu[0][0], enu[2][1] - enu[0][1], enu[2][2] - enu[0][2]];
        let nx = u[1] * v[2] - u[2] * v[1];
        let ny = u[2] * v[0] - u[0] * v[2];
        let nz = u[0] * v[1] - u[1] * v[0];
        if nx * nx + ny * ny + nz * nz <= 1e-12 {
            continue;
        }
        by_mtl.entry(mtl_key).or_default().push(enu);
    }

    let mut vert_map: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut groups: Vec<(String, Vec<[usize; 3]>)> = Vec::new();

    for (mtl, tris) in by_mtl {
        let mut faces = Vec::with_capacity(tris.len());
        for tri in tris {
            let mut idx = [0usize; 3];
            for (k, p) in tri.into_iter().enumerate() {
                let key = [
                    (p[0] * 10_000.0).round() as i64,
                    (p[1] * 10_000.0).round() as i64,
                    (p[2] * 10_000.0).round() as i64,
                ];
                let vi = *vert_map.entry(key).or_insert_with(|| {
                    verts.push(p);
                    verts.len()
                });
                idx[k] = vi;
            }
            if idx[0] != idx[1] && idx[1] != idx[2] && idx[0] != idx[2] {
                faces.push(idx);
            }
        }
        if !faces.is_empty() {
            groups.push((mtl, faces));
        }
    }

    for [x, y, z] in verts {
        let _ = writeln!(out, "v {x:.4} {y:.4} {z:.4}");
    }
    for (mtl, faces) in groups {
        let _ = writeln!(out, "usemtl {mtl}");
        for [a, b, c] in faces {
            let _ = writeln!(out, "f {a} {b} {c}");
        }
    }
    Ok(out)
}

fn map_material_to_finish(name: &str) -> &'static str {
    let (base, rest) = name.split_once('.').unwrap_or((name, ""));
    let sub = rest.split('_').next().unwrap_or("");
    match (base, sub) {
        ("stone", "ashlar") => "ashlar",
        ("timber", "boards") => "boards",
        ("timber", "wood") => "wood",
        ("metal", "tread") => "tread",
        ("metal", "ribbed") => "ribbed",
        ("lamp", "backlit") => "backlit",
        ("rubble", "riprap") => "riprap",
        ("water", "cascade") => "cascade",
        ("stone", _) => "ashlar",
        ("rubble", _) => "riprap",
        ("marble", _) => "marble",
        ("concrete" | "paving" | "asphalt" | "gravel" | "soil" | "grass", _) => "stone",
        ("formwork", _) => "formwork",
        ("metal", _) => "metal",
        ("timber" | "shingles", _) => "timber",
        ("glass", _) => "glass",
        ("frosted", _) => "frosted",
        ("roof-tiles" | "slate" | "thatch", _) => "tiles",
        ("membrane", _) => "roof",
        ("fabric", _) => "fabric",
        ("water", _) => "water",
        ("lamp", _) => "lamp",
        _ => "wall",
    }
}

fn linear_rgb_to_srgb_hex(rgb: [f32; 3]) -> String {
    let byte = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round() as u8
    };
    format!("{:02x}{:02x}{:02x}", byte(rgb[0]), byte(rgb[1]), byte(rgb[2]))
}

fn parse_geofabrik_index(v: &Value) -> Vec<GeoExtract> {
    let features = v["features"].as_array().map_or(&[][..], Vec::as_slice);
    let mut parent_iso: BTreeMap<String, String> = BTreeMap::new();
    for f in features {
        let p = &f["properties"];
        if let (Some(id), Some(code)) = (p["id"].as_str(), first_iso2(&p["iso3166-1:alpha2"])) {
            parent_iso.insert(id.to_owned(), code);
        }
    }

    let mut out = Vec::new();
    for f in features {
        let p = &f["properties"];
        let Some(pbf_url) = p["urls"]["pbf"].as_str().map(ToOwned::to_owned) else { continue };
        let id = p["id"].as_str().unwrap_or_default().to_owned();
        let name = p["name"].as_str().unwrap_or(&id).to_owned();
        let parent = p["parent"].as_str().map(ToOwned::to_owned);
        let iso2 = first_iso2(&p["iso3166-1:alpha2"])
            .or_else(|| first_iso2_from_subdivision(&p["iso3166-2"]))
            .or_else(|| parent.as_ref().and_then(|par| parent_iso.get(par).cloned()));
        let polygons = parse_geojson_outers(&f["geometry"]);
        if polygons.is_empty() {
            continue;
        }
        let area_deg2: f64 = polygons.iter().map(|r| ring_area_deg2(r).abs()).sum();
        out.push(GeoExtract { id, name, parent, iso2, pbf_url, polygons, area_deg2 });
    }
    out
}

fn first_iso2(v: &Value) -> Option<String> {
    v.as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|s| s.to_ascii_uppercase())
}

fn first_iso2_from_subdivision(v: &Value) -> Option<String> {
    v.as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find_map(|s| s.split_once('-').map(|(cc, _)| cc))
        .filter(|cc| cc.len() == 2 && cc.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|s| s.to_ascii_uppercase())
}

fn parse_geojson_outers(geom: &Value) -> Vec<Vec<[f64; 2]>> {
    let parse_ring = |r: &Value| -> Option<Vec<[f64; 2]>> {
        r.as_array()?
            .iter()
            .map(|pt| {
                let a = pt.as_array()?;
                Some([a.get(1)?.as_f64()?, a.first()?.as_f64()?])
            })
            .collect()
    };
    match geom["type"].as_str() {
        Some("Polygon") => {
            geom["coordinates"].as_array().and_then(|c| c.first()).and_then(parse_ring).into_iter().collect()
        }
        Some("MultiPolygon") => geom["coordinates"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|poly| poly.as_array()?.first().and_then(parse_ring))
            .collect(),
        _ => Vec::new(),
    }
}

fn ring_area_deg2(ring: &[[f64; 2]]) -> f64 {
    ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| (a[1] * b[0] - b[1] * a[0]) * 0.5).sum()
}

fn best_extract(lat: f64, lon: f64, extracts: &[GeoExtract]) -> Option<&GeoExtract> {
    // Prefer extracts with an explicit 2-letter ISO country code, then smallest polygon area.
    extracts
        .iter()
        .filter(|e| {
            e.polygons.iter().any(|ring| inside([lon, lat], &ring.iter().map(|p| [p[1], p[0]]).collect::<Vec<_>>()))
        })
        .min_by(|a, b| {
            b.iso2
                .is_some()
                .cmp(&a.iso2.is_some())
                .then_with(|| a.area_deg2.total_cmp(&b.area_deg2))
                .then_with(|| a.parent.is_some().cmp(&b.parent.is_some()))
                .then_with(|| a.id.cmp(&b.id))
        })
}

fn country_from_id(id: &str) -> Option<String> {
    let first = id.split('/').next()?;
    (first.len() == 2 && first.bytes().all(|b| b.is_ascii_alphabetic())).then(|| first.to_ascii_uppercase())
}

fn place_hint_from_id(id: &str, fallback_name: &str) -> (String, String) {
    let parts: Vec<&str> = id.split('/').collect();
    if parts.len() >= 4 && parts[0].len() == 2 {
        (sanitize_slug(parts[2]), parts[2].replace(['-', '_'], " "))
    } else if parts.len() == 3 && parts[0].len() == 2 {
        (sanitize_slug(parts[1]), parts[1].replace(['-', '_'], " "))
    } else {
        (sanitize_slug(fallback_name), fallback_name.to_owned())
    }
}

fn sanitize_slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn osm_ways_of(same: &[String]) -> Vec<u64> {
    same.iter().filter_map(|s| s.strip_prefix("osm:way/")?.parse().ok()).collect()
}

fn osm_relations_of(same: &[String]) -> Vec<u64> {
    same.iter().filter_map(|s| s.strip_prefix("osm:relation/")?.parse().ok()).collect()
}

fn osm_nodes_of(same: &[String]) -> Vec<u64> {
    same.iter().filter_map(|s| s.strip_prefix("osm:node/")?.parse().ok()).collect()
}

fn z14_tile(lat_deg: f64, lon_deg: f64) -> [u32; 2] {
    let n = f64::from(1u32 << UNIT_Z);
    let lat = lat_deg.to_radians().clamp(-MAX_LAT_RAD, MAX_LAT_RAD);
    let lon = lon_deg.to_radians();
    let x = ((lon + PI) / TAU * n).floor().clamp(0.0, n - 1.0) as u32;
    let y = ((1.0 - lat.tan().asinh() / PI) / 2.0 * n).floor().clamp(0.0, n - 1.0) as u32;
    [x, y]
}

fn z14_unmercator(x: f64, y: f64) -> (f64, f64) {
    let n = f64::from(1u32 << UNIT_Z);
    let lat = (PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    let lon = (x / n * TAU - PI).to_degrees();
    (lat, lon)
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}
