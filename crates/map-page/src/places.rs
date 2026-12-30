//! Sorted, country-grouped list of places for the interactive map picker.
//!
//! Kept free of `web-sys` so all sorting, merging, country detection and
//! search filtering are tested directly on the host.
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceItem {
    /// Slug without country prefix (e.g. `"zurich"`, `"roma"`).
    pub id: String,
    pub name: String,
    /// ISO-3166-1 alpha-2 uppercase country code (e.g. `"CH"`, `"IT"`).
    pub country: String,
    pub link: String,
    pub landmark: String,
    pub objects: u32,
}

/// ASCII case- and diacritic-folded sort/search key (`Zürich` -> `zurich`).
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let folded = match ch {
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'Ç' | 'ç' => 'c',
            'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => 'e',
            'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
            'Ñ' | 'ñ' => 'n',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => 'u',
            'Ý' | 'Ÿ' | 'ý' | 'ÿ' => 'y',
            'ß' => {
                out.push_str("ss");
                continue;
            }
            c => c.to_ascii_lowercase(),
        };
        out.push(folded);
    }
    out
}

/// English display name for an ISO-2 country code.
pub fn country_name(code: &str) -> String {
    match code.to_ascii_uppercase().as_str() {
        "AT" => "Austria".into(),
        "AU" => "Australia".into(),
        "BE" => "Belgium".into(),
        "BR" => "Brazil".into(),
        "CA" => "Canada".into(),
        "CH" => "Switzerland".into(),
        "CN" => "China".into(),
        "CZ" => "Czechia".into(),
        "DE" => "Germany".into(),
        "DK" => "Denmark".into(),
        "ES" => "Spain".into(),
        "FI" => "Finland".into(),
        "FR" => "France".into(),
        "GB" | "UK" => "United Kingdom".into(),
        "GR" => "Greece".into(),
        "HR" => "Croatia".into(),
        "HU" => "Hungary".into(),
        "IE" => "Ireland".into(),
        "IT" => "Italy".into(),
        "JP" => "Japan".into(),
        "KR" => "South Korea".into(),
        "LI" => "Liechtenstein".into(),
        "LU" => "Luxembourg".into(),
        "NL" => "Netherlands".into(),
        "NO" => "Norway".into(),
        "NZ" => "New Zealand".into(),
        "PL" => "Poland".into(),
        "PT" => "Portugal".into(),
        "SE" => "Sweden".into(),
        "SI" => "Slovenia".into(),
        "SK" => "Slovakia".into(),
        "US" => "United States".into(),
        "" => "Other".into(),
        other => other.to_owned(),
    }
}

/// Splits `"ch-interlaken"` into `("CH", "interlaken")`.
pub fn split_region_id(id: &str) -> (String, String) {
    if let Some((cc, rest)) = id.split_once('-') {
        if cc.len() == 2 && cc.bytes().all(|b| b.is_ascii_alphabetic()) && !rest.is_empty() {
            return (cc.to_ascii_uppercase(), rest.to_ascii_lowercase());
        }
    }
    (String::new(), id.to_ascii_lowercase())
}

/// Combines curated site places (with landmark viewpoints & object counts) with
/// snapshot regions, deduplicating by town slug and sorting alphabetically.
pub fn merge(mut curated: Vec<PlaceItem>, regions: &[(String, String, String)]) -> Vec<PlaceItem> {
    let mut seen: HashSet<String> = curated.iter().map(|p| p.id.to_ascii_lowercase()).collect();
    for (id, name, link) in regions {
        let (cc, slug) = split_region_id(id);
        if seen.contains(&slug) {
            continue;
        }
        seen.insert(slug.clone());
        curated.push(PlaceItem {
            id: slug,
            name: name.clone(),
            country: cc,
            link: link.clone(),
            landmark: String::new(),
            objects: 0,
        });
    }
    curated.sort_by(|a, b| fold(&a.name).cmp(&fold(&b.name)).then_with(|| a.id.cmp(&b.id)));
    curated
}

/// Distinct countries sorted alphabetically by display name: `(code, name, count)`.
pub fn countries(places: &[PlaceItem]) -> Vec<(String, String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for p in places {
        *counts.entry(p.country.to_ascii_uppercase()).or_default() += 1;
    }
    let mut out: Vec<_> = counts.into_iter().map(|(code, n)| (code.clone(), country_name(&code), n)).collect();
    out.sort_by(|a, b| fold(&a.1).cmp(&fold(&b.1)));
    out
}

/// Places matching an optional country code and search query, preserving alphabetical order.
pub fn filter<'a>(places: &'a [PlaceItem], country: Option<&str>, query: &str) -> Vec<&'a PlaceItem> {
    let needle = fold(query.trim());
    places
        .iter()
        .filter(|p| country.is_none_or(|c| p.country.eq_ignore_ascii_case(c)))
        .filter(|p| {
            needle.is_empty()
                || fold(&p.name).contains(&needle)
                || fold(&p.landmark).contains(&needle)
                || fold(&country_name(&p.country)).contains(&needle)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, name: &str, cc: &str, landmark: &str, objects: u32) -> PlaceItem {
        PlaceItem {
            id: id.into(),
            name: name.into(),
            country: cc.into(),
            link: "#1,2,3".into(),
            landmark: landmark.into(),
            objects,
        }
    }

    #[test]
    fn merges_deduplicates_and_sorts_diacritics_cleanly() {
        let curated = vec![
            item("zurich", "Zürich", "CH", "Zürich HB", 73),
            item("zermatt", "Zermatt", "CH", "Hinterdorfstrasse 7", 6),
            item("bettingen", "Bettingen", "CH", "St. Chrischona", 1),
            item("roma", "Roma", "IT", "Colosseo", 1),
        ];
        let regions = vec![
            ("ch-zurich".into(), "Zürich".into(), "#0,0,-".into()),
            ("de-bettingen".into(), "Bettingen".into(), "#0,0,-".into()),
            ("ch-ticino-south".into(), "Southern Ticino".into(), "#46,8.95,-".into()),
            ("it-firenze".into(), "Firenze".into(), "#43.77,11.25,-".into()),
        ];
        let merged = merge(curated, &regions);
        let names: Vec<_> = merged.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Bettingen", "Firenze", "Roma", "Southern Ticino", "Zermatt", "Zürich"]);
        // Curated Bettingen (CH) wins over border region de-bettingen.
        assert_eq!(merged[0].country, "CH");
        assert_eq!(merged[0].link, "#1,2,3");
        // Snapshot-only Firenze gets IT from its prefix.
        assert_eq!(merged[1].country, "IT");
    }

    #[test]
    fn groups_and_filters_by_country_and_search() {
        let places = vec![
            item("basel", "Basel", "CH", "Claraturm", 23),
            item("roma", "Roma", "IT", "Colosseo", 1),
            item("zurich", "Zürich", "CH", "Grossmünster", 73),
        ];
        assert_eq!(countries(&places), vec![("IT".into(), "Italy".into(), 1), ("CH".into(), "Switzerland".into(), 2)]);
        assert_eq!(filter(&places, Some("IT"), "").len(), 1);
        assert_eq!(filter(&places, None, "zurich").len(), 1);
        assert_eq!(filter(&places, None, "colosseo")[0].id, "roma");
        assert_eq!(filter(&places, Some("CH"), "colosseo").len(), 0);
    }
}
