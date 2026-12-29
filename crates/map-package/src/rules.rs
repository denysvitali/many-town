//! What a package may say. PROMPT.md explains it to agents.
use regex_lite::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub const FORMAT: u64 = 1;

pub const EVIDENCE: [&str; 6] = ["surveyed", "measured", "mapped", "observed", "inferred", "invented"];
pub const KINDS: [&str; 8] = ["building", "bridge", "wall", "tree", "furniture", "street", "area", "other"];
pub const ROOFS: [&str; 8] = ["flat", "gabled", "hipped", "pyramidal", "dome", "round", "skillion", "mansard"];

pub enum Good {
    Text,
    Colour,
    Material,
    Roof,
    True,
    Number(f64, f64),
    Whole(i64, i64),
}

impl Good {
    pub fn accepts(&self, v: &Value) -> bool {
        match self {
            Good::Text => v.as_str().is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 200),
            Good::Colour => v.as_str().is_some_and(|s| {
                s.strip_prefix('#').is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            }),
            Good::Material => v.as_str().is_some_and(is_material),
            Good::Roof => v.as_str().is_some_and(|s| ROOFS.contains(&s)),
            Good::True => v == &Value::Bool(true),
            Good::Number(from, to) => v.as_f64().is_some_and(|n| (*from..=*to).contains(&n)),
            Good::Whole(from, to) => v.as_i64().is_some_and(|n| (*from..=*to).contains(&n)),
        }
    }
}

/// Property, what a good value is in words, and the test.
pub const PROPERTIES: [(&str, &str, Good); 14] = [
    ("name", "a text", Good::Text),
    ("height", "metres from the lowest ground to the top, 0 to 1000", Good::Number(0.0, 1000.0)),
    ("levels", "storeys, 0 to 200", Good::Number(0.0, 200.0)),
    ("roof.shape", "flat, gabled, hipped, pyramidal, dome, round, skillion or mansard", Good::Roof),
    ("roof.colour", "#rrggbb", Good::Colour),
    ("roof.material", "a shared material", Good::Material),
    ("wall.colour", "#rrggbb", Good::Colour),
    ("wall.material", "a shared material", Good::Material),
    ("ground.use", "a text such as shop or cafe", Good::Text),
    ("built", "a year", Good::Whole(-5000, 2100)),
    ("gone", "true, if it no longer stands", Good::True),
    ("lanes", "1 to 30", Good::Whole(1, 30)),
    ("width", "metres, 0 to 200", Good::Number(0.0, 200.0)),
    ("species", "a scientific name", Good::Text),
];

pub const MATERIALS: [(&str, &str); 27] = [
    ("brick", "fired bricks in courses"),
    ("stone", "cut blocks"),
    ("rubble", "rough, unequal stones"),
    ("marble", "polished stone with veins"),
    ("plaster", "render or stucco, painted"),
    ("concrete", "cast"),
    ("formwork", "concrete with the marks of boards"),
    ("metal", "sheet or frame"),
    ("timber", "planks and beams"),
    ("glass", "clear, with rooms behind"),
    ("frosted", "glass that only lets light through"),
    ("tiles", "ceramic on a wall"),
    ("terracotta", "fired clay shaped for a wall"),
    ("roof-tiles", "clay tiles"),
    ("slate", "thin stone shingles"),
    ("shingles", "wooden, on a roof or wall"),
    ("membrane", "flat roofs"),
    ("thatch", "straw or reed"),
    ("fabric", "awnings and sails"),
    ("asphalt", "streets"),
    ("paving", "slabs and setts"),
    ("gravel", "loose stones"),
    ("grass", "lawn"),
    ("soil", "earth"),
    ("water", "any surface of it"),
    ("paint", "markings and murals"),
    ("lamp", "gives light at night"),
];

pub fn is_material(name: &str) -> bool {
    MATERIALS.iter().any(|(known, _)| *known == name)
}

/// Licences by SPDX name: what they may cover.
pub const MODEL_LICENCES: [&str; 2] = ["CC0-1.0", "CC-BY-4.0"];
pub const CLAIM_LICENCES: [&str; 6] =
    ["CC0-1.0", "CC-BY-4.0", "ODbL-1.0", "CDLA-Permissive-2.0", "PDDL-1.0", "public-domain"];

/// Open national terms: accepted with a link, then read by a person.
pub fn is_other_licence(name: &str) -> bool {
    name.strip_prefix("LicenseRef-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
}

/// Why a source can't be used, if its name or address says so.
pub fn closed(source: &str) -> Option<&'static str> {
    static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            (r"\bgoogle\b|street ?view|\bgmaps\b", "Google Maps, Earth and Street View may not be used as a source, not even to look and copy"),
            (r"\b(bing|virtual ?earth)\b", "Bing imagery may not be used as a source here"),
            (r"\bapple (maps|look ?around)\b", "Apple Maps may not be used as a source"),
            (r"\byandex\b", "Yandex Maps may not be used as a source"),
            (r"\b(sketchfab|turbosquid|cgtrader|quixel|megascans|fab\.com)\b", "models and textures from a marketplace stay out unless they are CC0 or CC BY and their author is the source"),
        ]
        .map(|(rule, why)| (Regex::new(&format!("(?i){rule}")).expect("a valid rule"), why))
        .into()
    });
    // Google's only open data set here.
    static OPEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bgoogle('s)? open[ -]?buildings\b").expect("a valid rule"));
    let rest = OPEN.replace_all(source, "");
    RULES.iter().find(|(rule, _)| rule.is_match(&rest)).map(|(_, why)| *why)
}

pub const MAX_FEATURES: usize = 200_000;
pub const MAX_LINE: usize = 1_000_000;
pub const MAX_MANIFEST: u64 = 1_000_000;
pub const MAX_MODEL: u64 = 20_000_000;
pub const MAX_TRIANGLES: usize = 260_000;
pub const MAX_TOTAL: u64 = 500_000_000;
