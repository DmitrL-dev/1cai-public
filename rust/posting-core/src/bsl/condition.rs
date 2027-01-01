//! Conditional stops over the finite, recorded event list. Keys are exact
//! names in the Locals view; even a name ending in () is only a map lookup.
//! Prepare the hit set once so forward and reverse execution always agree.
use super::DebugEvent;
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::BTreeSet;

#[derive(Debug)]
pub enum Rule {
    Always,
    Events(BTreeSet<usize>),
}

struct Test<'a> {
    name: &'a str,
    operator: &'a str,
    right: &'a str,
    literal: Option<Value>,
}

impl<'a> Test<'a> {
    fn parse(expr: &'a str) -> Option<Self> {
        if expr.len() > 256 || expr.chars().any(char::is_control) {
            return None;
        }
        let (left, rest) = expr.split_at(expr.find(['=', '<', '>'])?);
        let name = left.trim();
        let operator = ["<=", ">=", "<>", "=", "<", ">"]
            .into_iter()
            .find(|op| rest.starts_with(*op))?;
        let right = rest[operator.len()..].trim();
        if name.is_empty() || right.is_empty() {
            return None;
        }
        let literal = if right.starts_with('"') {
            let text = right.strip_prefix('"')?.strip_suffix('"')?;
            if text.contains('"') {
                return None;
            }
            Some(Value::String(text.to_owned()))
        } else if let Ok(number) = right.parse::<i64>() {
            if number.to_string() != right {
                return None;
            }
            Some(Value::from(number))
        } else {
            match right {
                "Истина" => Some(Value::Bool(true)),
                "Ложь" => Some(Value::Bool(false)),
                _ => None,
            }
        };
        Some(Self {
            name,
            operator,
            right,
            literal,
        })
    }

    fn matches(&self, event: &DebugEvent) -> Option<bool> {
        let a = event.locals.get(self.name)?;
        let b = self
            .literal
            .as_ref()
            .or_else(|| event.locals.get(self.right))?;
        let only_equality = matches!(self.operator, "=" | "<>");
        let order = match (a, b) {
            (Value::Number(_), Value::Number(_)) => a.as_i64()?.cmp(&b.as_i64()?),
            (Value::String(a), Value::String(b)) if only_equality => a.cmp(b),
            (Value::Bool(a), Value::Bool(b)) if only_equality => a.cmp(b),
            _ => return None,
        };
        Some(match self.operator {
            "=" => order == Ordering::Equal,
            "<>" => order != Ordering::Equal,
            "<" => order == Ordering::Less,
            ">" => order == Ordering::Greater,
            "<=" => order != Ordering::Greater,
            ">=" => order != Ordering::Less,
            _ => return None,
        })
    }
}

impl Rule {
    pub fn prepare(events: &[DebugEvent], line: usize, condition: Option<&Value>) -> Option<Self> {
        let Some(condition) = condition else {
            return Some(Self::Always);
        };
        let test = Test::parse(condition.as_str()?)?;
        let mut hits = BTreeSet::new();
        for (index, event) in events.iter().enumerate().filter(|(_, e)| e.line == line) {
            if test.matches(event)? {
                hits.insert(index);
            }
        }
        Some(Self::Events(hits))
    }

    pub fn hit(&self, index: usize) -> bool {
        match self {
            Self::Always => true,
            Self::Events(hits) => hits.contains(&index),
        }
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    step: usize,
    line: usize,
    condition: String,
}

#[derive(Debug, serde::Serialize)]
pub struct Visits {
    pub step: usize,
    pub line: usize,
    pub source_sha256: String,
    pub events: usize,
    /// One-based ordinals in the complete recording shown in the form.
    pub visits: Vec<usize>,
}

/// Record the selected command again. Never take locals, events or executable
/// source from the browser. A line with no visits cannot validate its operands.
pub fn matching_visits(input: &[u8], request: &[u8]) -> Result<Visits, &'static str> {
    let Filter {
        step,
        line,
        condition,
    } = crate::decode(request, 2048).ok_or("INVALID_CONDITION")?;
    let report = super::debug(input, step)?;
    if !report.events.iter().any(|event| event.line == line) {
        return Err("LINE_NOT_REACHED");
    }
    let rule = Rule::prepare(&report.events, line, Some(&Value::String(condition)))
        .ok_or("INVALID_CONDITION")?;
    let visits = report
        .events
        .iter()
        .enumerate()
        .filter(|(i, event)| event.line == line && rule.hit(*i))
        .map(|(i, _)| i + 1)
        .collect();
    Ok(Visits {
        step,
        line,
        source_sha256: report.source.sha256,
        events: report.events.len(),
        visits,
    })
}
