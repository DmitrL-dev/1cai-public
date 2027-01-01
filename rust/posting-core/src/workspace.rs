//! The offline form can carry unfinished input separately from the accepted
//! scenario. Only replaying the history produces document states and balances.
//! Neither opening the copy nor canonicalizing it submits a draft.
use crate::{
    decode, ledger,
    model::{Scenario, Trace},
    MAX_SCENARIO,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const SCHEMA: &str = "rentgen.expense.workspace/1";
const INVALID: &str = "INVALID_WORKSPACE";
const MAX_DRAFTS: usize = 32;
const MAX_INPUT: usize = 32;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Workspace {
    schema: String,
    scenario: Scenario,
    active: String,
    // One-based. A zero selection is possible only with an empty history.
    inspected: usize,
    drafts: Vec<Draft>,
    correction: Option<Correction>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    document: String,
    rows: Vec<Row>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Correction {
    warehouse: String,
    document: String,
    expected_revision: u32,
    rows: Vec<Row>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    sku: String,
    // May still be empty, contain a trailing separator or too many decimals.
    // Never convert to thousandths before the user submits the document.
    value: String,
}

fn valid_rows(rows: &[Row]) -> bool {
    (ledger::MIN_ITEMS..=ledger::MAX_ITEMS).contains(&rows.len())
        && rows.iter().all(|row| {
            ledger::valid_code(&row.sku)
                && row.value.len() <= MAX_INPUT
                && row
                    .value
                    .bytes()
                    .all(|c| matches!(c, b'0'..=b'9' | b'.' | b',' | b' '))
        })
}

fn validated(raw: &[u8]) -> Result<(Workspace, Trace), &'static str> {
    let work: Workspace = decode(raw, MAX_SCENARIO).ok_or(INVALID)?;
    let trace = ledger::run(&work.scenario).map_err(|_| INVALID)?;
    validate(&work, &trace)?;
    Ok((work, trace))
}

fn validate(work: &Workspace, trace: &Trace) -> Result<(), &'static str> {
    if work.schema != SCHEMA || !ledger::valid_code(&work.active) || work.drafts.len() > MAX_DRAFTS
    {
        return Err(INVALID);
    }
    let n = trace.steps.len();
    if work.inspected > n || (work.inspected == 0) != (n == 0) {
        return Err(INVALID);
    }
    let posted = |code: &str| {
        trace
            .steps
            .iter()
            .rev()
            .find(|step| step.document == code)
            .filter(|step| step.posted)
    };
    let mut documents = BTreeSet::new();
    for draft in &work.drafts {
        if !ledger::valid_code(&draft.document)
            || !documents.insert(draft.document.as_str())
            || posted(&draft.document).is_some()
            || !valid_rows(&draft.rows)
        {
            return Err(INVALID);
        }
    }
    let current = posted(&work.active);
    if current.is_none() && !documents.contains(work.active.as_str()) {
        return Err(INVALID);
    }
    if let Some(edit) = &work.correction {
        if n + 2 > ledger::MAX_COMMANDS
            || edit.document != work.active
            || edit.warehouse != work.scenario.warehouse
            || current.map(|step| step.revision) != Some(edit.expected_revision)
            || !valid_rows(&edit.rows)
        {
            return Err(INVALID);
        }
    }
    Ok(())
}

fn encode(work: &Workspace) -> Result<String, &'static str> {
    let copy = serde_json::to_string(work).map_err(|_| INVALID)?;
    if copy.len() > MAX_SCENARIO {
        return Err(INVALID);
    }
    Ok(copy)
}

/// Return the canonical portable copy and a separately derived, read-only trace.
/// Never accept a supplied trace, movements or balances as a source of truth.
pub fn restore(raw: &[u8]) -> Result<(String, Trace), &'static str> {
    let (work, trace) = validated(raw)?;
    Ok((encode(&work)?, trace))
}

