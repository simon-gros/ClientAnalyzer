//! The subset of Python str.format used by screen-watcher alert templates:
//! "{key}", "{key:.0f}", "{key:,}" and "{key:,.1f}".

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Float(f64),
    Str(String),
}

impl From<i64> for Val {
    fn from(v: i64) -> Self {
        Val::Int(v)
    }
}
impl From<usize> for Val {
    fn from(v: usize) -> Self {
        Val::Int(v as i64)
    }
}
impl From<f64> for Val {
    fn from(v: f64) -> Self {
        Val::Float(v)
    }
}
impl From<&str> for Val {
    fn from(v: &str) -> Self {
        Val::Str(v.into())
    }
}
impl From<String> for Val {
    fn from(v: String) -> Self {
        Val::Str(v)
    }
}

pub type Vals = BTreeMap<String, Val>;

pub fn thousands(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

fn render_one(v: &Val, spec: &str) -> Option<String> {
    let comma = spec.contains(',');
    let prec = spec
        .split('.')
        .nth(1)
        .map(|p| p.trim_end_matches('f').parse::<usize>())
        .transpose()
        .ok()?;
    Some(match (v, prec) {
        (Val::Str(s), _) => s.clone(),
        (Val::Int(i), None) if comma => thousands(*i),
        (Val::Int(i), None) => i.to_string(),
        (Val::Int(i), Some(p)) => format_float(*i as f64, p, comma),
        (Val::Float(f), Some(p)) => format_float(*f, p, comma),
        (Val::Float(f), None) => {
            if comma { format_float(*f, 0, true) } else { format!("{f}") }
        }
    })
}

fn format_float(f: f64, prec: usize, comma: bool) -> String {
    let s = format!("{f:.prec$}");
    if !comma {
        return s;
    }
    let (int, frac) = s.split_once('.').map_or((s.as_str(), None), |(a, b)| (a, Some(b)));
    let int = thousands(int.parse::<i64>().unwrap_or(0));
    match frac {
        Some(fr) => format!("{int}.{fr}"),
        None => int,
    }
}

/// Render; None when a placeholder is missing or malformed, so the caller
/// can fall back to the detector's own text (screen-watcher behaviour).
pub fn render(template: &str, vals: &Vals) -> Option<String> {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let mut field = String::new();
                loop {
                    match chars.next()? {
                        '}' => break,
                        ch => field.push(ch),
                    }
                }
                let (key, spec) = field.split_once(':').unwrap_or((&field, ""));
                out.push_str(&render_one(vals.get(key)?, spec)?);
            }
            '}' => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_style_fields() {
        let mut v = Vals::new();
        v.insert("free".into(), 2usize.into());
        v.insert("stuck".into(), 21.6.into());
        v.insert("total".into(), 1_234_567i64.into());
        assert_eq!(render("{free} slots left", &v).unwrap(), "2 slots left");
        assert_eq!(render("full for {stuck:.0f}s", &v).unwrap(), "full for 22s");
        assert_eq!(render("{total:,} coins", &v).unwrap(), "1,234,567 coins");
        assert_eq!(render("{{literal}}", &v).unwrap(), "{literal}");
        assert!(render("{missing}", &v).is_none());
        assert!(render("{free", &v).is_none());
    }
}
