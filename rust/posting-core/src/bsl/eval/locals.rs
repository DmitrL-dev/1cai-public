//! Read-only projections for the bundled command. No expression is evaluated
//! again and no mutable arena handle escapes the current statement.
use super::{limit, Frame, Heap, Json, Outcome, Val};
use std::collections::BTreeMap;

const WATCHES: &[&str] = &[
    "Действие.document",
    "Действие.op",
    "Действие.expected_revision",
    "Действие.lines",
    "Состояние.Ревизия",
    "Состояние.Проведен",
    "Состояние.Списание",
    "НачальныеОстатки",
    "Движения",
    "Остатки",
    "Проведение",
    "Списание",
    "Позиция.sku",
    "Позиция.milli",
    "Сумма",
    "Пара.Ключ",
    "Пара.Значение",
    "Объем",
    "Дельта",
];

pub(super) fn snapshot<'a>(
    heap: &Heap<'a>,
    frame: &Frame<'a>,
    line: usize,
) -> Outcome<BTreeMap<String, Json>> {
    let mut result = BTreeMap::new();
    // Only a single record field may be followed. Large collections contribute
    // their length, plus at most two direct lookups into the live map.
    let mut add = |name: &str, value: Val<'a>| -> Outcome<()> {
        let scalar = match value {
            Val::Undefined => Json::Null,
            Val::Number(n) => Json::from(n),
            Val::Bool(b) => Json::Bool(b),
            Val::Text(s) if s.len() <= 128 => Json::String(s.to_owned()),
            Val::Text(_) => return Err(limit(line)),
            Val::Object(_) => {
                result.insert(
                    format!("{name}.Количество()"),
                    Json::from(heap.len(value, line)?),
                );
                return Ok(());
            }
        };
        result.insert(name.to_owned(), scalar);
        Ok(())
    };
    for &name in WATCHES {
        let folded = name.to_lowercase();
        let mut path = folded.split('.');
        let Some(&base) = frame.get(path.next().unwrap_or_default()) else {
            continue;
        };
        let value = match path.next() {
            Some(field) => heap.field(base, field, line)?,
            None => base,
        };
        add(name, value)?;
        if matches!(name, "Позиция.sku" | "Пара.Ключ") {
            if let Some(&map) = frame.get("остатки") {
                add(&format!("Остатки[{name}]"), heap.lookup(map, value, line)?)?;
            }
        }
    }
    Ok(result)
}
