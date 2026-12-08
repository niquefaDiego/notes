use std::cmp::Ordering;

use chrono::{Datelike, Duration, Timelike, Utc};
use indexmap::IndexMap;
use regex::Regex;
use thiserror::Error;

use crate::kql::ast::{BinaryOp, Expr, UnaryOp};
use crate::kql::value::{parse_datetime_str, parse_timespan_str, Value};

#[derive(Debug, Error)]
pub enum EvalError {
    #[error("KQL evaluation error: {0}")]
    Runtime(String),
}

pub type Row = IndexMap<String, Value>;

pub struct EvalContext<'a> {
    pub row: &'a Row,
    pub scalars: &'a IndexMap<String, Value>,
}

pub fn eval_expr(expr: &Expr, ctx: &EvalContext<'_>) -> Result<Value, EvalError> {
    match expr {
        Expr::Null => Ok(Value::Null),
        Expr::Bool(b) => Ok(Value::Bool(*b)),
        Expr::Int(i) => Ok(Value::Int(*i)),
        Expr::Real(f) => Ok(Value::Real(*f)),
        Expr::String(s) => Ok(Value::String(s.clone())),
        Expr::Timespan(ms) => Ok(Value::Timespan(*ms)),
        Expr::Ident(name) => {
            if let Some(v) = ctx.row.get(name) {
                Ok(v.clone())
            } else if let Some(v) = ctx.scalars.get(name) {
                Ok(v.clone())
            } else {
                // Spec: user-defined properties default to empty string when not defined on an item.
                Ok(Value::String(String::new()))
            }
        }
        Expr::Unary { op, expr } => {
            let val = eval_expr(expr, ctx)?;
            match op {
                UnaryOp::Neg => match val {
                    Value::Int(i) => Ok(Value::Int(-i)),
                    Value::Real(f) => Ok(Value::Real(-f)),
                    Value::Timespan(ms) => Ok(Value::Timespan(-ms)),
                    Value::Null => Ok(Value::Null),
                    _ => Err(EvalError::Runtime(format!(
                        "cannot negate value '{}'",
                        val.to_string_value()
                    ))),
                },
                UnaryOp::Not => Ok(Value::Bool(!val.is_truthy())),
            }
        }
        Expr::Binary { left, op, right } => eval_binary(left, *op, right, ctx),
        Expr::In {
            expr,
            list,
            negated,
            case_insensitive,
        } => {
            let lhs = eval_expr(expr, ctx)?;
            let mut matched = false;
            for item in list {
                let rhs = eval_expr(item, ctx)?;
                let eq = if *case_insensitive {
                    lhs.to_string_value()
                        .eq_ignore_ascii_case(&rhs.to_string_value())
                } else {
                    values_equal(&lhs, &rhs)
                };
                if eq {
                    matched = true;
                    break;
                }
            }
            Ok(Value::Bool(if *negated { !matched } else { matched }))
        }
        Expr::Between {
            expr,
            low,
            high,
            negated,
        } => {
            let v = eval_expr(expr, ctx)?;
            let lo = eval_expr(low, ctx)?;
            let hi = eval_expr(high, ctx)?;
            let in_range = v.cmp_values(&lo) != Ordering::Less
                && v.cmp_values(&hi) != Ordering::Greater;
            Ok(Value::Bool(if *negated { !in_range } else { in_range }))
        }
        Expr::FieldAccess { expr, field } => {
            let target = eval_expr(expr, ctx)?;
            match target {
                Value::Object(map) => Ok(map
                    .get(field)
                    .cloned()
                    .unwrap_or_else(|| Value::String(String::new()))),
                Value::Null => Ok(Value::Null),
                _ => Ok(Value::Null),
            }
        }
        Expr::IndexAccess { expr, index } => {
            let target = eval_expr(expr, ctx)?;
            let idx = eval_expr(index, ctx)?;
            match (target, idx) {
                (Value::Array(arr), Value::Int(i)) => {
                    let pos = if i < 0 {
                        (arr.len() as i64 + i) as usize
                    } else {
                        i as usize
                    };
                    Ok(arr.get(pos).cloned().unwrap_or(Value::Null))
                }
                (Value::Object(map), Value::String(key)) => Ok(map
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| Value::String(String::new()))),
                _ => Ok(Value::Null),
            }
        }
        Expr::DynamicArray(items) => {
            let mut arr = Vec::with_capacity(items.len());
            for item in items {
                arr.push(eval_expr(item, ctx)?);
            }
            Ok(Value::Array(arr))
        }
        Expr::DynamicObject(entries) => {
            let mut map = IndexMap::new();
            for (k, v) in entries {
                map.insert(k.clone(), eval_expr(v, ctx)?);
            }
            Ok(Value::Object(map))
        }
        Expr::Call { name, args } => eval_function(name, args, ctx),
    }
}

