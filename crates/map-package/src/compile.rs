//! Translates a [`BlendResult`] into auto-discovered geographic regions,
//! a landmark catalogue (`assets/landmarks/catalog.textproto` + `*.obj`),
//! and companion `.osm.pbf` claim/footprint overlays for `map-builder`.

use crate::blend::{BlendResult, ModelBase, ResolvedFeature, ResolvedSite};
use crate::geo::{inside, unit, Plane, UNIT_Z};
use crate::glb;
use crate::pbf::{encode_osm_pbf, md5_hex, PbfNode, PbfWay};
use crate::regions::Standing;
use crate::rules::MAX_TRIANGLES;
use crate::site;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// Maximum z14 units per part for OSM-only regions (`map-ingest` caps parts at 64).
const UNITS_PER_JOB_PLAIN: usize = 64;

/// Maximum z14 units per part for regions that also fetch aerial imagery, LiDAR
/// scans or cantonal surveys.
const UNITS_PER_JOB_HEAVY: usize = 32;

/// Target seconds packed into each CI worker batch. Parts take as long as they
/// did last time. New ones are guessed from their units: plain units weigh 1,
/// full-coverage aerial/scan units weigh 4, and bbox aerial/scan units (where
/// roadless tiles are skipped) weigh 2.
const TARGET_WORKER_SECONDS: usize = 1920;
const SECONDS_PER_WEIGHT: usize = 6;

