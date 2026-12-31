//! Which object a link means.
//!
//! An object's id is that of its feature, which its author keeps:
//! `it/ven/venezia/palazzo-ducale`. Links may say less, and older ones do:
//! they had the last part alone, numbered where several objects share it.

/// Text without its case and accents.
pub fn plain(text: &str) -> String {
    text.to_lowercase().replace('ü', "u").replace('ö', "o").replace('ä', "a").replace(['é', 'è'], "e")
}

/// The one of `ids` that `asked` names, exactly or else loosely.
pub fn find(ids: &[String], asked: &str) -> Option<usize> {
    if let Some(exact) = ids.iter().position(|id| id == asked) {
        return Some(exact);
    }
    let loose = |text: &str| plain(text.trim_matches('/')).replace([' ', '_'], "-");
    let asked = loose(asked);
    if asked.is_empty() {
        return None;
    }
    // By id, as the numbers of older links counted.
    let mut all: Vec<(String, usize)> = ids.iter().enumerate().map(|(i, id)| (loose(id), i)).collect();
    all.sort();
    let nth = |end: &str, n: usize| {
        let ends = |id: &str| id.strip_suffix(end).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'));
        all.iter().filter(|(id, _)| ends(id)).nth(n).map(|(_, i)| *i)
    };
    let numbered = || {
        let (name, n) = asked.rsplit_once('-')?;
        let n = n.parse::<usize>().ok().filter(|n| *n >= 2)?;
        nth(name, n - 1)
    };
    // Its region was renamed. Never by the name alone: that may be in another town.
    let moved = || {
        let (name, _) = asked.rmatch_indices('/').nth(1)?;
        nth(&asked[name + 1..], 0)
    };
    nth(&asked, 0).or_else(numbered).or_else(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(asked: &str) -> Option<&'static str> {
        // In the order of the page, which is not that of the ids.
        const IDS: [&str; 6] = [
            "it/ven/venezia/palazzo-ducale",
            "it/lig/genova/palazzo-ducale",
            "ch/zh/zurich/landesmuseum",
            "ch/motorways/viadotto-24789815",
            "ch/zh/zurich/haus-2",
            "Rathaus Süd",
        ];
        find(&IDS.map(str::to_owned), asked).map(|i| IDS[i])
    }

    #[test]
    fn every_id_opens_its_own_object() {
        for id in ["it/ven/venezia/palazzo-ducale", "it/lig/genova/palazzo-ducale", "Rathaus Süd"] {
            assert_eq!(found(id), Some(id));
        }
    }

    #[test]
    fn older_links_open_what_they_did() {
        assert_eq!(found("landesmuseum"), Some("ch/zh/zurich/landesmuseum"));
        assert_eq!(found("palazzo-ducale"), Some("it/lig/genova/palazzo-ducale"));
        assert_eq!(found("palazzo-ducale-2"), Some("it/ven/venezia/palazzo-ducale"));
        // These numbers are part of the name.
        assert_eq!(found("viadotto-24789815"), Some("ch/motorways/viadotto-24789815"));
        assert_eq!(found("haus-2"), Some("ch/zh/zurich/haus-2"));
    }

    #[test]
    fn less_or_slightly_different_is_enough() {
        assert_eq!(found("venezia/palazzo-ducale"), Some("it/ven/venezia/palazzo-ducale"));
        assert_eq!(found("Venezia/Palazzo_Ducale/"), Some("it/ven/venezia/palazzo-ducale"));
        assert_eq!(found("it/veneto/venezia/palazzo-ducale"), Some("it/ven/venezia/palazzo-ducale"));
        assert_eq!(found("rathaus-sud"), Some("Rathaus Süd"));
    }

    #[test]
    fn a_link_never_opens_something_else() {
        for asked in ["", "/", "-2", "ducale", "palazzo-ducale-3", "palazzo-ducale-0", "it/laz/roma/palazzo-ducale"] {
            assert_eq!(found(asked), None, "{asked}");
        }
    }
}