fn eval_binary(
    left: &Expr,
    op: BinaryOp,
    right: &Expr,
    ctx: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    // Short-circuit logical operators
    match op {
        BinaryOp::And => {
            let l = eval_expr(left, ctx)?;
            if !l.is_truthy() {
                return Ok(Value::Bool(false));
            }
            let r = eval_expr(right, ctx)?;
            return Ok(Value::Bool(r.is_truthy()));
        }
        BinaryOp::Or => {
            let l = eval_expr(left, ctx)?;
            if l.is_truthy() {
                return Ok(Value::Bool(true));
            }
            let r = eval_expr(right, ctx)?;
            return Ok(Value::Bool(r.is_truthy()));
        }
        _ => {}
    }

    let l = eval_expr(left, ctx)?;
    let r = eval_expr(right, ctx)?;

    match op {
        BinaryOp::Eq => Ok(Value::Bool(values_equal(&l, &r))),
        BinaryOp::Neq => Ok(Value::Bool(!values_equal(&l, &r))),
        BinaryOp::EqCi => Ok(Value::Bool(
            l.to_string_value()
                .eq_ignore_ascii_case(&r.to_string_value()),
        )),
        BinaryOp::NeqCi => Ok(Value::Bool(
            !l.to_string_value()
                .eq_ignore_ascii_case(&r.to_string_value()),
        )),
        BinaryOp::Lt => Ok(Value::Bool(l.cmp_values(&r) == Ordering::Less)),
        BinaryOp::Le => Ok(Value::Bool(l.cmp_values(&r) != Ordering::Greater)),
        BinaryOp::Gt => Ok(Value::Bool(l.cmp_values(&r) == Ordering::Greater)),
        BinaryOp::Ge => Ok(Value::Bool(l.cmp_values(&r) != Ordering::Less)),

        BinaryOp::Contains => Ok(Value::Bool(
            l.to_string_value()
                .to_lowercase()
                .contains(&r.to_string_value().to_lowercase()),
        )),
        BinaryOp::NotContains => Ok(Value::Bool(
            !l.to_string_value()
                .to_lowercase()
                .contains(&r.to_string_value().to_lowercase()),
        )),
        BinaryOp::ContainsCs => Ok(Value::Bool(
            l.to_string_value().contains(&r.to_string_value()),
        )),
        BinaryOp::NotContainsCs => Ok(Value::Bool(
            !l.to_string_value().contains(&r.to_string_value()),
        )),

        BinaryOp::Has => Ok(Value::Bool(has_term(
            &l.to_string_value(),
            &r.to_string_value(),
            false,
        ))),
        BinaryOp::NotHas => Ok(Value::Bool(!has_term(
            &l.to_string_value(),
            &r.to_string_value(),
            false,
        ))),
        BinaryOp::HasCs => Ok(Value::Bool(has_term(
            &l.to_string_value(),
            &r.to_string_value(),
            true,
        ))),
        BinaryOp::NotHasCs => Ok(Value::Bool(!has_term(
            &l.to_string_value(),
            &r.to_string_value(),
            true,
        ))),

        BinaryOp::StartsWith => Ok(Value::Bool(
            l.to_string_value()
                .to_lowercase()
                .starts_with(&r.to_string_value().to_lowercase()),
        )),
        BinaryOp::NotStartsWith => Ok(Value::Bool(
            !l.to_string_value()
                .to_lowercase()
                .starts_with(&r.to_string_value().to_lowercase()),
        )),
        BinaryOp::StartsWithCs => Ok(Value::Bool(
            l.to_string_value().starts_with(&r.to_string_value()),
        )),
        BinaryOp::NotStartsWithCs => Ok(Value::Bool(
            !l.to_string_value().starts_with(&r.to_string_value()),
        )),

        BinaryOp::EndsWith => Ok(Value::Bool(
            l.to_string_value()
                .to_lowercase()
                .ends_with(&r.to_string_value().to_lowercase()),
        )),
        BinaryOp::NotEndsWith => Ok(Value::Bool(
            !l.to_string_value()
                .to_lowercase()
                .ends_with(&r.to_string_value().to_lowercase()),
        )),
        BinaryOp::EndsWithCs => Ok(Value::Bool(
            l.to_string_value().ends_with(&r.to_string_value()),
        )),
        BinaryOp::NotEndsWithCs => Ok(Value::Bool(
            !l.to_string_value().ends_with(&r.to_string_value()),
        )),

        BinaryOp::MatchesRegex => {
            let pat = r.to_string_value();
            let re = Regex::new(&pat)
                .map_err(|e| EvalError::Runtime(format!("invalid regex '{pat}': {e}")))?;
            Ok(Value::Bool(re.is_match(&l.to_string_value())))
        }

        BinaryOp::Add => eval_add(&l, &r),
        BinaryOp::Sub => eval_sub(&l, &r),
        BinaryOp::Mul => eval_mul(&l, &r),
        BinaryOp::Div => eval_div(&l, &r),
        BinaryOp::Mod => eval_mod(&l, &r),
        BinaryOp::And | BinaryOp::Or => unreachable!(),
    }
}

