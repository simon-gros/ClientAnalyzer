//! Convert a screen-watcher profile into a ClientAnalyzer profile that
//! extends a game base file. Rules are copied verbatim (same kinds and
//! keys); regions defined by the base are dropped so the Windows
//! measurements apply; rules identical to a base rule are dropped.
//!   cargo run --example convert_sw_profile -- <sw.json> <base.json> <out.json> <source-label>
use serde_json::{Map, Value};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let read = |p: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap() };
    let sw = read(&a[0]);
    let base = read(&a[1]);
    let base_regions = base["regions"].as_object().cloned().unwrap_or_default();
    let base_rules = base["rules"].as_array().cloned().unwrap_or_default();

    let mut out = Map::new();
    out.insert("_converted_from".into(), Value::String(a[3].clone()));
    out.insert("extends".into(), "../base.json".into());
    for (k, v) in sw.as_object().unwrap() {
        match k.as_str() {
            "schema_version" => {
                out.insert(k.clone(), 2.into());
            }
            "window" => {} // the base names the Windows client
            "fingerprint" => {
                out.insert("_linux_fingerprint".into(), v.clone());
            }
            "regions" => {
                let own: Map<String, Value> = v
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(name, _)| !base_regions.contains_key(*name))
                    .map(|(name, spec)| {
                        let mut s = spec.clone();
                        s["calibrated"] = false.into();
                        (name.clone(), s)
                    })
                    .collect();
                if !own.is_empty() {
                    out.insert(k.clone(), Value::Object(own));
                }
            }
            "rules" => {
                let rules: Vec<Value> = v.as_array().unwrap().iter().filter(|r| !base_rules.contains(r) && !same_rule(r, &base_rules)).cloned().collect();
                out.insert(k.clone(), Value::Array(rules));
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    std::fs::write(&a[2], serde_json::to_string_pretty(&Value::Object(out)).unwrap() + "\n").unwrap();
}

/// A rule matching a base rule in every non-comment key.
fn same_rule(r: &Value, base: &[Value]) -> bool {
    let strip = |v: &Value| -> Map<String, Value> {
        v.as_object().unwrap().iter().filter(|(k, _)| !k.starts_with('_')).map(|(k, v)| (k.clone(), v.clone())).collect()
    };
    let (core, name) = (strip(r), r.get("name"));
    base.iter().any(|b| b.get("name") == name && {
        let bc = strip(b);
        ["kind", "region", "pattern"].iter().all(|k| bc.get(*k) == core.get(*k))
    })
}
