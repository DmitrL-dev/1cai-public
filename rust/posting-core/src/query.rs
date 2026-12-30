//! Read-only projections over a freshly verified warehouse interval.
//! The grammar has no expressions, function calls, paths or supplied tables.
mod syntax;

use crate::{decode, ledger, register, MAX_OPERATION, MAX_REPORT};
use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::RangeInclusive;
use syntax::{Field, Op, Plan, Table};

const INVALID: &str = "INVALID_QUERY";
const PARAMETER: &str = "INVALID_QUERY_PARAMETER";
const UNKNOWN_FIELD: &str = "UNKNOWN_QUERY_FIELD";
const SAFE_INTEGER: i64 = (1_i64 << 53) - 1;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Request {
    schema: String,
    after: u64,
    through: u64,
    text: String,
    parameters: Parameters,
}

#[derive(Serialize)]
#[serde(transparent)]
struct Parameters(BTreeMap<String, Value>);

impl<'de> Deserialize<'de> for Parameters {
    fn deserialize<D: Deserializer<'de>>(input: D) -> std::result::Result<Self, D::Error> {
        struct Unique;
        impl<'de> Visitor<'de> for Unique {
            type Value = Parameters;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("unique query parameters")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Parameters, M::Error> {
                let mut entries = BTreeMap::new();
                // A JSON map normally keeps only the last spelling of a key.
                // Check the decoded names first, including Unicode escapes.
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    if entries.len() == TURNOVERS.len().max(MOVEMENTS.len())
                        || entries.insert(key, value).is_some()
                    {
                        return Err(M::Error::custom(PARAMETER));
                    }
                }
                Ok(Parameters(entries))
            }
        }
        input.deserialize_map(Unique)
    }
}

#[derive(Debug, Serialize)]
pub struct Column {
    pub name: &'static str,
    pub kind: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Rows {
    pub schema: &'static str,
    pub warehouse: String,
    pub table: &'static str,
    pub after: usize,
    pub through: usize,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
}

impl Field {
    fn kind(self) -> &'static str {
        match self {
            Self::Sku => "sku",
            Self::Step => "step",
            Self::Revision => "revision",
            Self::Document => "document",
            Self::Action => "action",
            Self::Origin => "origin",
            Self::Opening | Self::Issued | Self::Returned | Self::Closing | Self::Delta => "milli",
        }
    }

    fn bind(self, value: &Value) -> Result<Cell<'_>> {
        let text = |valid: fn(&str) -> bool| value.as_str().filter(|s| valid(s)).map(Cell::Text);
        let integer = |range: RangeInclusive<i64>| {
            value
                .as_i64()
                .filter(|n| range.contains(n))
                .map(Cell::Number)
        };
        match self {
            Self::Sku | Self::Document => text(ledger::valid_code),
            Self::Action => text(|s| matches!(s, ledger::POST | ledger::CANCEL)),
            Self::Step | Self::Revision => integer(0..=ledger::MAX_COMMANDS as i64),
            Self::Opening | Self::Issued | Self::Returned | Self::Closing | Self::Delta => {
                integer(-SAFE_INTEGER..=SAFE_INTEGER)
            }
            Self::Origin => None,
        }
        .ok_or(PARAMETER)
    }
}

// Fields are monomorphic. The missing posting link precedes any step in
// ascending order. The other two variants never compare across types.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Cell<'a> {
    Empty,
    Number(i64),
    Text(&'a str),
}

impl Cell<'_> {
    fn matches(self, op: Op, rhs: Self) -> bool {
        match op {
            Op::Eq => self == rhs,
            Op::Ne => self != rhs,
            Op::Lt => self < rhs,
            Op::Le => self <= rhs,
            Op::Gt => self > rhs,
            Op::Ge => self >= rhs,
        }
    }

    fn value(self) -> Value {
        match self {
            Self::Empty => Value::Null,
            Self::Number(value) => value.into(),
            Self::Text(value) => value.into(),
        }
    }
}