pub fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Null, _) | (_, Value::Null) => false,
        (Value::Int(x), Value::Real(y)) => (*x as f64) == *y,
        (Value::Real(x), Value::Int(y)) => *x == (*y as f64),
        (Value::DateTime(x), Value::String(y)) => parse_datetime_str(y) == Some(*x),
        (Value::String(x), Value::DateTime(y)) => parse_datetime_str(x) == Some(*y),
        _ => a == b,
    }
}

fn has_term(haystack: &str, needle: &str, case_sensitive: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    let tokens = haystack.split(|c: char| !c.is_alphanumeric() && c != '_');
    if case_sensitive {
        tokens.into_iter().any(|tok| tok == needle)
    } else {
        tokens
            .into_iter()
            .any(|tok| tok.eq_ignore_ascii_case(needle))
    }
}

fn eval_add(l: &Value, r: &Value) -> Result<Value, EvalError> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a + b)),
        (Value::Real(a), Value::Real(b)) => Ok(Value::Real(a + b)),
        (Value::Int(a), Value::Real(b)) => Ok(Value::Real(*a as f64 + b)),
        (Value::Real(a), Value::Int(b)) => Ok(Value::Real(a + *b as f64)),
        (Value::DateTime(dt), Value::Timespan(ms)) => Ok(Value::DateTime(*dt + Duration::milliseconds(*ms))),
        (Value::Timespan(ms), Value::DateTime(dt)) => Ok(Value::DateTime(*dt + Duration::milliseconds(*ms))),
        (Value::Timespan(a), Value::Timespan(b)) => Ok(Value::Timespan(a + b)),
        (Value::String(a), Value::String(b)) => Ok(Value::String(format!("{a}{b}"))),
        (Value::Null, _) | (_, Value::Null) => Ok(Value::Null),
        _ => Ok(Value::String(format!(
            "{}{}",
            l.to_string_value(),
            r.to_string_value()
        ))),
    }
}