/// Replace only the history with a strict continuation. A matching stock
/// balance does not establish ancestry: failed commands and line order count.
/// Revisions protect even drafts whose document was posted and then cancelled.
pub fn advance(raw: &[u8], history: &[u8]) -> Result<(String, Trace), &'static str> {
    let (mut work, before) = validated(raw)?;
    let crate::model::Report { scenario, trace } = crate::replay(history)?;
    let old = &work.scenario;
    if scenario.schema != old.schema
        || scenario.warehouse != old.warehouse
        || scenario.opening != old.opening
        || !scenario.commands.starts_with(&old.commands)
    {
        return Err("WORKSPACE_DIVERGED");
    }
    if scenario.commands.len() == old.commands.len() {
        return Err("WORKSPACE_UNCHANGED");
    }
    let revision = |steps: &Trace, document: &str| {
        steps
            .steps
            .iter()
            .rev()
            .find(|s| s.document == document)
            .map_or(0, |s| s.revision)
    };
    for document in
        std::iter::once(&work.active).chain(work.drafts.iter().map(|draft| &draft.document))
    {
        if revision(&before, document) != revision(&trace, document) {
            return Err("WORKSPACE_REVISION_CHANGED");
        }
    }
    if work.correction.is_some() && trace.steps.len() + 2 > ledger::MAX_COMMANDS {
        return Err("WORKSPACE_CORRECTION_LIMIT");
    }
    work.scenario = scenario;
    if work.inspected == 0 {
        work.inspected = trace.steps.len();
    }
    validate(&work, &trace)?;
    Ok((encode(&work)?, trace))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const INPUT: &[u8] = include_bytes!("../fixtures/workspace.json");

    fn sample() -> Value {
        serde_json::from_slice(INPUT).unwrap()
    }

    fn reject(value: &Value) {
        assert_eq!(restore(&serde_json::to_vec(value).unwrap()), Err(INVALID));
    }

    #[test]
    fn unfinished_rows_and_correction_never_change_the_ledger() {
        let (text, trace) = restore(INPUT).unwrap();
        let report = crate::replay(include_bytes!("../fixtures/expense.json")).unwrap();
        let actual: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(actual, sample());
        assert_eq!(
            actual["scenario"],
            serde_json::to_value(&report.scenario).unwrap()
        );
        assert_eq!(trace, report.trace);
        assert_eq!(trace.steps.len(), 10);
        assert_eq!(actual["drafts"][0]["rows"][0]["value"], "12,");
        assert_eq!(actual["drafts"][0]["rows"][1]["value"], "");
        assert_eq!(actual["drafts"][0]["rows"][2]["value"], " 07.50 ");
        assert_eq!(actual["drafts"][1]["rows"][0]["value"], "0,0001");
        assert_eq!(restore(text.as_bytes()), Ok((text, trace)));
    }

    #[test]
    fn reopen_an_empty_ledger_or_a_posted_document_without_pending_edits() {
        let mut body = sample();
        body["drafts"] = json!([]);
        body["correction"] = Value::Null;
        let bytes = |v: &Value| serde_json::to_vec(v).unwrap();
        assert!(restore(&bytes(&body)).is_ok());
        body["scenario"]["commands"] = json!([]);
        body["inspected"] = json!(0);
        reject(&body);
        body["drafts"] = json!([{"document":"RN-001","rows":[{"sku":"CABLE","value":""}]}]);
        assert!(restore(&bytes(&body)).unwrap().1.steps.is_empty());
        body["inspected"] = json!(1);
        reject(&body);
    }

    #[test]
    fn a_duplicate_posted_or_missing_draft_and_a_stale_edit_are_refused() {
        for (path, bad) in [
            ("/schema", json!("rentgen.expense/1")),
            ("/scenario/opening/0/milli", json!(-1)),
            ("/scenario/commands/6/expected_revision", json!(65)),
            ("/inspected", json!(0)),
            ("/inspected", json!(11)),
            ("/active", json!("RN-099")),
            ("/active", json!("RN-002")),
            ("/drafts/0/document", json!("RN-003")),
            ("/drafts/0/document", json!("RN-001")),
            ("/drafts/0/document", json!("bad")),
            ("/drafts/0/rows", json!([])),
            ("/drafts/0/rows/0/sku", json!("кабель")),
            ("/drafts/0/rows/0/value", json!(1)),
            ("/drafts/0/rows/0/value", json!("1\n2")),
            ("/drafts/0/rows/0/value", json!("1".repeat(MAX_INPUT + 1))),
            ("/correction/document", json!("RN-002")),
            ("/correction/warehouse", json!("WRONG")),
            ("/correction/expected_revision", json!(1)),
            ("/correction/rows/0/value", json!("<b>")),
            ("/correction/rows", json!([])),
        ] {
            let mut copy = sample();
            *copy.pointer_mut(path).unwrap() = bad;
            reject(&copy);
        }
        let mut copy = sample();
        copy["active"] = json!("RN-002");
        copy["correction"]["document"] = json!("RN-002");
        copy["correction"]["expected_revision"] = json!(2);
        reject(&copy);
        copy["correction"] = Value::Null;
        assert!(restore(&serde_json::to_vec(&copy).unwrap()).is_ok());
        copy["drafts"] = json!([]);
        reject(&copy);
    }

    #[test]
    fn enforce_bounds_on_edit_history_draft_count_lines_and_text() {
        let mut copy = sample();
        let command = copy["scenario"]["commands"][1].clone();
        let commands = copy["scenario"]["commands"].as_array_mut().unwrap();
        commands.resize(ledger::MAX_COMMANDS - 2, command.clone());
        assert!(restore(&serde_json::to_vec(&copy).unwrap()).is_ok());
        copy["scenario"]["commands"]
            .as_array_mut()
            .unwrap()
            .push(command);
        reject(&copy);
        let rows =
            vec![json!({"sku":"X".repeat(32),"value":"0".repeat(MAX_INPUT)}); ledger::MAX_ITEMS];
        let drafts = (0..MAX_DRAFTS)
            .map(|i| json!({"document":format!("D-{i}"),"rows":rows}))
            .collect::<Vec<_>>();
        copy = sample();
        copy["drafts"] = json!(drafts);
        assert!(restore(&serde_json::to_vec(&copy).unwrap()).is_ok());
        copy["drafts"]
            .as_array_mut()
            .unwrap()
            .push(sample()["drafts"][0].clone());
        reject(&copy);
        copy["drafts"] = json!(drafts);
        copy["drafts"][0]["rows"]
            .as_array_mut()
            .unwrap()
            .push(rows[0].clone());
        reject(&copy);
    }

    #[test]
    fn the_largest_compact_copy_fits_even_with_all_draft_slots_in_use() {
        let name = "X".repeat(ledger::MAX_CODE_LEN);
        let code = |i: usize| format!("{i:0width$}", width = ledger::MAX_CODE_LEN);
        let opening = (0..ledger::MAX_ITEMS)
            .map(|i| json!({"sku":code(i), "milli":ledger::MAX_MILLI}))
            .collect::<Vec<_>>();
        let rows = vec![json!({"sku":name,"value":"0".repeat(MAX_INPUT)}); ledger::MAX_ITEMS];
        let drafts = (0..MAX_DRAFTS)
            .map(|i| json!({"document":code(i), "rows":rows}))
            .collect::<Vec<_>>();
        let post = json!({"op":ledger::POST,"document":name,"expected_revision":ledger::MAX_COMMANDS,"lines":opening});
        let mut copy: Workspace = serde_json::from_value(json!({
            "schema":SCHEMA, "active":name, "inspected":ledger::MAX_COMMANDS, "drafts":drafts,
            "scenario":{"schema":ledger::SCENARIO_SCHEMA,"warehouse":name,"opening":opening,
                "commands":vec![post;ledger::MAX_COMMANDS]},
            "correction":{"warehouse":name,"document":name,"expected_revision":ledger::MAX_COMMANDS,"rows":rows}
        })).unwrap();
        // Conservative bound. All 64 posts leave no room to apply an edit.
        let bound = serde_json::to_vec(&copy).unwrap();
        assert!(bound.len() <= MAX_SCENARIO);
        assert_eq!(restore(&bound), Err(INVALID));

        // Post once, retain the other attempts as refusals and check both
        // legal limits: a full history and room for one cancel/repost.
        let correction = copy.correction.take().unwrap();
        copy.scenario.commands[0].expected_revision = 0;
        for edit in [None, Some(correction)] {
            if let Some(mut edit) = edit {
                copy.inspected -= 2;
                copy.scenario.commands.truncate(copy.inspected);
                edit.expected_revision = 1;
                copy.correction = Some(edit);
            }
            let raw = serde_json::to_vec(&copy).unwrap();
            let (canonical, trace) = restore(&raw).unwrap();
            assert_eq!(canonical.as_bytes(), raw.as_slice());
            assert_eq!(trace.steps.len(), copy.inspected);
            assert_eq!(trace.steps[0].movements.len(), ledger::MAX_ITEMS);
            assert!(trace.steps.last().unwrap().posted);
        }
    }

    #[test]
    fn the_wire_format_is_strict_even_for_unfinished_input() {
        let mut copy = sample();
        copy["trace"] = json!({});
        reject(&copy);
        let mut copy = sample();
        copy["correction"] = Value::Null;
        copy.as_object_mut().unwrap().remove("correction");
        reject(&copy);
        let mut copy = sample();
        copy["drafts"][0]["rows"][0] = json!(["CABLE", "1"]);
        reject(&copy);
        let raw = serde_json::to_string(&sample()).unwrap();
        let duplicate = raw.replacen(r#""value":"12,""#, r#""value":"0","value":"12,""#, 1);
        assert_ne!(duplicate, raw);
        assert_eq!(restore(duplicate.as_bytes()), Err(INVALID));
        let mut bytes = INPUT.to_vec();
        bytes.resize(MAX_SCENARIO, b' ');
        assert!(restore(&bytes).is_ok());
        bytes.push(b' ');
        assert_eq!(restore(&bytes), Err(INVALID));
        assert_eq!(restore(&[0xff]), Err(INVALID));
    }
}