/// `map-ingest` caps a single region file at 4096 z14 units.
const MAX_UNITS_PER_REGION: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct PlannedWorker {
    pub id: String,
    pub name: String,
    pub jobs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlannedRegion {
    pub id: String,
    pub name: String,
    pub country: String,
    pub bbox: [f64; 4],
    pub start: [f64; 3],
    pub units: usize,
    pub parts: usize,
    pub osm_urls: Vec<String>,
    pub osm_md5: String,
    pub overlay_file: String,
    pub overlay_md5: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldPlan {
    pub regions: Vec<PlannedRegion>,
    pub jobs: Vec<String>,
    pub workers: Vec<PlannedWorker>,
    pub extracts: Vec<(String, String)>,
    pub landmarks: usize,
    pub overlays: usize,
}

impl WorldPlan {
    pub fn to_json(&self) -> Value {
        json!({
            "jobs": self.jobs,
            "workers": self.workers.iter().map(|w| json!({
                "id": w.id,
                "name": w.name,
                "jobs": w.jobs,
            })).collect::<Vec<_>>(),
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
                "osm_url": r.osm_urls[0],
                "osm_urls": r.osm_urls,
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
    standing: &[Standing],
    seconds: &BTreeMap<String, usize>,
    out_dir: &Path,
) -> Result<WorldPlan, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let extracts = parse_geofabrik_index(geofabrik_index);

    // 1. Group active features into geographic town clusters on the z14 grid.
    let mut clusters = build_clusters(&blended.features, &extracts, standing)?;
    for (key, value) in decisions {
        if let Some(id) = key.strip_prefix("bbox:") {
            let cluster = clusters.iter_mut().find(|c| c.id == id);
            let cluster = cluster.ok_or_else(|| format!("decisions.toml: \"{key}\": there is no such region"))?;
            set_bounds(cluster, value, &blended.features).map_err(|e| format!("decisions.toml: \"{key}\": {e}"))?;
        }
    }

    // Trim automatic ±1 tile halos around standing regions and neighboring clusters
    // so adjacent towns and motorway features never collide on shared padding tiles.
    carve_halos(&mut clusters, standing, &blended.features);

    // No tile may come from two regions: the map would be refused at the very end.
    for c in clusters.iter().filter(|c| c.standing.is_none()) {
        if let Some(s) = standing.iter().find(|s| s.id != c.id && !s.units.is_disjoint(&c.units)) {
            return Err(format!(
                "{} shares tiles with {}. Set its bounds with \"bbox:{}\" in decisions.toml",
                c.id, s.id, c.id
            ));
        }
    }
    for (i, a) in clusters.iter().enumerate() {
        if a.standing.is_some() {
            continue;
        }
        if let Some(b) = clusters[..i].iter().find(|b| b.standing.is_none() && !a.units.is_disjoint(&b.units)) {
            return Err(format!(
                "{} shares tiles with {}. Set its bounds with \"bbox:{}\" in decisions.toml",
                a.id, b.id, a.id
            ));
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
    let mut weighted_jobs: Vec<(Vec<String>, String, usize)> = Vec::new();
    let mut unique_extracts: BTreeMap<String, String> = BTreeMap::new();
    let mut total_landmarks = 0usize;
    let mut total_overlays = 0usize;
    let mut next_synth_node: i64 = 9_100_000_000_000;
    let mut next_synth_way: i64 = 9_000_000_000_000;
    let mut used_osm_ids: BTreeSet<String> = BTreeSet::new();

    for cluster in clusters {
        for url in &cluster.pbf_urls {
            let md5 = osm_md5s.get(url).ok_or_else(|| format!("missing MD5 checksum for Geofabrik extract {url}"))?;
            unique_extracts.insert(url.clone(), md5.clone());
        }
        let osm_md5 = unique_extracts[&cluster.pbf_urls[0]].clone();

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
                store(&landmarks_dir, &rel_obj, &glb_to_obj(&model.package_folder, &model.file, model.heading)?)?;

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
                let mut rels: Vec<u64> = osm_relations_of(&feat.same)
                    .into_iter()
                    .filter(|r| !used_osm_ids.contains(&format!("relation/{r}")))
                    .collect();

                // Its supports stand on the ground and the mapped roof stays one: open below.
                let canopy = feat.site.as_ref().is_some_and(|s| s.value.get("canopy").is_some());

                // Unlinked models (without OSM ways/relations) need a synthetic footprint,
                // and so do bridges and the like: their ways are tracks or streets, not buildings.
                // A building that OSM has in several ways may have parts, which hide its outline. fsdviz
                // leaves a model out unless every way it names is shown, so one footprint replaces them.
                let in_ways = ways.len() > 1 && rels.is_empty() && feat.outline.is_some();
                let freestanding = feat.kind != "building" && feat.outline.is_none();
                let needs_synth_or_override = (ways.is_empty() && rels.is_empty())
                    || in_ways
                    || feat.kind != "building"
                    || (matches!(model.base, ModelBase::Ground) && ways.len() + rels.len() != 1);

                if freestanding {
                    // A jet of water or a pier has no building to displace.
                    ways.clear();
                    rels.clear();
                } else if needs_synth_or_override {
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
                    for r in rels.drain(..) {
                        used_osm_ids.insert(format!("relation/{r}"));
                    }
                    let wid = next_synth_way;
                    next_synth_way += 1;
                    let ring = feat.outline.as_ref().ok_or_else(|| format!("{}: missing footprint", feat.id))?;
                    // What isn't a house may span a street or stand at the edge of its cut. The
                    // street stays open below it, and its walls get no parapet there.
                    let level = matches!(model.base, ModelBase::SeaLevel { .. });
                    let footprint = if feat.kind != "building" && level { "modelled_bridge" } else { "yes" };
                    add_subdivided_way(
                        wid,
                        ring,
                        vec![("building".into(), footprint.into()), ("many_town:id".into(), feat.id.clone())],
                        &mut next_synth_node,
                        &mut pbf_nodes,
                        &mut pbf_ways,
                    );
                    ways.push(wid as u64);
                    total_overlays += 1;
                } else if matches!(model.base, ModelBase::Ground) && ways.len() == 1 && !canopy {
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
                    used_osm_ids.insert(format!("relation/{r}"));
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
                    _ if canopy => String::new(),
                    ModelBase::SeaLevel { height, .. } => format!("altitude: {height:.3}"),
                    ModelBase::Ground => format!("ground_height: {:.3}", model.max_y.clamp(0.2, 1000.0)),
                };
                // An OSM parent may disappear completely under its building:part
                // children. Keep the outline that passed the package overlap check.
                let mut support = String::new();
                if freestanding {
                    support.push_str("freestanding: true ");
                } else if feat.kind == "building" && !canopy && ways.len() + rels.len() == 1 {
                    let plane = Plane::new(model.at[0], model.at[1]);
                    for ring in feat.outline.iter().chain(&feat.holes) {
                        let xy = ring
                            .iter()
                            .map(|&[lat, lon]| {
                                let [x, y] = plane.metres(lat, lon);
                                format!("{x:.4}, {y:.4}")
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        let _ = write!(support, "footprint {{ xy: [{xy}] }} ");
                    }
                }
                let (more, layout) = match &feat.site {
                    Some(s) => {
                        let mut rest = s.value.clone();
                        rest.as_object_mut().and_then(|r| r.remove("layout"));
                        (site_text(s, &rest, &landmarks_dir)?, site_layout(s, &landmarks_dir)?)
                    }
                    None => Default::default(),
                };
                let _ = writeln!(
                    catalog,
                    "{poi_head}\n  building {{ obj: {rel_obj:?} {anchor} credit: {credit_id:?} {support}{more}}}\n{layout}}}\n"
                );
                total_landmarks += 1;
                continue;
            }

            // A place without a model of its own: a pool, a pitch, grounds or a promenade.
            if let Some((s, kind)) = feat.site.as_ref().and_then(|s| Some((s, site::kind(&s.value)?))) {
                let ids: Vec<String> = [("way", osm_ways_of(&feat.same)), ("relation", osm_relations_of(&feat.same))]
                    .iter()
                    .flat_map(|(key, ids)| ids.iter().map(move |id| format!("{key}: {id}")))
                    .collect();
                let fresh = !ids.is_empty() && ids.iter().all(|id| !used_osm_ids.contains(&id.replace(": ", "/")));
                if !fresh {
                    return Err(format!("\"{}\": a site needs OpenStreetMap IDs that nothing else uses", feat.id));
                }
                used_osm_ids.extend(ids.iter().map(|id| id.replace(": ", "/")));
                let name = feat.claims.get("name").and_then(|c| c.value.as_str()).unwrap_or(&feat.id);
                let mut body = s.value[kind].clone();
                // Beams and nets of a pool or pitch have a file of their own.
                let shape = match body.as_object_mut().and_then(|b| b.remove("shape")) {
                    Some(shape) => {
                        let file = format!("{}/{}.textproto", cluster.id, sanitize_slug(&feat.id));
                        store(&landmarks_dir, &file, &site_text(s, &shape, &landmarks_dir)?)?;
                        format!("shape: {file:?} ")
                    }
                    None => String::new(),
                };
                let _ = writeln!(
                    catalog,
                    "poi {{\n  name: {name:?} lat: {:.7} lon: {:.7} {}\n  {kind} {{ {}{shape}}}\n{}}}\n",
                    feat.at[0],
                    feat.at[1],
                    ids.join(" "),
                    site_text(s, &body, &landmarks_dir)?,
                    site_layout(s, &landmarks_dir)?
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

        let overlay_url = format!("https://many.town/overlays/{overlay_name}");
        let region_toml = match cluster.standing {
            Some(s) => s.text(&cluster.pbf_urls, osm_md5s, (&overlay_url, &overlay_md5))?,
            None => render_region_toml(&cluster, &unique_extracts, &overlay_url, &overlay_md5),
        };
        let cc_lower = cluster.country.to_ascii_lowercase();
        let region_path = out_dir.join("regions").join(&cc_lower).join(format!("{}.toml", cluster.place_slug));
        if let Some(p) = region_path.parent() {
            fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        fs::write(&region_path, region_toml).map_err(|e| format!("{}: {e}", region_path.display()))?;

        let heavy = cluster.standing.map_or(cluster.country == "CH", Standing::heavy);
        let full_coverage = cluster.standing.is_none_or(Standing::full_coverage);
        let parts = cluster.standing.map_or_else(|| auto_parts(cluster.unit_count, heavy), |s| s.parts);
        let unit_weight = if !heavy {
            1
        } else if full_coverage {
            4
        } else {
            2
        };
        let part_weight = (cluster.unit_count.div_ceil(parts) * unit_weight).max(1);
        let mut extract_key = cluster.pbf_urls.clone();
        extract_key.sort();
        if parts == 1 {
            jobs.push(cluster.id.clone());
            weighted_jobs.push((extract_key, cluster.id.clone(), part_weight));
        } else {
            for i in 1..=parts {
                let job = format!("{}@{i}/{parts}", cluster.id);
                jobs.push(job.clone());
                weighted_jobs.push((extract_key.clone(), job, part_weight));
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
            osm_urls: cluster.pbf_urls,
            osm_md5,
            overlay_file: overlay_name,
            overlay_md5,
        });
    }

    fs::write(landmarks_dir.join("catalog.textproto"), catalog).map_err(|e| format!("catalog.textproto: {e}"))?;

    for (_, job, weight) in &mut weighted_jobs {
        *weight = seconds.get(job).map_or(*weight * SECONDS_PER_WEIGHT, |&s| s.max(1));
    }
    let workers = pack_workers(&weighted_jobs);
    let plan = WorldPlan {
        regions: planned_regions,
        jobs,
        workers,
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
pub fn needed_extracts(
    blended: &BlendResult,
    geofabrik_index: &Value,
    standing: &[Standing],
) -> Result<Vec<String>, String> {
    let extracts = parse_geofabrik_index(geofabrik_index);
    let urls: BTreeSet<String> =
        build_clusters(&blended.features, &extracts, standing)?.into_iter().flat_map(|c| c.pbf_urls).collect();
    Ok(urls.into_iter().collect())
}

fn auto_parts(units: usize, heavy: bool) -> usize {
    let per_job = if heavy { UNITS_PER_JOB_HEAVY } else { UNITS_PER_JOB_PLAIN };
    units.div_ceil(per_job).max(1)
}

/// Packs planned region parts into balanced CI worker batches, keeping parts
/// that share the same OSM extracts together and coalescing tiny stragglers.
fn pack_workers(weighted_jobs: &[(Vec<String>, String, usize)]) -> Vec<PlannedWorker> {
    let mut by_extract: BTreeMap<&[String], Vec<(String, usize)>> = BTreeMap::new();
    for (urls, job, weight) in weighted_jobs {
        by_extract.entry(urls.as_slice()).or_default().push((job.clone(), *weight));
    }

    let mut raw: Vec<(Vec<String>, usize)> = Vec::new();
    for items in by_extract.into_values() {
        let total: usize = items.iter().map(|(_, w)| *w).sum();
        let count = total.div_ceil(TARGET_WORKER_SECONDS).max(1).min(items.len());
        let mut idx = 0;
        let mut remaining = total;
        for slot in 0..count {
            let left = count - slot;
            if left == 1 {
                let jobs = items[idx..].iter().map(|(j, _)| j.clone()).collect();
                raw.push((jobs, remaining));
                break;
            }
            let max_take = items.len() - idx - (left - 1);
            let target = remaining.div_ceil(left);
            let mut sum = 0;
            let mut take = 0;
            while take < max_take {
                let w = items[idx + take].1;
                if take > 0 && sum + w > target && (sum + w - target) > target.saturating_sub(sum) {
                    break;
                }
                sum += w;
                take += 1;
                if sum >= target {
                    break;
                }
            }
            let jobs = items[idx..idx + take].iter().map(|(j, _)| j.clone()).collect();
            raw.push((jobs, sum));
            idx += take;
            remaining -= sum;
        }
    }

    // Coalesce small extract groups so tiny single-region extracts don't each
    // spin up a dedicated runner, without adding extra PBF downloads to already
    // well-filled workers.
    let small = TARGET_WORKER_SECONDS / 2;
    let mut packed: Vec<(Vec<String>, usize)> = Vec::new();
    for (jobs, weight) in raw {
        if weight <= small {
            if let Some(slot) = packed.iter_mut().find(|(_, bw)| *bw <= small && *bw + weight <= TARGET_WORKER_SECONDS)
            {
                slot.0.extend(jobs);
                slot.1 += weight;
                continue;
            }
        }
        packed.push((jobs, weight));
    }

    // Start the largest batches first when there are fewer runners than batches.
    packed.sort_by_key(|(_, weight)| std::cmp::Reverse(*weight));
    let width = if packed.len() >= 100 { 3 } else { 2 };
    packed
        .into_iter()
        .enumerate()
        .map(|(i, (jobs, _))| PlannedWorker {
            id: format!("worker-{:0width$}", i + 1),
            name: worker_label(&jobs),
            jobs,
        })
        .collect()
}

fn worker_label(jobs: &[String]) -> String {
    let mut regions: Vec<&str> = Vec::new();
    for job in jobs {
        let region = job.split('@').next().unwrap_or(job.as_str());
        if !regions.contains(&region) {
            regions.push(region);
        }
    }
    match regions.as_slice() {
        [] => "empty".into(),
        [only] => {
            let parts: Vec<(usize, usize)> = jobs
                .iter()
                .filter_map(|j| j.split_once('@')?.1.split_once('/'))
                .filter_map(|(i, n)| Some((i.parse().ok()?, n.parse().ok()?)))
                .collect();
            if parts.len() == jobs.len() && !parts.is_empty() {
                let total = parts[0].1;
                let first = parts[0].0;
                let last = parts[parts.len() - 1].0;
                if first == 1 && last == total && parts.len() == total {
                    (*only).to_owned()
                } else if first == last {
                    format!("{only} {first}/{total}")
                } else {
                    format!("{only} {first}-{last}/{total}")
                }
            } else {
                (*only).to_owned()
            }
        }
        [a, b] => format!("{a} + {b}"),
        [first, ..] => format!("{first} + {} more", regions.len() - 1),
    }
}

struct Cluster<'a> {
    /// A region from our own files, which the features only add to.
    standing: Option<&'a Standing>,
    explicit_bounds: bool,
    id: String,
    place_slug: String,
    display_name: String,
    country: String,
    neighbour: Option<String>,
    survey_canton: Option<String>,
    pbf_urls: Vec<String>,
    /// West, north, east and south.
    tiles: [u32; 4],
    units: BTreeSet<[u32; 2]>,
    bbox: [f64; 4],
    start: [f64; 3],
    unit_count: usize,
    feature_indices: Vec<usize>,
}

/// Groups blended features into standing regions and feature-driven build
/// regions keyed purely by data-source profile (country, Geofabrik extract,
/// national survey, border neighbour). Overlapping thematic maps (e.g.
/// churches, post offices, Autogrills) blend into the exact same z14 tiles and
/// overlays instead of fighting over per-town bounding boxes.
fn build_clusters<'a>(
    features: &[ResolvedFeature],
    extracts: &[GeoExtract],
    standing: &'a [Standing],
) -> Result<Vec<Cluster<'a>>, String> {
    // Those stand also without a package.
    let mut clusters: Vec<Cluster> = standing.iter().map(|s| Cluster::standing(s, extracts)).collect();

    struct TileBucket {
        country: String,
        extract_slug: String,
        extract_name: String,
        pbf_urls: BTreeSet<String>,
        survey_canton: Option<String>,
        neighbour: Option<String>,
        feature_indices: Vec<usize>,
    }

    // Resolve build inputs at the z14 tile level so features from different
    // packages on the same tile always merge into the same build region.
    let mut tiles_map: BTreeMap<[u32; 2], TileBucket> = BTreeMap::new();
    for (fi, f) in features.iter().enumerate() {
        let tile = unit(f.at[0], f.at[1]);
        let matched = best_extract(f.at[0], f.at[1], extracts)
            .ok_or_else(|| format!("feature \"{}\" at {:?}: no Geofabrik extract covers this point", f.id, f.at))?;
        let country = matched.iso2.clone().or_else(|| country_from_id(&f.id)).unwrap_or_else(|| "XX".into());
        // Only at home: the compiler leaves out what lies across the border.
        if let Some(home) =
            clusters.iter_mut().find(|c| c.country == country && c.standing.is_some_and(|s| s.holds(f.at)))
        {
            home.feature_indices.push(fi);
            continue;
        }
        let canton = (country == "CH").then(|| swiss_canton(&f.id)).flatten().map(str::to_owned);
        let neighbour = border_neighbour(&country, f.at[0]).map(str::to_owned);
        let (extract_slug, extract_name) = extract_slug_and_name(matched, &country);
        let entry = tiles_map.entry(tile).or_insert_with(|| TileBucket {
            country: country.clone(),
            extract_slug,
            extract_name,
            pbf_urls: BTreeSet::new(),
            survey_canton: None,
            neighbour: None,
            feature_indices: Vec::new(),
        });
        entry.pbf_urls.insert(matched.pbf_url.clone());
        if entry.survey_canton.is_none() {
            entry.survey_canton = canton;
        }
        if entry.neighbour.is_none() {
            entry.neighbour = neighbour;
        }
        entry.feature_indices.push(fi);
    }

    struct ProfileGroup {
        extract_name: String,
        pbf_urls: BTreeSet<String>,
        tiles: Vec<([u32; 2], Vec<usize>)>,
    }

    let mut groups: BTreeMap<ProfileKey, ProfileGroup> = BTreeMap::new();
    for (tile, bucket) in tiles_map {
        let key = ProfileKey {
            country: bucket.country,
            extract_slug: bucket.extract_slug,
            survey_canton: bucket.survey_canton,
            neighbour: bucket.neighbour,
        };
        let group = groups.entry(key).or_insert_with(|| ProfileGroup {
            extract_name: bucket.extract_name,
            pbf_urls: BTreeSet::new(),
            tiles: Vec::new(),
        });
        group.pbf_urls.extend(bucket.pbf_urls);
        group.tiles.push((tile, bucket.feature_indices));
    }

    let mut used_ids: BTreeSet<String> = standing.iter().map(|s| s.id.clone()).collect();
    let max_tile = (1u32 << UNIT_Z) - 1;

    for (key, group) in groups {
        let cc_lower = key.country.to_ascii_lowercase();
        let (base_slug, base_name) = profile_slug_and_name(&key, &group.extract_name);

        // Chunk spatially (by sorted tile order) if a profile ever exceeds
        // map-ingest's 4096-unit region cap.
        let mut chunks: Vec<(BTreeSet<[u32; 2]>, Vec<usize>)> = Vec::new();
        let mut cur_units = BTreeSet::new();
        let mut cur_feats = Vec::new();
        for (tile, feats) in group.tiles {
            let mut halo = BTreeSet::new();
            for x in tile[0].saturating_sub(1)..=(tile[0] + 1).min(max_tile) {
                for y in tile[1].saturating_sub(1)..=(tile[1] + 1).min(max_tile) {
                    halo.insert([x, y]);
                }
            }
            if !cur_units.is_empty() && cur_units.len() + halo.len() > MAX_UNITS_PER_REGION {
                chunks.push((std::mem::take(&mut cur_units), std::mem::take(&mut cur_feats)));
            }
            cur_units.extend(halo);
            cur_feats.extend(feats);
        }
        if !cur_units.is_empty() {
            chunks.push((cur_units, cur_feats));
        }

        let pbf_urls: Vec<String> = group.pbf_urls.into_iter().collect();
        for (units, feature_indices) in chunks {
            let mut place_slug = sanitize_slug(&base_slug);
            if place_slug.is_empty() || place_slug == cc_lower {
                place_slug = "region".into();
            }
            let mut candidate_id = format!("{cc_lower}-{place_slug}");
            let mut suffix = 2usize;
            while !used_ids.insert(candidate_id.clone()) {
                candidate_id = format!("{cc_lower}-{place_slug}-{suffix}");
                suffix += 1;
            }
            let final_slug = candidate_id.strip_prefix(&format!("{cc_lower}-")).unwrap().to_owned();
            let (tiles, bbox, unit_count) = units_bounds(&units);

            // Pick start camera outside the highest-triangle landmark, looking back at it.
            let start_fi = feature_indices
                .iter()
                .copied()
                .max_by_key(|&fi| features[fi].model.as_ref().map_or(0, |m| m.triangles))
                .unwrap();
            let start = landmark_start(&features[start_fi], &units);

            clusters.push(Cluster {
                standing: None,
                explicit_bounds: false,
                tiles,
                units,
                id: candidate_id,
                place_slug: final_slug,
                display_name: base_name.clone(),
                country: key.country.clone(),
                neighbour: key.neighbour.clone(),
                survey_canton: key.survey_canton.clone(),
                pbf_urls: pbf_urls.clone(),
                bbox,
                start,
                unit_count,
                feature_indices,
            });
        }
    }

    // Both the download cache and the world artifact store extracts by filename.
    let mut files = BTreeMap::new();
    for url in clusters.iter().flat_map(|c| &c.pbf_urls) {
        let file = url.rsplit('/').next().unwrap();
        if let Some(other) = files.insert(file, url).filter(|other| *other != url) {
            return Err(format!("different extracts share the filename {file}: {other} and {url}"));
        }
    }
    clusters.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(clusters)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ProfileKey {
    country: String,
    extract_slug: String,
    survey_canton: Option<String>,
    neighbour: Option<String>,
}

fn border_neighbour(country: &str, lat: f64) -> Option<&'static str> {
    if country != "CH" {
        return None;
    }
    if lat < 46.2 {
        Some("IT")
    } else if lat > 47.45 {
        Some("DE")
    } else {
        None
    }
}

fn extract_slug_and_name(extract: &GeoExtract, country: &str) -> (String, String) {
    let raw = extract.id.rsplit('/').next().unwrap_or(&extract.id);
    let slug = sanitize_slug(raw);
    let name = if extract.name.is_empty() { title_case(&slug.replace('-', " ")) } else { extract.name.clone() };
    let slug = if slug.is_empty() || slug == country.to_ascii_lowercase() { "region".into() } else { slug };
    (slug, name)
}

fn profile_slug_and_name(key: &ProfileKey, extract_name: &str) -> (String, String) {
    let mut slug = match &key.survey_canton {
        Some(canton) => canton.clone(),
        None => key.extract_slug.clone(),
    };
    let mut name = match &key.survey_canton {
        Some(canton) => format!("{extract_name} · {}", canton.to_ascii_uppercase()),
        None => extract_name.to_owned(),
    };
    if let Some(n) = &key.neighbour {
        let n_low = n.to_ascii_lowercase();
        slug = format!("{slug}-{n_low}");
        name = format!("{name} ({n})");
    }
    (slug, name)
}

/// Places the region's start camera outside the landmark footprint (sunlit SE
/// side, matching `render::PORTRAIT_FROM`), looking straight back at it. Falls
/// back to the landmark's own coordinates if the offset steps outside `units`.
fn landmark_start(feature: &ResolvedFeature, units: &BTreeSet<[u32; 2]>) -> [f64; 3] {
    let at = feature.model.as_ref().map_or(feature.at, |m| m.at);
    let plane = Plane::new(at[0], at[1]);
    let footprint = feature
        .outline
        .iter()
        .flatten()
        .map(|&[lat, lon]| {
            let [e, n] = plane.metres(lat, lon);
            e.hypot(n)
        })
        .fold(0.0_f64, f64::max);
    let tall = feature.model.as_ref().map_or(0.0, |m| m.max_y.max(0.0));
    let far = (footprint.max(tall * 0.6) + 25.0).clamp(25.0, 120.0);
    let az = crate::render::PORTRAIT_FROM[0].to_radians();
    let [lat, lon] = plane.degrees(far * az.sin(), -far * az.cos());
    let heading = (360.0 - crate::render::PORTRAIT_FROM[0]).rem_euclid(360.0);
    if units.contains(&unit(lat, lon)) {
        [round6(lat), round6(lon), heading]
    } else {
        [round6(at[0]), round6(at[1]), heading]
    }
}

/// Carves automatic ±1 halo tiles that spill into standing regions or another
/// cluster's halo, while never removing a cluster's own feature tiles.
fn carve_halos(clusters: &mut [Cluster<'_>], standing: &[Standing], features: &[ResolvedFeature]) {
    let standing_units: BTreeSet<[u32; 2]> = standing.iter().flat_map(|s| s.units.iter().copied()).collect();
    let feat_tiles: Vec<BTreeSet<[u32; 2]>> = clusters
        .iter()
        .map(|c| c.feature_indices.iter().map(|&fi| unit(features[fi].at[0], features[fi].at[1])).collect())
        .collect();

    for (ci, c) in clusters.iter_mut().enumerate() {
        if c.standing.is_some() || c.explicit_bounds {
            continue;
        }
        c.units.retain(|t| feat_tiles[ci].contains(t) || !standing_units.contains(t));
    }

    // Resolve any remaining halo tiles claimed by multiple auto-clusters (e.g.
    // cross-border clusters) deterministically by nearest feature tile, then id.
    let mut claims: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
    for (ci, c) in clusters.iter().enumerate() {
        if c.standing.is_some() {
            continue;
        }
        for &t in &c.units {
            claims.entry(t).or_default().push(ci);
        }
    }
    for (tile, owners) in claims {
        if owners.len() < 2 {
            continue;
        }
        let locked: Vec<usize> = owners
            .iter()
            .copied()
            .filter(|&ci| clusters[ci].explicit_bounds || feat_tiles[ci].contains(&tile))
            .collect();
        let winner = if locked.len() == 1 {
            locked[0]
        } else if locked.is_empty() {
            owners
                .iter()
                .copied()
                .min_by_key(|&ci| {
                    let dist = feat_tiles[ci]
                        .iter()
                        .map(|&[fx, fy]| {
                            let dx = i64::from(fx) - i64::from(tile[0]);
                            let dy = i64::from(fy) - i64::from(tile[1]);
                            dx * dx + dy * dy
                        })
                        .min()
                        .unwrap_or(i64::MAX);
                    (dist, clusters[ci].id.as_str())
                })
                .unwrap()
        } else {
            // Multiple clusters truly require this tile; let the overlap check report it.
            continue;
        };
        for &ci in &owners {
            if ci != winner && !clusters[ci].explicit_bounds && !feat_tiles[ci].contains(&tile) {
                clusters[ci].units.remove(&tile);
            }
        }
    }

    for c in clusters.iter_mut() {
        if c.standing.is_some() || c.explicit_bounds {
            continue;
        }
        (c.tiles, c.bbox, c.unit_count) = units_bounds(&c.units);
        if !c.units.contains(&unit(c.start[0], c.start[1])) {
            if let Some(&start_fi) =
                c.feature_indices.iter().max_by_key(|&&fi| features[fi].model.as_ref().map_or(0, |m| m.triangles))
            {
                c.start = landmark_start(&features[start_fi], &c.units);
            }
        }
    }
}

fn units_bounds(units: &BTreeSet<[u32; 2]>) -> ([u32; 4], [f64; 4], usize) {
    let min_x = units.iter().map(|t| t[0]).min().unwrap_or(0);
    let max_x = units.iter().map(|t| t[0]).max().unwrap_or(0);
    let min_y = units.iter().map(|t| t[1]).min().unwrap_or(0);
    let max_y = units.iter().map(|t| t[1]).max().unwrap_or(0);
    let (bbox, _) = tile_bounds([min_x, min_y], [max_x, max_y]);
    ([min_x, min_y, max_x, max_y], bbox, units.len())
}

fn units_to_columns(units: &BTreeSet<[u32; 2]>) -> Vec<[u32; 3]> {
    let mut cols: Vec<[u32; 3]> = Vec::new();
    for &[x, y] in units {
        if let Some(last) = cols.last_mut().filter(|c| c[0] == x && c[2] + 1 == y) {
            last[2] = y;
        } else {
            cols.push([x, y, y]);
        }
    }
    cols
}

impl<'a> Cluster<'a> {
    fn standing(s: &'a Standing, extracts: &[GeoExtract]) -> Self {
        let [west, north, east, south] = s.tiles;
        let (bbox, _) = tile_bounds([west, north], [east, south]);
        let (country, place) = s.id.split_once('-').unwrap_or(("xx", &s.id));
        Self {
            standing: Some(s),
            explicit_bounds: false,
            tiles: s.tiles,
            units: s.units.clone(),
            id: s.id.clone(),
            place_slug: place.to_owned(),
            display_name: title_case(&place.replace('-', " ")),
            country: country.to_ascii_uppercase(),
            neighbour: None,
            survey_canton: None,
            pbf_urls: s.extracts().into_iter().map(|url| indexed_url(url, extracts)).collect(),
            bbox,
            start: [0.0; 3],
            unit_count: s.units.len(),
            feature_indices: Vec::new(),
        }
    }
}

/// Geofabrik moved `…/name-latest.osm.pbf` into `…/name/`. Follow that move
/// only when the index lists the new path under the same parent.
fn indexed_url(url: String, extracts: &[GeoExtract]) -> String {
    let Some((parent, file)) = url.rsplit_once('/') else { return url };
    let Some(name) = file.strip_suffix("-latest.osm.pbf") else { return url };
    let nested = format!("{parent}/{name}/{file}");
    if extracts.iter().any(|e| e.pbf_url == nested) {
        nested
    } else {
        url
    }
}

/// Replaces the planned bounds with `"west, south, east, north"`, rounded out to whole z14 tiles.
/// For a region whose border would otherwise cut through something that must stay in one piece.
fn set_bounds(cluster: &mut Cluster<'_>, value: &str, features: &[ResolvedFeature]) -> Result<(), String> {
    if cluster.standing.is_some() {
        return Err("has a file of its own under regions/, change it there".into());
    }
    let edges: Vec<f64> = value.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let [west, south, east, north] = edges[..] else {
        return Err("should be \"west, south, east, north\" in degrees".into());
    };
    if !(-180.0..east).contains(&west) || !(-85.0..north).contains(&south) || east >= 180.0 || north >= 85.0 {
        return Err("should be \"west, south, east, north\" in degrees, in this order".into());
    }
    let ([min_x, min_y], [max_x, max_y]) = (unit(north, west), unit(south, east));
    for &i in &cluster.feature_indices {
        let [x, y] = unit(features[i].at[0], features[i].at[1]);
        if !(min_x..=max_x).contains(&x) || !(min_y..=max_y).contains(&y) {
            return Err(format!("leaves out \"{}\"", features[i].id));
        }
    }
    let mut units = BTreeSet::new();
    for x in min_x..=max_x {
        for y in min_y..=max_y {
            units.insert([x, y]);
        }
    }
    cluster.explicit_bounds = true;
    cluster.units = units;
    cluster.tiles = [min_x, min_y, max_x, max_y];
    (cluster.bbox, cluster.unit_count) = tile_bounds([min_x, min_y], [max_x, max_y]);
    if !cluster.units.contains(&unit(cluster.start[0], cluster.start[1])) {
        if let Some(&start_fi) =
            cluster.feature_indices.iter().max_by_key(|&&fi| features[fi].model.as_ref().map_or(0, |m| m.triangles))
        {
            cluster.start = landmark_start(&features[start_fi], &cluster.units);
        }
    }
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

fn render_region_toml(
    c: &Cluster<'_>,
    extract_md5s: &BTreeMap<String, String>,
    overlay_url: &str,
    overlay_md5: &str,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "id = {:?}", c.id);
    let _ = writeln!(out, "name = {:?}", c.display_name);
    let _ = writeln!(out, "country = {:?}", c.country);

    if let Some(neighbour) = &c.neighbour {
        let _ = writeln!(out, "neighbour = {neighbour:?}");
    }

    let parts = auto_parts(c.unit_count, c.country == "CH");
    if parts > 1 {
        let _ = writeln!(out, "parts = {parts}");
    }

    let _ = writeln!(out, "start = [{:.6}, {:.6}, {:.1}]", c.start[0], c.start[1], c.start[2]);
    let [min_x, min_y, max_x, max_y] = c.tiles;
    let full_rect = c.units.len() == ((max_x - min_x + 1) * (max_y - min_y + 1)) as usize;
    if full_rect {
        let _ = writeln!(out, "bbox = [{:.6}, {:.6}, {:.6}, {:.6}]", c.bbox[0], c.bbox[1], c.bbox[2], c.bbox[3]);
    } else {
        let cols: Vec<String> =
            units_to_columns(&c.units).into_iter().map(|[x, a, b]| format!("[{x}, {a}, {b}]")).collect();
        let _ = writeln!(out, "columns = [{}]", cols.join(", "));
    }

    // A landmark can be on a summit with no public road in its entire part.
    let _ = writeln!(out, "full_coverage = true");
    if c.country == "CH" {
        let _ = writeln!(out, "photo = [\"swissimage\"]");
        if let Some(canton) = &c.survey_canton {
            let _ = writeln!(out, "survey = [\"av-{canton}\", \"gwr-{canton}\"]");
        }
        let _ = writeln!(out, "scan = [\"swisssurface3d\"]");
    }

    for url in &c.pbf_urls {
        let md5 = &extract_md5s[url];
        let _ = writeln!(out, "\n[[osm]]\nurl = {url:?}\nmd5 = {md5:?}");
    }
    let _ = writeln!(out, "\n[[osm]]\nurl = {overlay_url:?}\nmd5 = {overlay_md5:?}");
    out
}

// Canton boundaries do not follow bounding boxes. Only request a supported
// survey for a town identified by the package as ch/canton/place/object.
fn swiss_canton(id: &str) -> Option<&str> {
    match id.splitn(4, '/').collect::<Vec<_>>().as_slice() {
        ["ch", canton @ ("ti" | "zh" | "be"), _, _] => Some(canton),
        _ => None,
    }
}

#[test]
fn surveys_follow_the_canton_in_the_feature_id() {
    assert_eq!(swiss_canton("ch/fr/fribourg/grand-rue-66"), None);
    assert_eq!(swiss_canton("ch/be/bern/tower"), Some("be"));
    assert_eq!(swiss_canton("ch/be/tower"), None);
}

#[test]
fn worker_packing_groups_by_extract_balances_and_coalesces_small_groups() {
    let ch = vec!["https://example/ch.osm.pbf".to_owned()];
    let it_c = vec!["https://example/centro.osm.pbf".to_owned()];
    let it_s = vec!["https://example/sud.osm.pbf".to_owned()];
    let de = vec!["https://example/bw.osm.pbf".to_owned()];

    let mut weighted = vec![
        (de.clone(), "de-bw".into(), 9),
        (it_s.clone(), "it-sud@1/2".into(), 60),
        (it_s.clone(), "it-sud@2/2".into(), 60),
    ];
    for i in 1..=8 {
        weighted.push((it_c.clone(), format!("it-roma@{i}/8"), 61));
    }
    for i in 1..=6 {
        weighted.push((ch.clone(), format!("ch-switzerland@{i}/6"), 120));
    }

    for (_, _, weight) in &mut weighted {
        *weight *= SECONDS_PER_WEIGHT;
    }

    let workers = pack_workers(&weighted);
    // Exact partition of all jobs without drops or duplicates.
    let flat: BTreeSet<String> = workers.iter().flat_map(|w| w.jobs.iter().cloned()).collect();
    let expected: BTreeSet<String> = weighted.iter().map(|(_, j, _)| j.clone()).collect();
    assert_eq!(flat, expected);
    assert_eq!(workers.iter().map(|w| w.jobs.len()).sum::<usize>(), weighted.len());

    // Tiny de-bw (9w) + it-sud (120w) coalesce into one worker, while heavy ch
    // (720w -> 3 workers) and it-roma (488w -> 2 workers) stay on their own extracts.
    assert_eq!(workers.len(), 6, "{workers:?}");
    assert!(workers.iter().any(|w| w.name == "de-bw + it-sud"));
    assert!(workers.iter().any(|w| w.name == "it-roma 1-4/8"));
    assert!(workers.iter().any(|w| w.name == "it-roma 5-8/8"));
    assert!(workers.iter().any(|w| w.name == "ch-switzerland 1-2/6"));
    let weights: BTreeMap<_, _> = weighted.iter().map(|(_, job, weight)| (job, weight)).collect();
    let loads = workers.iter().map(|w| w.jobs.iter().map(|job| weights[job]).sum::<usize>());
    assert_eq!(loads.collect::<Vec<_>>(), [244, 244, 240, 240, 240, 129].map(|w| w * SECONDS_PER_WEIGHT));
    // Deterministic across runs.
    assert_eq!(pack_workers(&weighted), workers);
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

fn store(root: &Path, file: &str, text: &str) -> Result<(), String> {
    let path = root.join(file);
    let folder = path.parent().unwrap_or(root);
    fs::create_dir_all(folder).and_then(|()| fs::write(&path, text)).map_err(|e| format!("{}: {e}", path.display()))
}

/// Part of a site for the catalogue. Models that several sites share are stored once.
fn site_text(s: &ResolvedSite, part: &Value, landmarks: &Path) -> Result<String, String> {
    site::text(part, &mut |glb| {
        let obj = format!("{}/{}.obj", sanitize_slug(&s.package), sanitize_slug(glb.trim_end_matches(".glb")));
        if !landmarks.join(&obj).is_file() {
            store(landmarks, &obj, &glb_to_obj(&s.package_folder, glb, 0.0)?)?;
        }
        Ok(obj)
    })
}

fn site_layout(s: &ResolvedSite, landmarks: &Path) -> Result<String, String> {
    match s.value.get("layout") {
        Some(layout) => Ok(format!("  inline {{ {}}}\n", site_text(s, layout, landmarks)?)),
        None => Ok(String::new()),
    }
}

/// Converts a verified GLB model (`X` east, `Y` up, `Z` south) into the
/// compiler's Wavefront subset (`x` east, `y` north, `z` up, `usemtl <finish>_<rrggbb>`).
pub fn glb_to_obj(folder: &Path, file: &str, heading: f64) -> Result<String, String> {
    let path = folder.join(file);
    let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    use base64::prelude::*;
    let (shape, maps) = glb::read_for_viewer(&bytes, MAX_TRIANGLES).map_err(|e| format!("{}: {e}", path.display()))?;
    let (sin, cos) = heading.to_radians().sin_cos();

    // Grouped by `usemtl` to keep the file compact, what only shows from close by last.
    // Triangles that share corners stay together, or a smooth surface would get edges.
    type Patches = Vec<Vec<([[f64; 3]; 3], Option<[[f32; 2]; 3]>)>>;
    let mut groups: BTreeMap<(bool, String, Option<usize>), Patches> = BTreeMap::new();
    let all_detail = shape.paints.iter().all(|p| p.detail);
    for ((tri, paint), face) in shape.triangles.iter().zip(&shape.paints).zip(&maps.faces) {
        let mat_name = shape.material_names.get(paint.material).map_or("plaster", String::as_str);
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
        // A single slab can have the same paint on its top, sides and soffit.
        // Only the upward walking surface should enter the height raster.
        let finish = match mat_name {
            "paving.deck" if nz > nx.hypot(ny) => "paving",
            "asphalt" if nz > nx.hypot(ny) => "asphalt",
            _ => map_material_to_finish(mat_name),
        };
        let mtl = format!("{}_{}", finish, linear_rgb_to_srgb_hex(paint.color));
        // Paving and water have geometry semantics beyond their colour.
        let face = face.as_ref().filter(|f| {
            !matches!(finish, "water" | "paving" | "cascade")
                && f.uv.iter().flatten().all(|v| (-32.0..=32767.0 / 1024.).contains(v))
        });
        let patches = groups.entry((paint.detail && !all_detail, mtl, face.map(|f| f.image))).or_default();
        let enu = (enu, face.map(|f| f.uv));
        match patches.last_mut().filter(|_| paint.joined) {
            Some(patch) => patch.push(enu),
            None => patches.push(vec![enu]),
        }
    }

    let mut known: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    let (mut places, mut faces) = (String::new(), String::new());
    let mut close = false;
    // Inline records keep the cache digest self-contained. Never emit a path from the GLB.
    for image in &maps.images {
        let [s, t] = image.wrap.map(|v| match v {
            33071 => 1,
            33648 => 2,
            _ => 0,
        });
        let _ = writeln!(places, "albedo {} {}", s + 3 * t, BASE64_STANDARD.encode(&image.bytes));
    }
    let mut coords = BTreeMap::new();
    for ((detail, mtl, image), patches) in groups {
        if detail && !close {
            faces.push_str("g detail\n");
            close = true;
        }
        if let Some(i) = image {
            let _ = writeln!(faces, "usemtl {mtl} {i}");
        } else {
            let _ = writeln!(faces, "usemtl {mtl}");
        }
        let mut smooth = false;
        for patch in patches {
            // Each statement starts a new patch.
            if patch.len() > 1 || smooth {
                smooth = patch.len() > 1;
                faces.push_str(if smooth { "s 1\n" } else { "s off\n" });
            }
            for (tri, uv) in patch {
                let [a, b, c] = tri.map(|p| {
                    let next = known.len() + 1;
                    *known.entry(p.map(|v| (v * 10_000.0).round() as i64)).or_insert_with(|| {
                        let _ = writeln!(places, "v {:.4} {:.4} {:.4}", p[0], p[1], p[2]);
                        next
                    })
                });
                if a != b && b != c && a != c {
                    if let Some(uv) = uv {
                        let [u, v, w] = uv.map(|pair| {
                            let next = coords.len() + 1;
                            let [x, y] = pair.map(|v| (v * 1024.).round() as i32);
                            *coords.entry([x, y]).or_insert_with(|| {
                                let _ = writeln!(places, "vt {} {}", x as f64 / 1024., y as f64 / 1024.);
                                next
                            })
                        });
                        let _ = writeln!(faces, "f {a}/{u} {b}/{v} {c}/{w}");
                    } else {
                        let _ = writeln!(faces, "f {a} {b} {c}");
                    }
                }
            }
        }
        // A smooth patch would go on into the next material's.
        if smooth {
            faces.push_str("s off\n");
        }
    }
    Ok(format!("# Converted by many-town from {file}\n{places}{faces}"))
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
        // Fountain jets have visible undersides. Keep their spray in the
        // two-sided cascade pass and the pool in the water surface pass.
        ("water", "cascade" | "aerated" | "spray" | "foam" | "stream") => "cascade",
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

fn z14_unmercator(x: f64, y: f64) -> (f64, f64) {
    let n = f64::from(1u32 << UNIT_Z);
    let lat = (PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    let lon = (x / n * TAU - PI).to_degrees();
    (lat, lon)
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}
