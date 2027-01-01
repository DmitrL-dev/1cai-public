use rentgen_posting_core::{
    replay,
    workspace::{advance, restore},
    MAX_SCENARIO,
};
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const ORIGINAL: &[u8] = include_bytes!("../fixtures/workspace.json");

fn sample() -> Value {
    serde_json::from_slice(ORIGINAL).unwrap()
}
fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}
fn issue(document: &str, revision: u32) -> Value {
    json!({"op":"post","document":document,"expected_revision":revision,
        "lines":[{"sku":"SOCKET","milli":1000}]})
}
fn cancel(document: &str, revision: u32) -> Value {
    json!({"op":"cancel","document":document,"expected_revision":revision,"lines":[]})
}
fn extend(extra: Vec<Value>) -> Value {
    let mut next = sample()["scenario"].take();
    next["commands"].as_array_mut().unwrap().extend(extra);
    next
}

#[test]
fn preserve_edit_text_and_selected_step_while_other_documents_move() {
    let next = extend(vec![issue("RN-004", 0), issue("RN-002", 0)]);
    let raw = serde_json::to_vec_pretty(&next).unwrap();
    let (work, trace) = advance(ORIGINAL, &raw).unwrap();
    let mut expected = sample();
    expected["scenario"] = next;
    assert_eq!(serde_json::from_str::<Value>(&work).unwrap(), expected);
    assert_eq!(trace, replay(&raw).unwrap().trace);
    assert_eq!(trace.steps[10].status, "OK");
    assert_eq!(trace.steps[11].status, "STALE_REVISION");
    assert!(trace.steps[11].movements.is_empty());
    assert_eq!(
        trace.steps[11]
            .balances
            .iter()
            .find(|line| line.sku == "SOCKET")
            .unwrap()
            .milli,
        33000
    );
    assert_eq!(advance(work.as_bytes(), &raw), Err("WORKSPACE_UNCHANGED"));
    assert_eq!(restore(work.as_bytes()), Ok((work, trace)));
}

#[test]
fn the_history_must_include_the_original_opening_and_every_attempt() {
    let mut next = extend(vec![issue("RN-004", 0)]);
    let baseline = replay(&bytes(&next)).unwrap().trace;
    // Change an already rejected line. The entire trace is identical.
    next["commands"][1]["lines"][0]["milli"] = json!(2000);
    assert_eq!(replay(&bytes(&next)).unwrap().trace, baseline);
    assert_eq!(advance(ORIGINAL, &bytes(&next)), Err("WORKSPACE_DIVERGED"));
    for (pointer, wrong) in [
        ("/warehouse", json!("OTHER")),
        ("/opening/1/milli", json!(40100)),
    ] {
        let mut other = extend(vec![issue("RN-004", 0)]);
        *other.pointer_mut(pointer).unwrap() = wrong;
        assert_eq!(advance(ORIGINAL, &bytes(&other)), Err("WORKSPACE_DIVERGED"));
    }
    let mut earlier = extend(vec![]);
    assert_eq!(
        advance(ORIGINAL, &bytes(&earlier)),
        Err("WORKSPACE_UNCHANGED")
    );
    earlier["commands"].as_array_mut().unwrap().pop();
    assert_eq!(
        advance(ORIGINAL, &bytes(&earlier)),
        Err("WORKSPACE_DIVERGED")
    );
}

#[test]
fn a_changed_revision_cannot_hide_behind_restored_balances() {
    for tail in [
        vec![cancel("RN-001", 3)],
        vec![cancel("RN-001", 3), issue("RN-001", 4)],
        vec![issue("RN-002", 2), cancel("RN-002", 3)],
        vec![issue("RN-003", 0), cancel("RN-003", 1)],
    ] {
        let raw = bytes(&extend(tail));
        let trace = replay(&raw).unwrap().trace;
        assert!(trace.steps[10..].iter().all(|s| s.status == "OK"));
        if trace.steps[10].document != "RN-001" {
            assert_eq!(
                trace.steps[9].balances,
                trace.steps.last().unwrap().balances
            );
        }
        assert_eq!(advance(ORIGINAL, &raw), Err("WORKSPACE_REVISION_CHANGED"));
    }
}

#[test]
fn first_step_and_last_available_correction_slots_are_explicit() {
    let mut fresh = sample();
    fresh["correction"] = Value::Null;
    fresh["active"] = json!("RN-002");
    fresh["scenario"]["commands"] = json!([]);
    fresh["inspected"] = json!(0);
    let mut next = fresh["scenario"].clone();
    next["commands"] = json!([issue("RN-004", 0), cancel("RN-004", 1)]);
    let (work, _) = advance(&bytes(&fresh), &bytes(&next)).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&work).unwrap()["inspected"],
        2
    );
    let tail = |n| bytes(&extend(vec![cancel("RN-004", 0); n]));
    assert!(advance(ORIGINAL, &tail(52)).is_ok());
    assert_eq!(
        advance(ORIGINAL, &tail(53)),
        Err("WORKSPACE_CORRECTION_LIMIT")
    );
    assert_eq!(advance(ORIGINAL, &tail(55)), Err("INVALID_SCENARIO"));
}

#[test]
fn neither_input_can_smuggle_a_replacement_state() {
    let next = extend(vec![issue("RN-004", 0)]);
    let raw = bytes(&next);
    let duplicate = format!(r#"{{"warehouse":"OTHER",{}"#, &next.to_string()[1..]);
    let oversized = vec![b' '; MAX_SCENARIO + 1];
    for history in [duplicate.as_bytes(), oversized.as_slice(), ORIGINAL, b"{}"] {
        assert_eq!(advance(ORIGINAL, history), Err("INVALID_SCENARIO"));
    }
    let mut bad = sample();
    bad["correction"]["expected_revision"] = json!(2);
    for work in [bytes(&bad), oversized, raw.clone()] {
        assert_eq!(advance(&work, &raw), Err("INVALID_WORKSPACE"));
    }
}

#[test]
fn cli_only_emits_a_complete_reopenable_copy() {
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/workspace.json");
    let start = |history: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
            .args(["advance-workspace", input, "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(history).unwrap();
        child.wait_with_output().unwrap()
    };
    let raw = bytes(&extend(vec![issue("RN-004", 0)]));
    let accepted = start(&raw);
    assert!(accepted.status.success() && accepted.stderr.is_empty());
    assert_eq!(
        accepted.stdout,
        advance(ORIGINAL, &raw).unwrap().0.as_bytes()
    );
    assert!(restore(&accepted.stdout).is_ok());
    let refused = start(&bytes(&extend(vec![issue("RN-003", 0)])));
    assert_eq!(refused.status.code(), Some(2));
    assert!(refused.stdout.is_empty());
    assert_eq!(refused.stderr, b"WORKSPACE_REVISION_CHANGED\n");
    assert_eq!(std::fs::read(input).unwrap(), ORIGINAL);
}
