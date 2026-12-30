//! Regions that stand on the map whatever the packages say: the files under
//! `regions/` with `publish = true`. Packages inside one add to it.
use crate::geo::{unit, unit_range};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use toml::{Table, Value};

#[derive(Clone, Debug)]
pub struct Standing {
    pub id: String,
    /// The z14 tiles its bounds touch: west, north, east, south.
    pub tiles: [u32; 4],
    pub parts: usize,
    file: Table,
}

fn list(v: Option<&Value>) -> Vec<&Table> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_table).collect(),
        Some(Value::Table(t)) => vec![t],
        _ => vec![],
    }
}

/// Reads them all, sorted by ID. No two may share a tile.
pub fn read(root: &Path) -> Result<Vec<Standing>, String> {
    let mut out = vec![];
    let folder = |p: &Path| fs::read_dir(p).map_err(|e| format!("{}: {e}", p.display()));
    for country in folder(root)? {
        let country = country.map_err(|e| e.to_string())?.path();
        if !country.is_dir() {
            continue;
        }
        for file in folder(&country)? {
            let path = file.map_err(|e| e.to_string())?.path();
            if path.extension().is_none_or(|e| e != "toml") {
                continue;
            }
            let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
            let file: Table = fs::read_to_string(&path).map_err(|e| at(&e))?.parse().map_err(|e| at(&e))?;
            if file.get("publish").and_then(Value::as_bool) == Some(true) {
                out.push(Standing::parse(file).map_err(|e| at(&e))?);
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    for (i, a) in out.iter().enumerate() {
        if let Some(b) = out[..i].iter().find(|b| a.overlaps(b.tiles)) {
            return Err(format!("{} and {} share tiles", b.id, a.id));
        }
    }
    Ok(out)
}

impl Standing {
    fn parse(file: Table) -> Result<Self, String> {
        let id = file.get("id").and_then(Value::as_str).ok_or("no id")?.to_owned();
        let edges: Vec<f64> =
            file.get("bbox").and_then(Value::as_array).into_iter().flatten().filter_map(number).collect();
        let [west, south, east, north] = edges[..] else { return Err("a published region needs a bbox".into()) };
        let parts =
            file.get("parts").and_then(Value::as_integer).map_or(Ok(1), usize::try_from).map_err(|e| e.to_string())?;
        if list(file.get("osm")).is_empty() {
            return Err("no osm extract".into());
        }
        Ok(Self { id, tiles: unit_range([west, south, east, north]), parts: parts.max(1), file })
    }

    pub fn holds(&self, at: [f64; 2]) -> bool {
        let ([x, y], [west, north, east, south]) = (unit(at[0], at[1]), self.tiles);
        (west..=east).contains(&x) && (north..=south).contains(&y)
    }

    pub fn overlaps(&self, [west, north, east, south]: [u32; 4]) -> bool {
        let [w, n, e, s] = self.tiles;
        w <= east && west <= e && n <= south && north <= s
    }

    /// Its extracts in today's edition. The files pin a day for builds by hand.
    pub fn extracts(&self) -> Vec<String> {
        list(self.file.get("osm")).iter().filter_map(|t| t.get("url")?.as_str()).map(latest).collect()
    }

    /// The region file for this build: with today's extracts and our overlay.
    pub fn text(&self, md5s: &BTreeMap<String, String>, overlay: (&str, &str)) -> Result<String, String> {
        let mut file = self.file.clone();
        let entry = |url: &str, md5: &str| {
            Value::Table(Table::from_iter([("url".to_owned(), url.into()), ("md5".to_owned(), md5.into())]))
        };
        let mut osm = vec![];
        for url in self.extracts() {
            let md5 = md5s.get(&url).ok_or_else(|| format!("missing MD5 checksum for {url}"))?;
            osm.push(entry(&url, md5));
        }
        osm.push(entry(overlay.0, overlay.1));
        file.insert("osm".into(), Value::Array(osm));
        toml::to_string(&file).map_err(|e| format!("{}: {e}", self.id))
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_float().or_else(|| v.as_integer().map(|n| n as f64))
}

/// `…/switzerland-261226.osm.pbf` is one day's, `…-latest.osm.pbf` the newest.
fn latest(url: &str) -> String {
    let day = |s: &str| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit());
    match url.strip_suffix(".osm.pbf").and_then(|u| u.rsplit_once('-')) {
        Some((name, date)) if day(date) => format!("{name}-latest.osm.pbf"),
        _ => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str =
        "id = \"ch-a\"\nname = \"A\"\ncountry = \"CH\"\nparts = 12\npublish = true\nstart = [46.0, 8.95, 60.0]\n\
        bbox = [8.765, 45.815, 9.095, 46.10]\n[[osm]]\nurl = \"https://x/switzerland-261226.osm.pbf\"\nmd5 = \"0\"\n";

    #[test]
    fn a_standing_region_takes_todays_extracts_and_the_overlay() {
        let r = Standing::parse(FILE.parse().unwrap()).unwrap();
        assert_eq!(((r.tiles[2] - r.tiles[0] + 1) * (r.tiles[3] - r.tiles[1] + 1), r.parts), (304, 12));
        assert!(r.holds([46.0, 8.95]) && !r.holds([47.37, 8.54]));
        let url = "https://x/switzerland-latest.osm.pbf";
        assert_eq!(r.extracts(), [url]);
        assert!(r.text(&BTreeMap::new(), ("o", "1")).is_err());
        let text = r.text(&BTreeMap::from([(url.to_owned(), "abc".to_owned())]), ("https://o", "1")).unwrap();
        assert!(
            text.contains("publish = true") && text.contains("md5 = \"abc\"") && text.contains("https://o"),
            "{text}"
        );
        assert!(!text.contains("261226"));
    }

    #[test]
    fn two_standing_regions_may_not_share_a_tile() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("ch")).unwrap();
        fs::write(root.path().join("ch/a.toml"), FILE).unwrap();
        assert_eq!(read(root.path()).unwrap().len(), 1);
        fs::write(root.path().join("ch/b.toml"), FILE.replace("ch-a", "ch-b")).unwrap();
        assert!(read(root.path()).unwrap_err().contains("share tiles"));
        fs::write(root.path().join("ch/b.toml"), FILE.replace("ch-a", "ch-b").replace("publish = true", "")).unwrap();
        assert_eq!(read(root.path()).unwrap().len(), 1, "a region that isn't published is nobody's business");
    }
}
