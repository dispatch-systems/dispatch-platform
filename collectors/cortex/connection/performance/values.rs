//! How the performance API writes a row's values.
use serde_json::Value;

/// A field's text, or its number as text, at most 256 characters; none when it's empty or
/// anything else.
pub fn text(row: &Value, key: &str) -> Option<String> {
    match row.get(key)? {
        Value::String(value) if !value.is_empty() => Some(value.chars().take(256).collect()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}
/// A number, or one written as text; anything else is none.
pub fn number(row: &Value, key: &str) -> Option<f64> {
    match row.get(key)? {
        Value::Number(value) => value.as_f64(),
        Value::String(value) => value.trim().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => None,
    }
}
