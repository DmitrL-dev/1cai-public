//! Check query projections against the hand-written warehouse movements.
#![cfg(not(target_arch = "wasm32"))]

use rentgen_posting_core::query::execute;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const QUERY: &[u8] = include_bytes!("../fixtures/query.json");
const INPUT_FILE: &str = "fixtures/expense.json";
const QUERY_FILE: &str = "fixtures/query.json";
const TURNOVER: &str =
    "ВЫБРАТЬ Товар, НачальныйОстаток, Расход, Возврат, КонечныйОстаток ИЗ Обороты";

fn request(after: usize, through: usize, text: &str, parameters: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema":"rentgen.expense.query/1", "after":after, "through":through,
        "text":text, "parameters":parameters,
    }))
    .unwrap()
}

fn select(after: usize, through: usize, text: &str, parameters: Value) -> Value {
    let raw = request(after, through, text, parameters);
    serde_json::to_value(execute(INPUT, &raw).unwrap()).unwrap()
}

fn cli(input: &str, query: &str, stdin: &[u8], error: Option<&str>) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["query", input, query])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let output = child.wait_with_output().unwrap();
    if let Some(code) = error {
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, format!("{code}\n").as_bytes());
    } else {
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
    }
    output.stdout
}

#[test]
fn fixture_matches_the_library_and_both_stdin_positions() {
    let answer = execute(INPUT, QUERY).unwrap();
    assert_eq!(
        serde_json::to_value(&answer).unwrap(),
        json!({
            "schema":"rentgen.expense.rows/1", "warehouse":"SKLAD-01",
            "table":"Обороты", "after":6, "through":8,
            "columns":[
                {"name":"Товар","kind":"sku"}, {"name":"НачальныйОстаток","kind":"milli"},
                {"name":"Расход","kind":"milli"}, {"name":"Возврат","kind":"milli"},
                {"name":"КонечныйОстаток","kind":"milli"}
            ],
            "rows":[["CABLE",107500,7500,12500,112500]]
        })
    );
    let mut wire = serde_json::to_vec(&answer).unwrap();
    wire.push(b'\n');
    assert_eq!(cli(INPUT_FILE, QUERY_FILE, b"", None), wire);
    assert_eq!(cli("-", QUERY_FILE, INPUT, None), wire);
    assert_eq!(cli(INPUT_FILE, "-", QUERY, None), wire);
    cli("-", "-", b"", Some("USAGE: rentgen-expense --help"));
}

#[test]
fn movements_keep_signed_quantities_and_links_outside_the_interval() {
    let text =
        "ВЫБРАТЬ Шаг, Документ, Ревизия, Действие, Товар, Количество, ОтменяетШаг ИЗ Движения";
    assert_eq!(
        select(6, 8, text, json!({})),
        json!({
            "schema":"rentgen.expense.rows/1", "warehouse":"SKLAD-01",
            "table":"Движения", "after":6, "through":8,
            "columns":[
                {"name":"Шаг","kind":"step"}, {"name":"Документ","kind":"document"},
                {"name":"Ревизия","kind":"revision"}, {"name":"Действие","kind":"action"},
                {"name":"Товар","kind":"sku"}, {"name":"Количество","kind":"milli"},
                {"name":"ОтменяетШаг","kind":"origin"}
            ],
            "rows":[
                [7,"RN-002",1,"post","CABLE",-7500,null],
                [7,"RN-002",1,"post","SWITCH",-3000,null],
                [7,"RN-002",1,"post","DUCT",-15000,null],
                [8,"RN-001",2,"cancel","CABLE",12500,1],
                [8,"RN-001",2,"cancel","SOCKET",4000,1]
            ]
        })
    );
}

#[test]
fn empty_and_rejected_intervals_retain_stock_but_have_no_movements() {
    for after in [1, 6] {
        let empty = select(after, 6, "ВЫБРАТЬ Шаг ИЗ Движения", json!({}));
        assert_eq!(empty["rows"], json!([]));
        assert_eq!(empty["columns"], json!([{"name":"Шаг","kind":"step"}]));
        assert_eq!(
            select(after, 6, TURNOVER, json!({}))["rows"],
            json!([
                ["CABLE", 107500, 0, 0, 107500],
                ["SOCKET", 36000, 0, 0, 36000],
                ["SWITCH", 24000, 0, 0, 24000],
                ["DUCT", 75000, 0, 0, 75000]
            ])
        );
    }
}

