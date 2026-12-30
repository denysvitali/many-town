//! Feature-by-feature blending across multiple packages (`docs/build.md`).
//!
//! Order-independent: shuffling input packages always yields the exact same
//! winners, alternatives, claims, and conflict reports.

use crate::geo::{area, bounds, inside, Plane};
use crate::glb;
use crate::pbf::fnv1a64;
use crate::rules::MAX_TRIANGLES;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct PackageInput {
    pub id: String,
    pub folder: PathBuf,
    /// From a repository of ours, so what it says about sites is taken.
    pub ours: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackageMeta {
    pub id: String,
    pub project_name: String,
    pub project_url: String,
    pub credit: String,
    pub licence: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedClaim {
    pub property: String,
    pub value: Value,
    pub evidence: String,
    pub observed: Option<String>,
    pub package: String,
    pub source_name: String,
    pub licence: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModelBase {
    Ground,
    SeaLevel { height: f64, datum: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedModel {
    pub package: String,
    pub package_folder: PathBuf,
    pub file: String,
    pub at: [f64; 2],
    pub heading: f64,
    pub base: ModelBase,
    pub licence: String,
    pub evidence: String,
    pub observed: Option<String>,
    pub credit: String,
    pub project_url: String,
    pub triangles: usize,
    pub min_y: f64,
    pub max_y: f64,
    pub score: i64,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alternative {
    pub package: String,
    pub feature_id: String,
    pub score: i64,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedFeature {
    pub id: String,
    pub kind: String,
    pub at: [f64; 2],
    pub outline: Option<Vec<[f64; 2]>>,
    pub holes: Vec<Vec<[f64; 2]>>,
    pub same: Vec<String>,
    pub gone: bool,
    pub claims: BTreeMap<String, ResolvedClaim>,
    pub model: Option<ResolvedModel>,
    pub site: Option<ResolvedSite>,
    pub alternatives: Vec<Alternative>,
}

/// How the place itself is laid out ([`crate::site`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSite {
    pub package: String,
    pub package_folder: PathBuf,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ambiguity {
    pub key: String,
    pub packages: Vec<String>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlendResult {
    pub packages: Vec<PackageMeta>,
    pub features: Vec<ResolvedFeature>,
    pub ambiguous: Vec<Ambiguity>,
}

impl BlendResult {
    pub fn to_report_json(&self) -> Value {
        json!({
            "packages": self.packages.iter().map(|p| json!({
                "id": p.id,
                "project": p.project_name,
                "url": p.project_url,
                "credit": p.credit,
                "licence": p.licence,
            })).collect::<Vec<_>>(),
            "features": self.features.len(),
            "models": self.features.iter().filter(|f| f.model.is_some()).count(),
            "demolished": self.features.iter().filter(|f| f.gone).count(),
            "ambiguous": self.ambiguous.iter().map(|a| json!({
                "key": a.key,
                "packages": a.packages,
                "detail": a.detail,
            })).collect::<Vec<_>>(),
            "choices": self.features.iter().map(|f| json!({
                "id": f.id,
                "kind": f.kind,
                "at": f.at,
                "same": f.same,
                "gone": f.gone,
                "winner": f.model.as_ref().map(|m| json!({
                    "package": m.package,
                    "credit": m.credit,
                    "licence": m.licence,
                    "score": m.score,
                    "reason": m.reason,
                })),
                "alternatives": f.alternatives.iter().map(|a| json!({
                    "package": a.package,
                    "feature_id": a.feature_id,
                    "score": a.score,
                    "reason": a.reason,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }
}

#[derive(Clone)]
struct SourceMeta {
    name: String,
    licence: String,
    own: bool,
}

#[derive(Clone)]
struct CandidateClaim {
    property: String,
    value: Value,
    evidence: String,
    observed: Option<String>,
    own_source: bool,
    source_name: String,
    licence: String,
}

#[derive(Clone)]
struct CandidateModel {
    file: String,
    at: [f64; 2],
    heading: f64,
    base: ModelBase,
    licence: String,
    evidence: String,
    observed: Option<String>,
    triangles: Vec<glb::Triangle>,
    min_y: f64,
    max_y: f64,
}

/// A package's candidates for one feature, each with its model score and the reasons for it.
type Scored<'a> = Vec<(&'a Candidate, Option<(i64, String)>)>;

#[derive(Clone)]
struct Candidate {
    pkg_idx: usize,
    pkg_id: String,
    feature_id: String,
    kind: String,
    at: [f64; 2],
    outline: Option<Vec<[f64; 2]>>,
    holes: Vec<Vec<[f64; 2]>>,
    outline_own: bool,
    same: Vec<String>,
    claims: Vec<CandidateClaim>,
    model: Option<CandidateModel>,
    site: Option<ResolvedSite>,
}

/// Blends verified packages into one resolved feature set.
pub fn blend(inputs: &[PackageInput], decisions: &BTreeMap<String, String>) -> Result<BlendResult, String> {
    // Canonical order: sort packages by id before touching anything.
    let mut sorted = inputs.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    for pair in sorted.windows(2) {
        if pair[0].id == pair[1].id {
            return Err(format!("duplicate package id \"{}\"", pair[0].id));
        }
    }

    let mut packages = Vec::with_capacity(sorted.len());
    let mut candidates = Vec::new();

    for (pkg_idx, input) in sorted.iter().enumerate() {
        let report = crate::check(&input.folder);
        if !report.errors.is_empty() {
            return Err(format!("package \"{}\" failed check: {}", input.id, report.errors[0]));
        }
        let (meta, sources) = read_manifest(&input.id, &input.folder)?;
        let feats = read_candidates(pkg_idx, input, &sources)?;
        packages.push(meta);
        candidates.extend(feats);
    }

    // Union-Find over candidates:
    // 1) Exact external IDs in `same` (across different packages, or shared links)
    let n = candidates.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let find = |parent: &mut [usize], mut x: usize| {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    };
    let union = |parent: &mut [usize], a: usize, b: usize| {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            if ra < rb {
                parent[rb] = ra;
            } else {
                parent[ra] = rb;
            }
        }
    };

    let mut by_link: BTreeMap<String, usize> = BTreeMap::new();
    for (i, c) in candidates.iter().enumerate() {
        for link in &c.same {
            if let Some(&first) = by_link.get(link) {
                if candidates[first].pkg_idx != c.pkg_idx {
                    union(&mut parent, first, i);
                }
            } else {
                by_link.insert(link.clone(), i);
            }
        }
    }

    // 2) Spatial footprint match for candidates without any `same` links
    for i in 0..n {
        if !candidates[i].same.is_empty() {
            continue;
        }
        for j in 0..n {
            if i == j || candidates[i].pkg_idx == candidates[j].pkg_idx || candidates[i].kind != candidates[j].kind {
                continue;
            }
            if find(&mut parent, i) == find(&mut parent, j) {
                continue;
            }
            let plane = Plane::new(candidates[i].at[0], candidates[i].at[1]);
            let [dx, dy] = plane.metres(candidates[j].at[0], candidates[j].at[1]);
            if dx.hypot(dy) > 150.0 {
                continue;
            }
            let matched = match (&candidates[i].outline, &candidates[j].outline) {
                (Some(oa), Some(ob)) => {
                    let ra = rings_in_plane(&plane, oa, &candidates[i].holes);
                    let rb = rings_in_plane(&plane, ob, &candidates[j].holes);
                    let (cov_a, cov_b) = polygon_overlap(&ra, &rb);
                    cov_a >= 0.5 && cov_b >= 0.5
                }
                (None, None) => dx.hypot(dy) <= 3.0,
                _ => false,
            };
            if matched {
                union(&mut parent, i, j);
            }
        }
    }

    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }

    let mut features = Vec::new();
    let mut ambiguous = Vec::new();

    for member_idxs in groups.into_values() {
        resolve_group(&member_idxs, &candidates, &packages, &sorted, decisions, &mut features, &mut ambiguous);
    }

    // Deterministic output order
    features.sort_by(|a, b| a.id.cmp(&b.id));
    ambiguous.sort_by(|a, b| a.key.cmp(&b.key));

    Ok(BlendResult { packages, features, ambiguous })
}

fn resolve_group(
    member_idxs: &[usize],
    candidates: &[Candidate],
    packages: &[PackageMeta],
    inputs: &[PackageInput],
    decisions: &BTreeMap<String, String>,
    out_features: &mut Vec<ResolvedFeature>,
    out_ambiguous: &mut Vec<Ambiguity>,
) {
    let members: Vec<&Candidate> = member_idxs.iter().map(|&i| &candidates[i]).collect();

    // Group members by package to detect split vs merged buildings cleanly.
    let mut by_pkg: BTreeMap<usize, Vec<&Candidate>> = BTreeMap::new();
    for &c in &members {
        by_pkg.entry(c.pkg_idx).or_default().push(c);
    }

    let all_same: BTreeSet<String> = members.iter().flat_map(|c| c.same.iter().cloned()).collect();
    let group_key =
        all_same.iter().next().cloned().unwrap_or_else(|| format!("{}:{}", members[0].pkg_id, members[0].feature_id));

    // Check human decision override (by any `same` ID, `<pkg>:<id>`, or `<id>`).
    let decision = all_same
        .iter()
        .find_map(|s| decisions.get(s))
        .or_else(|| members.iter().find_map(|c| decisions.get(&format!("{}:{}", c.pkg_id, c.feature_id))))
        .or_else(|| members.iter().find_map(|c| decisions.get(&c.feature_id)))
        .cloned();

    let counts: BTreeSet<usize> = by_pkg.values().map(Vec::len).collect();
    if by_pkg.len() > 1 && counts.len() > 1 {
        let pkg_list: Vec<String> = by_pkg
            .iter()
            .map(|(&pi, list)| {
                format!("{} ({} part{})", packages[pi].id, list.len(), if list.len() == 1 { "" } else { "s" })
            })
            .collect();
        out_ambiguous.push(Ambiguity {
            key: group_key.clone(),
            packages: by_pkg.keys().map(|&pi| packages[pi].id.clone()).collect(),
            detail: format!("split vs merged building across {}", pkg_list.join(", ")),
        });
    }

    // Reference outline for single-footprint groups: prefer non-own outline (e.g. OSM/survey).
    let is_split = counts.iter().any(|&c| c > 1);
    let ref_outline_cand = if is_split {
        None
    } else {
        members.iter().copied().filter(|c| c.outline.is_some()).max_by_key(|c| {
            (!c.outline_own, c.outline.as_ref().map_or(0, Vec::len), tie_hash(&c.pkg_id, &c.feature_id))
        })
    };

    // Independent reference height claim (surveyed / measured / non-own mapped) for non-split groups.
    let ref_height: Option<f64> = if is_split {
        None
    } else {
        members
            .iter()
            .flat_map(|c| c.claims.iter().map(move |cl| (c, cl)))
            .filter(|(_, cl)| {
                cl.property == "height" && (!cl.own_source || matches!(cl.evidence.as_str(), "surveyed" | "measured"))
            })
            .max_by_key(|(c, cl)| {
                (evidence_rank(&cl.evidence), date_rank(cl.observed.as_deref()), tie_hash(&c.pkg_id, &c.feature_id))
            })
            .and_then(|(_, cl)| cl.value.as_f64())
    };

    // Evaluate demolition (`gone: true`)
    let forced_gone = decision.as_deref() == Some("gone");
    let forced_pkg = decision.as_deref().filter(|&d| d != "gone");

    let best_gone = members
        .iter()
        .flat_map(|c| c.claims.iter().map(move |cl| (c, cl)))
        .filter(|(_, cl)| cl.property == "gone" && cl.value == Value::Bool(true))
        .max_by_key(|(c, cl)| {
            (date_rank(cl.observed.as_deref()), evidence_rank(&cl.evidence), tie_hash(&c.pkg_id, &c.feature_id))
        });

    let best_present_date_ev = members
        .iter()
        .filter(|c| c.model.is_some() || c.claims.iter().any(|cl| cl.property != "gone"))
        .map(|c| {
            let m_ev = c.model.as_ref().map_or(0, |m| evidence_rank(&m.evidence));
            let m_dt = c.model.as_ref().map_or(0, |m| date_rank(m.observed.as_deref()));
            let c_ev = c
                .claims
                .iter()
                .filter(|cl| cl.property != "gone")
                .map(|cl| evidence_rank(&cl.evidence))
                .max()
                .unwrap_or(0);
            let c_dt = c
                .claims
                .iter()
                .filter(|cl| cl.property != "gone")
                .map(|cl| date_rank(cl.observed.as_deref()))
                .max()
                .unwrap_or(0);
            (m_dt.max(c_dt), m_ev.max(c_ev))
        })
        .max()
        .unwrap_or((0, 0));

    let is_gone = forced_gone
        || (forced_pkg.is_none()
            && best_gone.is_some_and(|(_, g)| {
                let g_dt = date_rank(g.observed.as_deref());
                let g_ev = evidence_rank(&g.evidence);
                let (p_dt, p_ev) = best_present_date_ev;
                (g_dt > p_dt && g_ev >= evidence_rank("observed")) || (g_dt == p_dt && g_ev >= p_ev)
            }));

    // Score every candidate model
    let mut scored_by_pkg: BTreeMap<usize, Scored> = BTreeMap::new();
    for (&pi, list) in &by_pkg {
        let mut entries = Vec::with_capacity(list.len());
        for &c in list {
            let scored =
                c.model.as_ref().map(|m| score_candidate_model(c, m, ref_outline_cand, ref_height, forced_pkg));
            entries.push((c, scored));
        }
        scored_by_pkg.insert(pi, entries);
    }

    // Choose winning package for models (if any package supplies a model and not `gone`)
    let winning_pkg: Option<usize> = if is_gone {
        None
    } else {
        scored_by_pkg
            .iter()
            .filter(|(_, list)| list.iter().any(|(_, s)| s.is_some()))
            .max_by_key(|(&pi, list)| {
                let model_scores: Vec<i64> = list.iter().filter_map(|(_, s)| s.as_ref().map(|x| x.0)).collect();
                let avg = model_scores.iter().sum::<i64>() / (model_scores.len() as i64);
                (avg, tie_hash(&packages[pi].id, &group_key))
            })
            .map(|(&pi, _)| pi)
    };

    // If a multi-part (split) package won, emit one ResolvedFeature per part of that package;
    // otherwise emit one merged ResolvedFeature for the group.
    if let Some(win_pi) = winning_pkg.filter(|pi| by_pkg[pi].len() > 1) {
        let losers: Vec<Alternative> = scored_by_pkg
            .iter()
            .filter(|(&pi, _)| pi != win_pi)
            .flat_map(|(_, list)| {
                list.iter().filter_map(|(c, s)| {
                    let (score, reason) = s.as_ref()?;
                    Some(Alternative {
                        package: c.pkg_id.clone(),
                        feature_id: c.feature_id.clone(),
                        score: *score,
                        reason: reason.clone(),
                    })
                })
            })
            .collect();

        for (c, scored) in &scored_by_pkg[&win_pi] {
            let claims = resolve_claims(std::slice::from_ref(c), forced_pkg);
            let model = build_resolved_model(c, scored.as_ref(), &packages[win_pi], &inputs[win_pi]);
            out_features.push(ResolvedFeature {
                id: unique_feature_id(c, out_features),
                kind: c.kind.clone(),
                at: c.at,
                outline: c.outline.clone(),
                holes: c.holes.clone(),
                same: c.same.clone(),
                gone: false,
                claims,
                model,
                site: c.site.clone(),
                alternatives: losers.clone(),
            });
        }
        return;
    }

    // Single feature output for the group
    let primary = winning_pkg.and_then(|pi| by_pkg[&pi].first().copied()).or(ref_outline_cand).unwrap_or(members[0]);

    let outline_src = ref_outline_cand.or(Some(primary)).filter(|c| c.outline.is_some());
    let claims = resolve_claims(&members, forced_pkg);

    let mut winner_model = None;
    let mut alternatives = Vec::new();
    for (&pi, list) in &scored_by_pkg {
        for (c, scored) in list {
            let Some((score, reason)) = scored else { continue };
            if Some(pi) == winning_pkg && winner_model.is_none() {
                winner_model = build_resolved_model(c, scored.as_ref(), &packages[pi], &inputs[pi]);
            } else {
                let why = if is_gone { format!("superseded by demolition claim ({reason})") } else { reason.clone() };
                alternatives.push(Alternative {
                    package: c.pkg_id.clone(),
                    feature_id: c.feature_id.clone(),
                    score: *score,
                    reason: why,
                });
            }
        }
    }
    alternatives.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.package.cmp(&b.package)));

    out_features.push(ResolvedFeature {
        id: unique_feature_id(primary, out_features),
        kind: primary.kind.clone(),
        at: primary.at,
        outline: outline_src.and_then(|c| c.outline.clone()),
        holes: outline_src.map_or_else(Vec::new, |c| c.holes.clone()),
        same: all_same.into_iter().collect(),
        gone: is_gone,
        claims,
        // It lies around the model it was made for.
        site: if is_gone { None } else { primary.site.clone() },
        model: winner_model,
        alternatives,
    });
}

fn unique_feature_id(c: &Candidate, existing: &[ResolvedFeature]) -> String {
    if !existing.iter().any(|f| f.id == c.feature_id) {
        c.feature_id.clone()
    } else {
        format!("{}/{}", c.pkg_id, c.feature_id)
    }
}

fn build_resolved_model(
    c: &Candidate,
    scored: Option<&(i64, String)>,
    meta: &PackageMeta,
    input: &PackageInput,
) -> Option<ResolvedModel> {
    let m = c.model.as_ref()?;
    let (score, reason) = scored?;
    Some(ResolvedModel {
        package: c.pkg_id.clone(),
        package_folder: input.folder.clone(),
        file: m.file.clone(),
        at: m.at,
        heading: m.heading,
        base: m.base.clone(),
        licence: m.licence.clone(),
        evidence: m.evidence.clone(),
        observed: m.observed.clone(),
        credit: meta.credit.clone(),
        project_url: meta.project_url.clone(),
        triangles: m.triangles.len(),
        min_y: m.min_y,
        max_y: m.max_y,
        score: *score,
        reason: reason.clone(),
    })
}

fn resolve_claims(members: &[&Candidate], forced_pkg: Option<&str>) -> BTreeMap<String, ResolvedClaim> {
    let mut out: BTreeMap<String, (i64, u64, ResolvedClaim)> = BTreeMap::new();
    for c in members {
        for cl in &c.claims {
            let mut rank = evidence_rank(&cl.evidence) * 10_000 + (date_rank(cl.observed.as_deref()) / 10_000);
            if forced_pkg == Some(c.pkg_id.as_str()) {
                rank += 1_000_000;
            }
            let tie = tie_hash(&c.pkg_id, &format!("{}:{}", c.feature_id, cl.property));
            let resolved = ResolvedClaim {
                property: cl.property.clone(),
                value: cl.value.clone(),
                evidence: cl.evidence.clone(),
                observed: cl.observed.clone(),
                package: c.pkg_id.clone(),
                source_name: cl.source_name.clone(),
                licence: cl.licence.clone(),
            };
            let replace = match out.get(&cl.property) {
                None => true,
                Some((best_rank, best_tie, _)) => (rank, tie) > (*best_rank, *best_tie),
            };
            if replace {
                out.insert(cl.property.clone(), (rank, tie, resolved));
            }
        }
    }
    out.into_iter().map(|(k, (_, _, v))| (k, v)).collect()
}

fn score_candidate_model(
    c: &Candidate,
    m: &CandidateModel,
    ref_outline_cand: Option<&Candidate>,
    ref_height: Option<f64>,
    forced_pkg: Option<&str>,
) -> (i64, String) {
    let mut score: i64 = evidence_rank(&m.evidence) * 100;
    let mut notes = vec![format!("evidence={}", m.evidence)];

    // 1. Footprint fit against reference outline (or own outline)
    let outline_holder = ref_outline_cand.or(Some(c)).filter(|h| h.outline.is_some());
    if let Some(holder) = outline_holder {
        let outline = holder.outline.as_ref().unwrap();
        let plane = Plane::new(holder.at[0], holder.at[1]);
        let rings = rings_in_plane(&plane, outline, &holder.holes);
        let [ox, oy] = plane.metres(m.at[0], m.at[1]);
        let (sin, cos) = m.heading.to_radians().sin_cos();
        let flat: Vec<[[f64; 2]; 3]> =
            m.triangles.iter().map(|t| t.map(|[x, _, z]| [ox + x * cos - z * sin, oy - x * sin - z * cos])).collect();
        let (cov, within) = triangle_ring_overlap(&flat, &rings);
        let [mw, ms, me, mn] = bounds(flat.iter().flatten().copied());
        let [rw, rs, re, rn] = bounds(rings[0].iter().copied());
        let offset_m = ((mw + me - rw - re) / 2.0).hypot((ms + mn - rs - rn) / 2.0);

        score += ((cov + within) * 150.0).round() as i64;
        notes.push(format!("fit={:.0}%/{:.0}%", cov * 100.0, within * 100.0));

        if cov < 0.75 || within < 0.65 {
            score -= 500;
            notes.push("poor outline overlap".into());
        }
        if offset_m > 2.0 {
            let pen = ((offset_m - 2.0) * 80.0).round() as i64;
            score -= pen;
            notes.push(format!("offset={offset_m:.1}m"));
        }
    }

    // 2. Height fit against independent reference claim
    if let Some(h) = ref_height {
        let tol = (h * 0.10).max(2.0);
        let diff = (m.max_y - h).abs();
        if diff > tol {
            score -= 600;
            notes.push(format!("height {:.1}m != ref {:.1}m", m.max_y, h));
        } else {
            score += 60;
        }
    }

    // 3. Date & reasonable triangle detail
    if let Some(obs) = &m.observed {
        score += (date_rank(Some(obs)) / 1_000_000).clamp(0, 40);
    }
    score += (m.triangles.len().min(50_000) / 1_000) as i64;

    // 4. Human decision override
    if forced_pkg == Some(c.pkg_id.as_str()) {
        score += 1_000_000;
        notes.insert(0, "selected by human decision".into());
    }

    (score, notes.join(", "))
}

fn evidence_rank(ev: &str) -> i64 {
    match ev {
        "surveyed" => 6,
        "measured" => 5,
        "mapped" => 4,
        "observed" => 3,
        "inferred" => 2,
        "invented" => 1,
        _ => 0,
    }
}

fn date_rank(date: Option<&str>) -> i64 {
    let Some(s) = date else { return 0 };
    let mut parts = s.split('-');
    let y: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let m: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    let d: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    y * 10_000 + m * 100 + d
}

fn tie_hash(pkg: &str, feat: &str) -> u64 {
    fnv1a64(format!("{pkg}\0{feat}").as_bytes())
}

fn read_manifest(pkg_id: &str, folder: &Path) -> Result<(PackageMeta, BTreeMap<String, SourceMeta>), String> {
    let bytes = fs::read(folder.join("manifest.json")).map_err(|e| format!("{pkg_id}/manifest.json: {e}"))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{pkg_id}/manifest.json: {e}"))?;
    let meta = PackageMeta {
        id: pkg_id.to_owned(),
        project_name: v["project"]["name"].as_str().unwrap_or(pkg_id).to_owned(),
        project_url: v["project"]["url"].as_str().unwrap_or_default().to_owned(),
        credit: v["project"]["credit"].as_str().unwrap_or(pkg_id).to_owned(),
        licence: v["confirmed"]["licence"].as_str().unwrap_or("CC-BY-4.0").to_owned(),
    };
    let mut sources = BTreeMap::new();
    for s in v["sources"].as_array().into_iter().flatten() {
        let id = s["id"].as_str().unwrap_or_default().to_owned();
        sources.insert(
            id,
            SourceMeta {
                name: s["name"].as_str().unwrap_or_default().to_owned(),
                licence: s["licence"].as_str().unwrap_or_default().to_owned(),
                own: s["own"] == true,
            },
        );
    }
    Ok((meta, sources))
}

fn read_candidates(
    pkg_idx: usize,
    input: &PackageInput,
    sources: &BTreeMap<String, SourceMeta>,
) -> Result<Vec<Candidate>, String> {
    let (pkg_id, folder) = (input.id.as_str(), input.folder.as_path());
    let file = File::open(folder.join("features.jsonl")).map_err(|e| format!("{pkg_id}/features.jsonl: {e}"))?;
    let mut out = Vec::new();
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| format!("{pkg_id}/features.jsonl: {e}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line).map_err(|e| format!("{pkg_id}/features.jsonl: {e}"))?;
        let feature_id = v["id"].as_str().unwrap_or_default().to_owned();
        let kind = v["kind"].as_str().unwrap_or("other").to_owned();
        let at = parse_place(&v["at"]).ok_or_else(|| format!("{pkg_id}:{feature_id}: bad at"))?;
        let outline = v.get("outline").and_then(parse_ring);
        let holes = v
            .get("holes")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(parse_ring).collect())
            .unwrap_or_default();
        let outline_own = v["outline_source"].as_str().and_then(|id| sources.get(id)).is_none_or(|s| s.own);
        let same = v
            .get("same")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).map(ToOwned::to_owned).collect())
            .unwrap_or_default();

        let mut claims = Vec::new();
        for cl in v["claims"].as_array().into_iter().flatten() {
            let sid = cl["source"].as_str().unwrap_or_default().to_owned();
            let sm = sources.get(&sid);
            claims.push(CandidateClaim {
                property: cl["property"].as_str().unwrap_or_default().to_owned(),
                value: cl["value"].clone(),
                evidence: cl["evidence"].as_str().unwrap_or_default().to_owned(),
                observed: cl["observed"].as_str().map(ToOwned::to_owned),
                own_source: sm.is_none_or(|s| s.own),
                source_name: sm.map_or_else(|| sid.clone(), |s| s.name.clone()),
                licence: sm.map_or_else(String::new, |s| s.licence.clone()),
            });
        }

        let model = if let Some(mv) = v.get("model") {
            let rel_file = mv["file"].as_str().unwrap_or_default().to_owned();
            let bytes = fs::read(folder.join(&rel_file)).map_err(|e| format!("{pkg_id}/{rel_file}: {e}"))?;
            let shape = glb::read(&bytes, MAX_TRIANGLES).map_err(|e| format!("{pkg_id}/{rel_file}: {e}"))?;
            let (min_y, max_y) = shape
                .triangles
                .iter()
                .flatten()
                .map(|p| p[1])
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| (lo.min(y), hi.max(y)));
            let base = if mv["base"] == "ground" {
                ModelBase::Ground
            } else {
                ModelBase::SeaLevel {
                    height: mv["base"]["height"].as_f64().unwrap_or(0.0),
                    datum: mv["base"]["datum"].as_str().unwrap_or("LN02").to_owned(),
                }
            };
            Some(CandidateModel {
                file: rel_file,
                at: parse_place(&mv["at"]).unwrap_or(at),
                heading: mv["heading"].as_f64().unwrap_or(0.0),
                base,
                licence: mv["licence"].as_str().unwrap_or("CC-BY-4.0").to_owned(),
                evidence: mv["evidence"].as_str().unwrap_or("inferred").to_owned(),
                observed: mv["observed"].as_str().map(ToOwned::to_owned),
                triangles: shape.triangles,
                min_y,
                max_y,
            })
        } else {
            None
        };

        out.push(Candidate {
            pkg_idx,
            pkg_id: pkg_id.to_owned(),
            feature_id,
            kind,
            at,
            outline,
            holes,
            outline_own,
            same,
            claims,
            model,
            site: v.get("site").filter(|_| input.ours).map(|site| ResolvedSite {
                package: pkg_id.to_owned(),
                package_folder: folder.to_path_buf(),
                value: site.clone(),
            }),
        });
    }
    Ok(out)
}

fn parse_place(v: &Value) -> Option<[f64; 2]> {
    let [lat, lon] = v.as_array()?.as_slice() else { return None };
    Some([lat.as_f64()?, lon.as_f64()?])
}

fn parse_ring(v: &Value) -> Option<Vec<[f64; 2]>> {
    v.as_array()?.iter().map(parse_place).collect()
}

fn rings_in_plane(plane: &Plane, outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) -> Vec<Vec<[f64; 2]>> {
    let mut rings = Vec::with_capacity(1 + holes.len());
    rings.push(outer.iter().map(|&[la, lo]| plane.metres(la, lo)).collect());
    for h in holes {
        rings.push(h.iter().map(|&[la, lo]| plane.metres(la, lo)).collect());
    }
    rings
}

fn in_rings(pt: [f64; 2], rings: &[Vec<[f64; 2]>]) -> bool {
    inside(pt, &rings[0]) && !rings[1..].iter().any(|h| inside(pt, h))
}

fn polygon_overlap(a: &[Vec<[f64; 2]>], b: &[Vec<[f64; 2]>]) -> (f64, f64) {
    const N: usize = 64;
    let [x0, y0, x1, y1] = bounds(a[0].iter().chain(b[0].iter()).copied());
    let span = (x1 - x0).max(y1 - y0);
    if span <= 1e-6 {
        return (0.0, 0.0);
    }
    let step = span / N as f64;
    let (mut ca, mut cb, mut both) = (0usize, 0usize, 0usize);
    for j in 0..N {
        let y = y0 + (j as f64 + 0.5) * step;
        for i in 0..N {
            let pt = [x0 + (i as f64 + 0.5) * step, y];
            let ia = in_rings(pt, a);
            let ib = in_rings(pt, b);
            ca += usize::from(ia);
            cb += usize::from(ib);
            both += usize::from(ia && ib);
        }
    }
    let share = |n: usize| if n == 0 { 0.0 } else { both as f64 / n as f64 };
    (share(ca), share(cb))
}

fn triangle_ring_overlap(model: &[[[f64; 2]; 3]], rings: &[Vec<[f64; 2]>]) -> (f64, f64) {
    const N: usize = 96;
    let [x0, y0, x1, y1] = bounds(rings[0].iter().chain(model.iter().flatten()).copied());
    let span = (x1 - x0).max(y1 - y0);
    if span <= 1e-6 {
        return (0.0, 0.0);
    }
    let step = span / N as f64;
    let cell = |v: f64, from: f64| (((v - from) / step) as usize).min(N - 1);
    let middle = |i: usize, j: usize| [x0 + (i as f64 + 0.5) * step, y0 + (j as f64 + 0.5) * step];
    let mut roof = vec![false; N * N];
    for t in model.iter().filter(|t| area(*t).abs() > 1e-9) {
        let [w, s, e, n] = bounds(*t);
        for j in cell(s, y0)..=cell(n, y0) {
            for i in cell(w, x0)..=cell(e, x0) {
                roof[j * N + i] = roof[j * N + i] || inside(middle(i, j), t);
            }
        }
    }
    let (mut both, mut outline, mut own) = (0usize, 0usize, 0usize);
    for (k, under) in roof.into_iter().enumerate() {
        let at = middle(k % N, k / N);
        let wanted = in_rings(at, rings);
        outline += usize::from(wanted);
        own += usize::from(under);
        both += usize::from(wanted && under);
    }
    let share = |of: usize| if of == 0 { 0.0 } else { both as f64 / of as f64 };
    (share(outline), share(own))
}
