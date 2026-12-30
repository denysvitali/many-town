//! `site`: how a pool, a pitch, a quay or the ground around a building is
//! laid out, in the words of proto/fsdviz/map/v1/landmarks.proto.
//!
//! It goes straight to the compiler, which stops at values that make no sense.
//! One bad package would keep everybody's map from being built, so the plan
//! takes a site from our own repositories only.
//!
//! Colours are "#rrggbb", and a model is `"file": "models/….glb"`.
use serde_json::Value;
use std::fmt::Write as _;

const KINDS: [&str; 4] = ["pool", "pitch", "grounds", "promenade"];
const BUILDING: [&str; 2] = ["paved", "canopy"];
const DEPTH: usize = 6;

fn colour(s: &str) -> Option<&str> {
    s.strip_prefix('#').filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn constant(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_uppercase()) && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
}

/// What a check without the compiler can say. Returns the models it uses.
pub fn check(site: &Value) -> Result<Vec<String>, String> {
    let parts = site.as_object().filter(|s| !s.is_empty()).ok_or("\"site\" is an object")?;
    let known = |k: &str| k == "layout" || KINDS.contains(&k) || BUILDING.contains(&k);
    if let Some(odd) = parts.keys().find(|k| !known(k)) {
        return Err(format!("\"site\" doesn't know \"{odd}\""));
    }
    let kinds = parts.keys().filter(|k| KINDS.contains(&k.as_str())).count();
    let building = parts.keys().any(|k| BUILDING.contains(&k.as_str()));
    if kinds > 1 || kinds == 1 && building {
        return Err("\"site\" is one thing: a pool, a pitch, grounds, a promenade or what goes with a building".into());
    }
    let mut files = vec![];
    walk(site, "site", DEPTH, &mut files)?;
    Ok(files)
}

fn walk(v: &Value, key: &str, depth: usize, files: &mut Vec<String>) -> Result<(), String> {
    match v {
        _ if depth == 0 => Err("\"site\" is nested too deep".into()),
        Value::Object(o) => o.iter().try_for_each(|(k, v)| {
            if !word(k) {
                return Err(format!("\"site\" has an odd name in \"{key}\""));
            }
            walk(v, k, depth - 1, files)
        }),
        Value::Array(a) => a.iter().try_for_each(|v| match v {
            Value::Array(_) => Err(format!("\"site\": \"{key}\" is a list of lists")),
            _ => walk(v, key, depth, files),
        }),
        Value::String(s) if key == "file" => {
            files.push(s.clone());
            Ok(())
        }
        Value::String(s) if colour(s).is_some() || constant(s) || key == "sport" && word(s) => Ok(()),
        Value::Number(_) | Value::Bool(_) => Ok(()),
        _ => Err(format!("\"site\": \"{key}\" has a value that nothing reads")),
    }
}

/// The kind of place, or None if it only adds to a building's own model.
pub fn kind(site: &Value) -> Option<&'static str> {
    KINDS.into_iter().find(|k| site.get(k).is_some())
}

/// The body of a message as protobuf text. `model` turns the path of a GLB
/// into that of its OBJ, `shape` stores a pool's or pitch's fittings.
pub fn text(v: &Value, model: &mut impl FnMut(&str) -> Result<String, String>) -> Result<String, String> {
    let mut out = String::new();
    for (key, v) in v.as_object().into_iter().flatten() {
        let all = match v {
            // Repeated messages are written one by one, repeated numbers too.
            Value::Array(a) => a.as_slice(),
            one => std::slice::from_ref(one),
        };
        for v in all {
            match v {
                Value::Object(_) => write!(out, "{key} {{ {}}} ", text(v, model)?),
                Value::String(s) if key == "file" => write!(out, "obj: {:?} ", model(s)?),
                Value::String(s) => match colour(s) {
                    Some(c) => write!(out, "{key}: 0x{c} "),
                    None if constant(s) => write!(out, "{key}: {s} "),
                    None => write!(out, "{key}: {s:?} "),
                },
                other => write!(out, "{key}: {other} "),
            }
            .expect("writing to a string");
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_site_becomes_the_compilers_text() {
        let site = json!({
            "pool": { "area": 1225, "rgb": "#2485b2", "apron": [-35, -28.5, 31, 18.8], "deck_finish": "FINISH_HERRINGBONE" },
            "layout": { "props": [{ "file": "models/a.glb", "surface": "SAND", "at": [{ "x": 1 }, {}] }] }
        });
        assert_eq!(check(&site).unwrap(), ["models/a.glb"]);
        assert_eq!(kind(&site), Some("pool"));
        let mut model = |f: &str| Ok(f.replace("glb", "obj"));
        let pool = text(&site["pool"], &mut model).unwrap();
        assert!(pool.contains("rgb: 0x2485b2") && pool.contains("apron: -35 apron: -28.5"), "{pool}");
        assert!(pool.contains("deck_finish: FINISH_HERRINGBONE"), "{pool}");
        let layout = text(&site["layout"], &mut model).unwrap();
        assert!(layout.contains("at { x: 1 } at { }") && layout.contains("obj: \"models/a.obj\""), "{layout}");
    }

    #[test]
    fn nothing_but_known_words_numbers_and_colours_gets_through() {
        for bad in [
            json!([]),
            json!({}),
            json!({ "poi": {} }),
            json!({ "pool": {}, "pitch": {} }),
            json!({ "pool": {}, "paved": true }),
            json!({ "pool": { "rgb": "} poi {" } }),
            json!({ "pool": { "a: 1 } b": 1 } }),
            json!({ "pool": { "rgb": null } }),
            json!({ "pool": { "apron": [[1]] } }),
            json!({ "pool": { "a": { "a": { "a": { "a": { "a": { "a": 1 } } } } } } }),
        ] {
            assert!(check(&bad).is_err(), "{bad}");
        }
    }
}