#[test]
fn hidden_filters_and_sort_keys_preserve_duplicates_and_ties() {
    let text = "выбрать тОВар из движения где шаг >= &шаг и Действие <> &Действие \
                упорядочить по Шаг убыв, Количество возр";
    let result = select(0, 10, text, json!({"Шаг":7,"Действие":"cancel"}));
    assert_eq!(result["table"], "Движения");
    assert_eq!(result["columns"], json!([{"name":"Товар","kind":"sku"}]));
    assert_eq!(
        result["rows"],
        json!([["SOCKET"], ["CABLE"], ["DUCT"], ["CABLE"], ["SWITCH"]])
    );
    let origins = "ВЫБРАТЬ ОтменяетШаг, Шаг ИЗ Движения ГДЕ Товар = &Товар \
                   УПОРЯДОЧИТЬ ПО ОтменяетШаг";
    let result = select(6, 10, origins, json!({"Товар":"CABLE"}));
    assert_eq!(
        result["rows"],
        json!([[null, 7], [null, 9], [1, 8], [7, 10]])
    );
}

#[test]
fn comparisons_use_signed_milli_in_register_order() {
    for (op, rows) in [
        ("=", json!([[-7500]])),
        ("<>", json!([[-3000], [-15000], [12500], [4000]])),
        ("<", json!([[-15000]])),
        ("<=", json!([[-7500], [-15000]])),
        (">", json!([[-3000], [12500], [4000]])),
        (">=", json!([[-7500], [-3000], [12500], [4000]])),
    ] {
        let text = format!("ВЫБРАТЬ Количество ИЗ Движения ГДЕ Количество {op} &Количество");
        assert_eq!(
            select(6, 8, &text, json!({"Количество":-7500}))["rows"],
            rows,
            "{op}"
        );
    }
}

#[test]
fn parameters_require_exact_names_types_and_unique_bindings() {
    let text = "ВЫБРАТЬ Товар ИЗ Обороты ГДЕ Товар = &Товар";
    for args in [json!({}), json!({"Товар":"CABLE","Расход":7500})] {
        let raw = request(6, 8, text, args);
        assert_eq!(execute(INPUT, &raw).unwrap_err(), "INVALID_QUERY_PARAMETER");
        cli(INPUT_FILE, "-", &raw, Some("INVALID_QUERY_PARAMETER"));
    }
    let duplicate = r#"{"schema":"rentgen.expense.query/1","after":6,"through":8,
        "text":"ВЫБРАТЬ Товар ИЗ Обороты ГДЕ Товар = &Товар",
        "parameters":{"Товар":"CABLE","\u0422овар":"CABLE"}}"#;
    for raw in [
        duplicate.as_bytes().to_vec(),
        request(6, 8, text, json!({"товар":"CABLE"})),
        request(6, 8, text, json!({"Товар":null})),
        request(6, 8, text, json!({"Товар":7})),
        request(
            6,
            8,
            "ВЫБРАТЬ Товар ИЗ Движения ГДЕ Шаг = &Шаг",
            json!({"Шаг":"7"}),
        ),
    ] {
        assert!(matches!(
            execute(INPUT, &raw),
            Err("INVALID_QUERY" | "INVALID_QUERY_PARAMETER")
        ));
    }
}

#[test]
fn bad_envelopes_ranges_and_oversize_requests_produce_no_rows() {
    for (after, through) in [(8, 7), (0, 11), (11, 11)] {
        let raw = request(after, through, TURNOVER, json!({}));
        assert_eq!(execute(INPUT, &raw).unwrap_err(), "INVALID_RANGE");
        cli(INPUT_FILE, "-", &raw, Some("INVALID_RANGE"));
    }
    let mut padded = QUERY.to_vec();
    padded.resize(16 * 1024, b' ');
    assert!(execute(INPUT, &padded).is_ok());
    padded.push(b' ');
    let mut extra: Value = serde_json::from_slice(QUERY).unwrap();
    extra["rows"] = json!([["untrusted"]]);
    for raw in [padded, serde_json::to_vec(&extra).unwrap(), b"{}".to_vec()] {
        assert_eq!(execute(INPUT, &raw).unwrap_err(), "INVALID_QUERY");
        cli(INPUT_FILE, "-", &raw, Some("INVALID_QUERY"));
    }
    let report = include_bytes!("../fixtures/expected.json");
    assert_eq!(execute(report, QUERY).unwrap_err(), "INVALID_SCENARIO");
    cli(
        "fixtures/expected.json",
        QUERY_FILE,
        b"",
        Some("INVALID_SCENARIO"),
    );
}
