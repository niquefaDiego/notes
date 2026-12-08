use std::cmp::Ordering;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use indexmap::IndexMap;
use serde_json::{Map as JsonMap, Value as JsonValue};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    String(String),
    DateTime(DateTime<Utc>),
    /// Duration in milliseconds.
    Timespan(i64),
    Array(Vec<Value>),
    Object(IndexMap<String, Value>),
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Value::Null => true,
            Value::String(s) => s.is_empty(),
            Value::Array(a) => a.is_empty(),
            Value::Object(o) => o.is_empty(),
            _ => false,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Int(i) => Some(*i != 0),
            Value::String(s) => match s.to_ascii_lowercase().as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn is_truthy(&self) -> bool {
        self.as_bool().unwrap_or(false)
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Real(f) => Some(*f as i64),
            Value::Bool(b) => Some(if *b { 1 } else { 0 }),
            Value::String(s) => s.trim().parse::<i64>().ok(),
            Value::Timespan(ms) => Some(*ms),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Real(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Value::String(s) => s.trim().parse::<f64>().ok(),
            Value::Timespan(ms) => Some(*ms as f64),
            _ => None,
        }
    }

    pub fn as_datetime(&self) -> Option<DateTime<Utc>> {
        match self {
            Value::DateTime(dt) => Some(*dt),
            Value::String(s) => parse_datetime_str(s),
            _ => None,
        }
    }

    pub fn as_timespan_ms(&self) -> Option<i64> {
        match self {
            Value::Timespan(ms) => Some(*ms),
            Value::Int(i) => Some(*i),
            Value::String(s) => parse_timespan_str(s),
            _ => None,
        }
    }

    pub fn to_string_value(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Real(f) => f.to_string(),
            Value::String(s) => s.clone(),
            Value::DateTime(dt) => dt.to_rfc3339(),
            Value::Timespan(ms) => format_timespan_ms(*ms),
            Value::Array(_) | Value::Object(_) => {
                serde_json::to_string(&self.to_json()).unwrap_or_default()
            }
        }
    }

    pub fn to_json(&self) -> JsonValue {
        match self {
            Value::Null => JsonValue::Null,
            Value::Bool(b) => JsonValue::Bool(*b),
            Value::Int(i) => JsonValue::Number((*i).into()),
            Value::Real(f) => serde_json::Number::from_f64(*f)
                .map(JsonValue::Number)
                .unwrap_or(JsonValue::Null),
            Value::String(s) => JsonValue::String(s.clone()),
            Value::DateTime(dt) => JsonValue::String(dt.to_rfc3339()),
            Value::Timespan(ms) => JsonValue::String(format_timespan_ms(*ms)),
            Value::Array(arr) => JsonValue::Array(arr.iter().map(|v| v.to_json()).collect()),
            Value::Object(obj) => {
                let mut map = JsonMap::new();
                for (k, v) in obj {
                    map.insert(k.clone(), v.to_json());
                }
                JsonValue::Object(map)
            }
        }
    }

    /// Canonical key string for grouping / distinct operations.
    pub fn group_key(&self) -> String {
        serde_json::to_string(&self.to_json()).unwrap_or_default()
    }

    pub fn cmp_values(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Value::Null, Value::Null) => Ordering::Equal,
            (Value::Null, _) => Ordering::Less,
            (_, Value::Null) => Ordering::Greater,
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::Real(a), Value::Real(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (Value::Int(a), Value::Real(b)) => (*a as f64).partial_cmp(b).unwrap_or(Ordering::Equal),
            (Value::Real(a), Value::Int(b)) => a.partial_cmp(&(*b as f64)).unwrap_or(Ordering::Equal),
            (Value::DateTime(a), Value::DateTime(b)) => a.cmp(b),
            (Value::DateTime(a), Value::String(b)) => {
                if let Some(dt_b) = parse_datetime_str(b) {
                    a.cmp(&dt_b)
                } else {
                    a.to_rfc3339().cmp(b)
                }
            }
            (Value::String(a), Value::DateTime(b)) => {
                if let Some(dt_a) = parse_datetime_str(a) {
                    dt_a.cmp(b)
                } else {
                    a.cmp(&b.to_rfc3339())
                }
            }
            (Value::Timespan(a), Value::Timespan(b)) => a.cmp(b),
            (Value::String(a), Value::String(b)) => a.cmp(b),
            _ => self.to_string_value().cmp(&other.to_string_value()),
        }
    }
}

pub fn parse_datetime_str(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(ndt.and_utc());
        }
    }
    if let Ok(nd) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return nd.and_hms_opt(0, 0, 0).map(|ndt| ndt.and_utc());
    }
    None
}

pub fn parse_timespan_str(s: &str) -> Option<i64> {
    let s = s.trim().to_ascii_lowercase();
    for (suffix, mult) in [
        ("days", 86_400_000.0),
        ("day", 86_400_000.0),
        ("ms", 1.0),
        ("sec", 1_000.0),
        ("min", 60_000.0),
        ("hr", 3_600_000.0),
        ("d", 86_400_000.0),
        ("h", 3_600_000.0),
        ("m", 60_000.0),
        ("s", 1_000.0),
    ] {
        if let Some(num) = s.strip_suffix(suffix) {
            if let Ok(v) = num.trim().parse::<f64>() {
                return Some((v * mult).round() as i64);
            }
        }
    }
    None
}

pub fn format_timespan_ms(ms: i64) -> String {
    let neg = ms < 0;
    let total_ms = ms.unsigned_abs();
    let days = total_ms / 86_400_000;
    let rem = total_ms % 86_400_000;
    let hours = rem / 3_600_000;
    let rem = rem % 3_600_000;
    let mins = rem / 60_000;
    let rem = rem % 60_000;
    let secs = rem / 1_000;
    let millis = rem % 1_000;

    let prefix = if neg { "-" } else { "" };
    if days > 0 {
        if millis > 0 {
            format!("{prefix}{days}.{hours:02}:{mins:02}:{secs:02}.{millis:03}")
        } else {
            format!("{prefix}{days}.{hours:02}:{mins:02}:{secs:02}")
        }
    } else if millis > 0 {
        format!("{prefix}{hours:02}:{mins:02}:{secs:02}.{millis:03}")
    } else {
        format!("{prefix}{hours:02}:{mins:02}:{secs:02}")
    }
}