fn eval_sub(l: &Value, r: &Value) -> Result<Value, EvalError> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a - b)),
        (Value::Real(a), Value::Real(b)) => Ok(Value::Real(a - b)),
        (Value::Int(a), Value::Real(b)) => Ok(Value::Real(*a as f64 - b)),
        (Value::Real(a), Value::Int(b)) => Ok(Value::Real(a - *b as f64)),
        (Value::DateTime(dt), Value::Timespan(ms)) => Ok(Value::DateTime(*dt - Duration::milliseconds(*ms))),
        (Value::DateTime(a), Value::DateTime(b)) => Ok(Value::Timespan((*a - *b).num_milliseconds())),
        (Value::Timespan(a), Value::Timespan(b)) => Ok(Value::Timespan(a - b)),
        (Value::Null, _) | (_, Value::Null) => Ok(Value::Null),
        _ => Err(EvalError::Runtime("invalid operands for '-'".to_string())),
    }
}

fn eval_mul(l: &Value, r: &Value) -> Result<Value, EvalError> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a * b)),
        (Value::Real(a), Value::Real(b)) => Ok(Value::Real(a * b)),
        (Value::Int(a), Value::Real(b)) => Ok(Value::Real(*a as f64 * b)),
        (Value::Real(a), Value::Int(b)) => Ok(Value::Real(a * *b as f64)),
        (Value::Timespan(ms), Value::Int(k)) | (Value::Int(k), Value::Timespan(ms)) => {
            Ok(Value::Timespan(ms * k))
        }
        (Value::Null, _) | (_, Value::Null) => Ok(Value::Null),
        _ => Err(EvalError::Runtime("invalid operands for '*'".to_string())),
    }
}

fn eval_div(l: &Value, r: &Value) -> Result<Value, EvalError> {
    match (l, r) {
        (Value::Null, _) | (_, Value::Null) => Ok(Value::Null),
        (Value::Int(a), Value::Int(b)) => {
            if *b == 0 {
                Ok(Value::Null)
            } else {
                Ok(Value::Int(a / b))
            }
        }
        _ => {
            let a = l
                .as_f64()
                .ok_or_else(|| EvalError::Runtime("invalid lhs for '/'".to_string()))?;
            let b = r
                .as_f64()
                .ok_or_else(|| EvalError::Runtime("invalid rhs for '/'".to_string()))?;
            if b == 0.0 {
                Ok(Value::Null)
            } else {
                Ok(Value::Real(a / b))
            }
        }
    }
}

fn eval_mod(l: &Value, r: &Value) -> Result<Value, EvalError> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => {
            if *b == 0 {
                Ok(Value::Null)
            } else {
                Ok(Value::Int(a % b))
            }
        }
        (Value::Null, _) | (_, Value::Null) => Ok(Value::Null),
        _ => Err(EvalError::Runtime("invalid operands for '%'".to_string())),
    }
}

