//! Conditions on blocks: one comparison or a test of truth.

use serde_json::Value;

use super::{Path, Resolved, Scope};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Truthy,
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Clone, Debug)]
pub(crate) enum Operand {
    Path(Path),
    Number(f64),
    Bool(bool),
    Text(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Condition {
    pub(crate) negate: bool,
    pub(crate) left: Path,
    pub(crate) op: Op,
    pub(crate) right: Option<Operand>,
}

impl Condition {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut rest = text.trim();
        if rest.is_empty() {
            return Err("a condition cannot be empty".into());
        }
        let mut negate = false;
        if let Some(after) = rest.strip_prefix('!') {
            negate = true;
            rest = after.trim();
            if rest.is_empty() || rest.starts_with('=') {
                return Err(format!("the condition \"{}\" is not complete", text.trim()));
            }
        }
        let mut found: Option<(usize, usize, Op)> = None;
        let bytes = rest.as_bytes();
        let mut i = 0;
        while let Some(byte) = bytes.get(i).copied() {
            let op = match (byte, bytes.get(i + 1).copied()) {
                (b'=', Some(b'=')) => Some((2, Op::Eq)),
                (b'!', Some(b'=')) => Some((2, Op::Ne)),
                (b'>', Some(b'=')) => Some((2, Op::Ge)),
                (b'<', Some(b'=')) => Some((2, Op::Le)),
                (b'>', _) => Some((1, Op::Gt)),
                (b'<', _) => Some((1, Op::Lt)),
                _ => None,
            };
            if let Some((len, op)) = op {
                found = Some((i, len, op));
                break;
            }
            i += 1;
        }
        match found {
            None => {
                let left = Path::parse(rest)?;
                Ok(Self {
                    negate,
                    left,
                    op: Op::Truthy,
                    right: None,
                })
            }
            Some((at, len, op)) => {
                let (Some(left), Some(right)) = (rest.get(..at), rest.get(at + len..)) else {
                    return Err(format!("the condition \"{}\" is not complete", text.trim()));
                };
                let left_text = left.trim();
                let right_text = right.trim();
                if left_text.is_empty() || right_text.is_empty() {
                    return Err(format!("the condition \"{}\" is not complete", text.trim()));
                }
                let left = Path::parse(left_text)?;
                let right = parse_operand(right_text)?;
                Ok(Self {
                    negate,
                    left,
                    op,
                    right: Some(right),
                })
            }
        }
    }

    pub(crate) fn test(&self, scope: &Scope<'_, '_>) -> bool {
        let left = scope.resolve(&self.left);
        let outcome = match self.op {
            Op::Truthy => is_truthy(&left),
            op => {
                let right = match self.right.as_ref() {
                    Some(Operand::Path(path)) => scope.resolve(path),
                    Some(Operand::Number(number)) => Resolved::Owned(Value::from(*number)),
                    Some(Operand::Bool(value)) => Resolved::Owned(Value::Bool(*value)),
                    Some(Operand::Text(text)) => Resolved::Owned(Value::String(text.to_string())),
                    None => Resolved::Missing,
                };
                compare(&left, &right, op)
            }
        };
        outcome != self.negate
    }
}

fn parse_operand(text: &str) -> Result<Operand, String> {
    if let Some(inner) = text.strip_prefix('\'')
        && let Some(inner) = inner.strip_suffix('\'')
    {
        return Ok(Operand::Text(inner.to_string()));
    }
    match text {
        "true" => return Ok(Operand::Bool(true)),
        "false" => return Ok(Operand::Bool(false)),
        _ => {}
    }
    if let Ok(number) = text.parse::<f64>()
        && number.is_finite()
    {
        return Ok(Operand::Number(number));
    }
    Ok(Operand::Path(Path::parse(text)?))
}

fn is_truthy(value: &Resolved<'_>) -> bool {
    match value.as_value() {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n.is_finite() && n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(list)) => !list.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
    }
}

fn compare(left: &Resolved<'_>, right: &Resolved<'_>, op: Op) -> bool {
    let left = left.as_value().filter(|value| !value.is_null());
    let right = right.as_value().filter(|value| !value.is_null());
    match (left, right) {
        (None, None) => ordered(Some(std::cmp::Ordering::Equal), op),
        (Some(a), Some(b)) => compare_values(a, b, op),
        (Some(value), None) => compare_missing(value, false, op),
        (None, Some(value)) => compare_missing(value, true, op),
    }
}

/// A missing value is empty text when it stands against text; against a number or a flag it is simply not equal.
fn compare_missing(value: &Value, value_on_left: bool, op: Op) -> bool {
    match value {
        Value::String(text) => {
            if value_on_left {
                ordered(Some(text.as_str().cmp("")), op)
            } else {
                ordered(Some("".cmp(text.as_str())), op)
            }
        }
        _ => matches!(op, Op::Ne),
    }
}

fn compare_values(left: &Value, right: &Value, op: Op) -> bool {
    if let (Some(a), Some(b)) = (
        left.as_f64().filter(|n| n.is_finite()),
        right.as_f64().filter(|n| n.is_finite()),
    ) {
        return ordered(a.partial_cmp(&b), op);
    }
    if let (Value::Bool(a), Value::Bool(b)) = (left, right) {
        let (a, b) = (*a, *b);
        return match op {
            Op::Eq => a == b,
            Op::Ne => a != b,
            Op::Gt => a & !b,
            Op::Ge => a | !b,
            Op::Lt => !a & b,
            Op::Le => !a | b,
            Op::Truthy => false,
        };
    }
    match (left, right) {
        (Value::String(a), Value::String(b)) => ordered(Some(a.cmp(b)), op),
        _ => matches!(op, Op::Ne),
    }
}

fn ordered(order: Option<std::cmp::Ordering>, op: Op) -> bool {
    let Some(order) = order else {
        return false;
    };
    use std::cmp::Ordering::*;
    match op {
        Op::Eq => order == Equal,
        Op::Ne => order != Equal,
        Op::Gt => order == Greater,
        Op::Ge => order != Less,
        Op::Lt => order == Less,
        Op::Le => order != Greater,
        Op::Truthy => false,
    }
}