// The parser and execution plan resolve the same typed readers. Moving a
// declaration cannot silently pair a column with a different row slot.
type Reader<R> = for<'a> fn(&'a R) -> Cell<'a>;

const TURNOVERS: &[(Field, Reader<register::Balance>)] = &[
    (Field::Sku, |r| Cell::Text(&r.sku)),
    (Field::Opening, |r| Cell::Number(r.opening_milli)),
    (Field::Issued, |r| Cell::Number(r.issued_milli)),
    (Field::Returned, |r| Cell::Number(r.returned_milli)),
    (Field::Closing, |r| Cell::Number(r.closing_milli)),
];

const MOVEMENTS: &[(Field, Reader<register::Movement>)] = &[
    (Field::Step, |r| Cell::Number(r.step as i64)),
    (Field::Document, |r| Cell::Text(&r.document)),
    (Field::Revision, |r| Cell::Number(i64::from(r.revision))),
    (Field::Action, |r| Cell::Text(&r.op)),
    (Field::Sku, |r| Cell::Text(&r.sku)),
    (Field::Delta, |r| Cell::Number(r.delta_milli)),
    (Field::Origin, |r| {
        r.reverses_step
            .map_or(Cell::Empty, |step| Cell::Number(step as i64))
    }),
];

impl Table {
    fn field(self, name: &str) -> Result<Field> {
        fn lookup<R>(fields: &[(Field, Reader<R>)], name: &str) -> Result<Field> {
            fields
                .iter()
                .map(|&(field, _)| field)
                .find(|field| {
                    field
                        .name()
                        .chars()
                        .flat_map(char::to_lowercase)
                        .eq(name.chars())
                })
                .ok_or(UNKNOWN_FIELD)
        }
        match self {
            Self::Turnovers => lookup(TURNOVERS, name),
            Self::Movements => lookup(MOVEMENTS, name),
        }
    }
}

fn project<R>(
    plan: &Plan,
    parameters: &Parameters,
    fields: &[(Field, Reader<R>)],
    rows: &[R],
) -> Result<Vec<Vec<Value>>> {
    let reader = |field| {
        fields
            .iter()
            .find(|&&(key, _)| key == field)
            .map(|&(_, read)| read)
            .ok_or(UNKNOWN_FIELD)
    };
    let columns = plan
        .columns
        .iter()
        .copied()
        .map(reader)
        .collect::<Result<Vec<_>>>()?;
    if plan.filters.len() != parameters.0.len() {
        return Err(PARAMETER);
    }
    // Bind every filter before reading rows. Empty intervals must reject
    // stale, missing and ill-typed parameters just like nonempty intervals.
    let mut filters = Vec::new();
    for &(field, op) in &plan.filters {
        let value = parameters.0.get(field.name()).ok_or(PARAMETER)?;
        filters.push((reader(field)?, op, field.bind(value)?));
    }
    let mut order = Vec::new();
    for &(field, descending) in &plan.order {
        order.push((reader(field)?, descending));
    }
    let mut selected: Vec<_> = rows
        .iter()
        .filter(|&row| {
            filters
                .iter()
                .all(|&(read, op, expected)| read(row).matches(op, expected))
        })
        .collect();
    if !order.is_empty() {
        // Stable ties retain the register's absolute step and opening order.
        selected.sort_by(|&a, &b| {
            for &(read, descending) in &order {
                let cmp = read(a).cmp(&read(b));
                if !cmp.is_eq() {
                    return if descending { cmp.reverse() } else { cmp };
                }
            }
            std::cmp::Ordering::Equal
        });
    }
    Ok(selected
        .into_iter()
        .map(|row| columns.iter().map(|read| read(row).value()).collect())
        .collect())
}