fn eval_function(name: &str, args: &[Expr], ctx: &EvalContext<'_>) -> Result<Value, EvalError> {
    let lower = name.to_ascii_lowercase();

    // Short-circuit functions
    match lower.as_str() {
        "iff" | "iif" => {
            if args.len() != 3 {
                return Err(EvalError::Runtime(format!("{name}() expects 3 arguments")));
            }
            let cond = eval_expr(&args[0], ctx)?;
            return if cond.is_truthy() {
                eval_expr(&args[1], ctx)
            } else {
                eval_expr(&args[2], ctx)
            };
        }
        "case" => {
            if args.len() < 3 || args.len() % 2 == 0 {
                return Err(EvalError::Runtime(
                    "case() expects (pred1, val1, ..., else_val)".to_string(),
                ));
            }
            let mut i = 0;
            while i + 1 < args.len() {
                if eval_expr(&args[i], ctx)?.is_truthy() {
                    return eval_expr(&args[i + 1], ctx);
                }
                i += 2;
            }
            return eval_expr(&args[args.len() - 1], ctx);
        }
        _ => {}
    }

    let mut vals = Vec::with_capacity(args.len());
    for arg in args {
        vals.push(eval_expr(arg, ctx)?);
    }

    match lower.as_str() {
        "not" => Ok(Value::Bool(!vals.first().is_some_and(|v| v.is_truthy()))),
        "isnull" => Ok(Value::Bool(vals.first().is_none_or(|v| v.is_null()))),
        "isnotnull" => Ok(Value::Bool(vals.first().is_some_and(|v| !v.is_null()))),
        "isempty" => Ok(Value::Bool(vals.first().is_none_or(|v| v.is_empty()))),
        "isnotempty" => Ok(Value::Bool(vals.first().is_some_and(|v| !v.is_empty()))),
        "coalesce" => {
            for v in vals {
                if !v.is_null() && !matches!(&v, Value::String(s) if s.is_empty()) {
                    return Ok(v);
                }
            }
            Ok(Value::Null)
        }

        // String functions
        "strlen" => Ok(Value::Int(
            vals.first()
                .map(|v| v.to_string_value().chars().count() as i64)
                .unwrap_or(0),
        )),
        "tolower" => Ok(Value::String(
            vals.first()
                .map(|v| v.to_string_value().to_lowercase())
                .unwrap_or_default(),
        )),
        "toupper" => Ok(Value::String(
            vals.first()
                .map(|v| v.to_string_value().to_uppercase())
                .unwrap_or_default(),
        )),
        "trim" | "trim_start" | "trim_end" => {
            let s = vals.first().map(|v| v.to_string_value()).unwrap_or_default();
            // KQL trim(regex, source) or single-arg trim(source)
            let target = if vals.len() >= 2 {
                vals[1].to_string_value()
            } else {
                s
            };
            let out = match lower.as_str() {
                "trim" => target.trim().to_string(),
                "trim_start" => target.trim_start().to_string(),
                "trim_end" => target.trim_end().to_string(),
                _ => unreachable!(),
            };
            Ok(Value::String(out))
        }
        "strcat" => {
            let mut out = String::new();
            for v in vals {
                out.push_str(&v.to_string_value());
            }
            Ok(Value::String(out))
        }
        "strcat_delim" => {
            if vals.is_empty() {
                return Ok(Value::String(String::new()));
            }
            let delim = vals[0].to_string_value();
            let parts: Vec<String> = vals[1..].iter().map(|v| v.to_string_value()).collect();
            Ok(Value::String(parts.join(&delim)))
        }
        "substring" => {
            if vals.len() < 2 {
                return Err(EvalError::Runtime(
                    "substring() expects (source, start [, length])".to_string(),
                ));
            }
            let chars: Vec<char> = vals[0].to_string_value().chars().collect();
            let start = vals[1].as_i64().unwrap_or(0);
            let start_idx = if start < 0 {
                (chars.len() as i64 + start).max(0) as usize
            } else {
                (start as usize).min(chars.len())
            };
            let slice = if let Some(len_val) = vals.get(2) {
                let len = len_val.as_i64().unwrap_or(0).max(0) as usize;
                let end = (start_idx + len).min(chars.len());
                &chars[start_idx..end]
            } else {
                &chars[start_idx..]
            };
            Ok(Value::String(slice.iter().collect()))
        }
        "split" => {
            if vals.len() < 2 {
                return Err(EvalError::Runtime(
                    "split() expects (source, delimiter)".to_string(),
                ));
            }
            let src = vals[0].to_string_value();
            let delim = vals[1].to_string_value();
            let parts: Vec<Value> = src
                .split(&delim)
                .map(|p| Value::String(p.to_string()))
                .collect();
            if let Some(idx) = vals.get(2).and_then(|v| v.as_i64()) {
                Ok(parts.get(idx as usize).cloned().unwrap_or(Value::Null))
            } else {
                Ok(Value::Array(parts))
            }
        }
        "replace_string" => {
            if vals.len() != 3 {
                return Err(EvalError::Runtime(
                    "replace_string() expects (text, lookup, rewrite)".to_string(),
                ));
            }
            Ok(Value::String(vals[0].to_string_value().replace(
                &vals[1].to_string_value(),
                &vals[2].to_string_value(),
            )))
        }
        "replace_regex" => {
            if vals.len() != 3 {
                return Err(EvalError::Runtime(
                    "replace_regex() expects (text, pattern, rewrite)".to_string(),
                ));
            }
            let pat = vals[1].to_string_value();
            let re = Regex::new(&pat)
                .map_err(|e| EvalError::Runtime(format!("invalid regex '{pat}': {e}")))?;
            Ok(Value::String(
                re.replace_all(&vals[0].to_string_value(), vals[2].to_string_value().as_str())
                    .into_owned(),
            ))
        }
        "indexof" => {
            if vals.len() < 2 {
                return Err(EvalError::Runtime(
                    "indexof() expects (source, match)".to_string(),
                ));
            }
            let src = vals[0].to_string_value();
            let pat = vals[1].to_string_value();
            let idx = src.find(&pat).map(|i| i as i64).unwrap_or(-1);
            Ok(Value::Int(idx))
        }
        "extract" => {
            if vals.len() < 3 {
                return Err(EvalError::Runtime(
                    "extract() expects (regex, captureGroup, source)".to_string(),
                ));
            }
            let pat = vals[0].to_string_value();
            let group = vals[1].as_i64().unwrap_or(0) as usize;
            let src = vals[2].to_string_value();
            let re = Regex::new(&pat)
                .map_err(|e| EvalError::Runtime(format!("invalid regex '{pat}': {e}")))?;
            let matched = re
                .captures(&src)
                .and_then(|c| c.get(group))
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            Ok(Value::String(matched))
        }

        // Dynamic / array / bag functions
        "array_length" => match vals.first() {
            Some(Value::Array(arr)) => Ok(Value::Int(arr.len() as i64)),
            _ => Ok(Value::Null),
        },
        "bag_keys" => match vals.first() {
            Some(Value::Object(map)) => Ok(Value::Array(
                map.keys().map(|k| Value::String(k.clone())).collect(),
            )),
            _ => Ok(Value::Array(Vec::new())),
        },
        "pack_array" => Ok(Value::Array(vals)),

        // Conversions
        "tostring" => Ok(Value::String(
            vals.first().map(|v| v.to_string_value()).unwrap_or_default(),
        )),
        "toint" | "tolong" => Ok(vals
            .first()
            .and_then(|v| v.as_i64())
            .map(Value::Int)
            .unwrap_or(Value::Null)),
        "todouble" | "toreal" => Ok(vals
            .first()
            .and_then(|v| v.as_f64())
            .map(Value::Real)
            .unwrap_or(Value::Null)),
        "tobool" => Ok(vals
            .first()
            .and_then(|v| v.as_bool())
            .map(Value::Bool)
            .unwrap_or(Value::Null)),
        "todatetime" | "datetime" => {
            let s = vals.first().map(|v| v.to_string_value()).unwrap_or_default();
            Ok(parse_datetime_str(&s)
                .map(Value::DateTime)
                .unwrap_or(Value::Null))
        }
        "totimespan" | "timespan" => match vals.first() {
            Some(Value::Timespan(ms)) => Ok(Value::Timespan(*ms)),
            Some(v) => Ok(parse_timespan_str(&v.to_string_value())
                .map(Value::Timespan)
                .unwrap_or(Value::Null)),
            None => Ok(Value::Null),
        },

        // Date/time functions
        "now" => {
            let mut dt = Utc::now();
            if let Some(offset) = vals.first().and_then(|v| v.as_timespan_ms()) {
                dt += Duration::milliseconds(offset);
            }
            Ok(Value::DateTime(dt))
        }
        "ago" => {
            let ms = vals
                .first()
                .and_then(|v| v.as_timespan_ms())
                .ok_or_else(|| EvalError::Runtime("ago() expects a timespan".to_string()))?;
            Ok(Value::DateTime(Utc::now() - Duration::milliseconds(ms)))
        }
        "getyear" => Ok(vals
            .first()
            .and_then(|v| v.as_datetime())
            .map(|dt| Value::Int(dt.year() as i64))
            .unwrap_or(Value::Null)),
        "getmonth" => Ok(vals
            .first()
            .and_then(|v| v.as_datetime())
            .map(|dt| Value::Int(dt.month() as i64))
            .unwrap_or(Value::Null)),
        "dayofmonth" => Ok(vals
            .first()
            .and_then(|v| v.as_datetime())
            .map(|dt| Value::Int(dt.day() as i64))
            .unwrap_or(Value::Null)),
        "hourofday" => Ok(vals
            .first()
            .and_then(|v| v.as_datetime())
            .map(|dt| Value::Int(dt.hour() as i64))
            .unwrap_or(Value::Null)),
        "format_datetime" => {
            if vals.len() < 2 {
                return Err(EvalError::Runtime(
                    "format_datetime() expects (datetime, format)".to_string(),
                ));
            }
            let Some(dt) = vals[0].as_datetime() else {
                return Ok(Value::String(String::new()));
            };
            let fmt = vals[1]
                .to_string_value()
                .replace("yyyy", "%Y")
                .replace("MM", "%m")
                .replace("dd", "%d")
                .replace("HH", "%H")
                .replace("mm", "%M")
                .replace("ss", "%S");
            Ok(Value::String(dt.format(&fmt).to_string()))
        }

        // Math functions
        "abs" => match vals.first() {
            Some(Value::Int(i)) => Ok(Value::Int(i.abs())),
            Some(Value::Real(f)) => Ok(Value::Real(f.abs())),
            _ => Ok(Value::Null),
        },
        "round" => {
            let f = vals.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
            let precision = vals.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
            let factor = 10f64.powi(precision as i32);
            Ok(Value::Real((f * factor).round() / factor))
        }
        "floor" => {
            let f = vals.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
            Ok(Value::Real(f.floor()))
        }
        "ceiling" => {
            let f = vals.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
            Ok(Value::Real(f.ceil()))
        }
        "bin" => {
            if vals.len() != 2 {
                return Err(EvalError::Runtime(
                    "bin() expects (value, roundTo)".to_string(),
                ));
            }
            match (&vals[0], &vals[1]) {
                (Value::Int(v), Value::Int(step)) if *step != 0 => {
                    Ok(Value::Int(v.div_euclid(*step) * *step))
                }
                (Value::DateTime(dt), Value::Timespan(step_ms)) if *step_ms > 0 => {
                    let ts = dt.timestamp_millis();
                    let binned = ts.div_euclid(*step_ms) * *step_ms;
                    Ok(chrono::DateTime::from_timestamp_millis(binned)
                        .map(Value::DateTime)
                        .unwrap_or(Value::Null))
                }
                _ => {
                    let v = vals[0].as_f64().unwrap_or(0.0);
                    let step = vals[1].as_f64().unwrap_or(1.0);
                    Ok(Value::Real((v / step).floor() * step))
                }
            }
        }

        other => Err(EvalError::Runtime(format!("unknown KQL function '{other}'"))),
    }
}