/// Run a bounded query against a scenario, never against caller-supplied
/// movements, cached output, or an external database.
pub fn execute(input: &[u8], request: &[u8]) -> Result<Rows> {
    let request: Request = decode(request, MAX_OPERATION).ok_or(INVALID)?;
    if request.schema != "rentgen.expense.query/1" {
        return Err(INVALID);
    }
    let plan = syntax::parse(&request.text)?;
    // Keep an out-of-range wire integer out of range on wasm32, too.
    // register::query validates the scenario before checking both positions.
    let position = |n| usize::try_from(n).unwrap_or(usize::MAX);
    let register = register::query(input, position(request.after), position(request.through))?;
    let (table, rows) = match plan.table {
        Table::Turnovers => (
            "Обороты",
            project(&plan, &request.parameters, TURNOVERS, &register.balances)?,
        ),
        Table::Movements => (
            "Движения",
            project(&plan, &request.parameters, MOVEMENTS, &register.movements)?,
        ),
    };
    let result = Rows {
        schema: "rentgen.expense.rows/1",
        warehouse: register.warehouse,
        table,
        after: register.after,
        through: register.through,
        columns: plan
            .columns
            .into_iter()
            .map(|field| Column {
                name: field.name(),
                kind: field.kind(),
            })
            .collect(),
        rows,
    };
    if serde_json::to_vec(&result).map_err(|_| INVALID)?.len() > MAX_REPORT {
        return Err("OUTPUT_TOO_LARGE");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");

    fn request(through: u64, text: &str, parameters: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "schema":"rentgen.expense.query/1", "after":0, "through":through,
            "text":text, "parameters":parameters,
        }))
        .unwrap()
    }

    #[test]
    fn numeric_bindings_preserve_signed_safe_integers_without_coercion() {
        use Field::*;
        const LIMIT: i64 = 9_007_199_254_740_991;
        for field in [Opening, Issued, Returned, Closing, Delta] {
            for n in [-LIMIT, -4_294_967_297, 0, 4_294_967_297, LIMIT] {
                assert_eq!(field.bind(&json!(n)), Ok(Cell::Number(n)));
            }
            for n in [i64::MIN, -LIMIT - 1, LIMIT + 1, i64::MAX] {
                assert_eq!(field.bind(&json!(n)), Err(PARAMETER));
            }
        }
        for field in [Step, Revision] {
            for n in [0, 64] {
                assert_eq!(field.bind(&json!(n)), Ok(Cell::Number(n)));
            }
            for n in [-1_i64, 65, 4_294_967_297] {
                assert_eq!(field.bind(&json!(n)), Err(PARAMETER));
            }
        }
        for value in [
            json!(u64::MAX),
            json!(1.0),
            json!("0"),
            json!(false),
            Value::Null,
        ] {
            for field in [Step, Revision, Delta] {
                assert_eq!(field.bind(&value), Err(PARAMETER));
            }
        }
        assert_eq!(Origin.bind(&json!(1)), Err(PARAMETER));
    }

    #[test]
    fn empty_interval_still_checks_every_named_parameter() {
        let text = "выбрать товар из движения где ШАГ>=&шаг и ревизия<=&РЕВИЗИЯ \
                    и товар=&Товар и документ<>&документ и действие=&Действие \
                    и количество>&Количество";
        let valid = json!({"Шаг":0, "Ревизия":64, "Товар":"A".repeat(32), "Документ":"B-1",
                           "Действие":"post", "Количество":-9_007_199_254_740_991_i64});
        let run = |args| execute(INPUT, &request(0, text, args));
        assert!(run(valid.clone()).unwrap().rows.is_empty());
        for (name, bad) in [
            ("Шаг", json!(-1)),
            ("Ревизия", json!(65)),
            ("Товар", json!("A".repeat(33))),
            ("Документ", json!("B 1")),
            ("Действие", json!("POST")),
            ("Количество", json!([])),
            ("ОтменяетШаг", json!(0)),
        ] {
            let mut changed = valid.clone();
            changed[name] = bad;
            assert_eq!(run(changed).unwrap_err(), PARAMETER);
        }
        let mut renamed = valid;
        renamed.as_object_mut().unwrap().remove("Шаг");
        renamed["шаг"] = json!(0);
        assert_eq!(run(renamed).unwrap_err(), PARAMETER);
    }

    #[test]
    fn interval_bounds_never_wrap_to_a_valid_step_on_wasm32() {
        for n in [1_u64 << 32, (1_u64 << 32) + 1, u64::MAX] {
            let raw = request(n, "выбрать шаг из движения", json!({}));
            assert_eq!(execute(INPUT, &raw).unwrap_err(), "INVALID_RANGE");
            assert_eq!(execute(b"{}", &raw).unwrap_err(), "INVALID_SCENARIO");
        }
    }

    #[test]
    fn replay_observes_edits_and_rejects_corruption_beyond_the_requested_interval() {
        let raw = request(
            1,
            "выбрать количество из движения где товар=&товар",
            json!({"Товар":"CABLE"}),
        );
        let mut input: Value = serde_json::from_slice(INPUT).unwrap();
        let run = |scenario: &Value| execute(&serde_json::to_vec(scenario).unwrap(), &raw);
        assert_eq!(run(&input).unwrap().rows, [vec![json!(-12500)]]);
        input["commands"][0]["lines"][1]["milli"] = json!(7501);
        assert_eq!(run(&input).unwrap().rows, [vec![json!(-12501)]]);
        input["commands"][9]["document"] = json!("bad code");
        assert_eq!(run(&input).unwrap_err(), "INVALID_SCENARIO");
    }

    #[test]
    fn full_history_sorts_signed_milli_and_preserves_register_order_within_ties() {
        const MAX: i64 = 999_999_999_999;
        // Opening order deliberately differs from both lexical and line order.
        let opening: Vec<_> = (0..32)
            .rev()
            .map(|i| json!({"sku":format!("S{i:031}"), "milli":MAX}))
            .collect();
        let lines: Vec<_> = opening.iter().rev().cloned().collect();
        let document = "D".repeat(32);
        let commands: Vec<_> = (0..64).map(|revision| {
            let (action, items) = if revision % 2 == 0 {
                ("post", lines.as_slice())
            } else {
                ("cancel", &[][..])
            };
            json!({"document":document, "op":action, "expected_revision":revision, "lines":items})
        }).collect();
        let input = serde_json::to_vec(&json!({
            "schema":"rentgen.expense/1", "warehouse":"W".repeat(32),
            "opening":opening, "commands":commands,
        }))
        .unwrap();
        let raw = request(
            64,
            "ВЫБРАТЬ Действие, Количество, ОтменяетШаг, Товар, Документ, Шаг, Ревизия \
             ИЗ Движения ГДЕ Количество>=&Количество И Шаг<=&Шаг \
             УПОРЯДОЧИТЬ ПО Количество УБЫВ, ОтменяетШаг УБЫВ",
            json!({"Количество":-MAX, "Шаг":64}),
        );
        let result = execute(&input, &raw).unwrap();
        assert_eq!(result.rows.len(), 64 * 32);
        assert!(serde_json::to_vec(&result).unwrap().len() <= MAX_REPORT);
        for (group, rows) in result.rows.chunks_exact(32).enumerate() {
            // Cancellations by decreasing origin, then all equal postings in original order.
            let (step, op, delta, origin) = if group < 32 {
                let step = 64 - 2 * group;
                (step, "cancel", MAX, json!(step - 1))
            } else {
                (2 * (group - 32) + 1, "post", -MAX, Value::Null)
            };
            for (row, item) in rows.iter().zip(&opening) {
                let expected = json!([op, delta, origin, item["sku"], document, step, step]);
                assert_eq!(row, expected.as_array().unwrap());
            }
        }
        let raw = request(
            63,
            "выбрать возврат, расход, конечныйостаток из обороты где расход>&расход",
            json!({"Расход":31 * MAX}),
        );
        let stock = execute(&input, &raw).unwrap();
        assert_eq!(
            stock.rows,
            vec![vec![json!(31 * MAX), json!(32 * MAX), json!(0)]; 32]
        );
    }
}
