//! A transfer binds the original bytes and every request, including rejections.
#![cfg(not(target_arch = "wasm32"))]

use rentgen_posting_core::history::{History, Operation, RequestScope};
use rentgen_posting_core::model::{Report, Scenario};
use rentgen_posting_core::transfer::plan;
use rentgen_posting_core::{application, replay, MAX_REPORT, MAX_SCENARIO};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::process::Command;

const INPUT: &[u8] = include_bytes!("../fixtures/expense.json");
const OBSERVED: &[u8] = include_bytes!("../fixtures/expected.json");
const OPENING: &[u8] = include_bytes!("../fixtures/opening.json");

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn manifest_binds_the_raw_files_and_owner_history_without_exporting_entries() {
    let prepared = plan(INPUT, OBSERVED, "MOVE1").unwrap();
    let scenario: Scenario = serde_json::from_slice(INPUT).unwrap();
    let mut history = History::new(serde_json::from_slice(OPENING).unwrap()).unwrap();
    for (index, command) in scenario.commands.into_iter().enumerate() {
        history.entries.push(Operation {
            request_id: format!("MIG-MOVE1-{:02}", index + 1),
            warehouse: "SKLAD-01".into(),
            command,
        });
    }
    assert_eq!(prepared.prefix(INPUT, 10).unwrap(), history);
    assert_eq!(
        serde_json::to_value(&prepared).unwrap(),
        json!({
            "schema": "rentgen.expense.transfer/1", "run_id": "MOVE1",
            "scenario_file_sha256": sha256(INPUT), "report_file_sha256": sha256(OBSERVED),
            "warehouse": "SKLAD-01", "steps": 10, "rejected": 5, "products": 4,
            "documents": 2, "movements": 12, "reversals": [[8, 1], [10, 7]],
            "attestation": application::attest(INPUT).unwrap(),
            "history_sha256": sha256(&serde_json::to_vec(&history).unwrap()),
        })
    );
    assert!(!format!("{prepared:?}").contains("RN-001"));
}

#[test]
fn every_checkpoint_reproduces_all_balances_and_retries_return_original_receipts() {
    let prepared = plan(INPUT, OBSERVED, "MOVE1").unwrap();
    let observed: Report = serde_json::from_slice(OBSERVED).unwrap();
    assert_eq!(prepared.steps(), 10);
    for n in 0..=prepared.steps() {
        let mut saved = prepared.prefix(INPUT, n).unwrap();
        assert_eq!(prepared.verify_prefix(INPUT, &saved), Ok(n));
        let report = saved.report().unwrap();
        assert_eq!(report.scenario.commands, observed.scenario.commands[..n]);
        assert_eq!(report.trace.steps, observed.trace.steps[..n]);
        if let Some(op) = saved.entries.last().cloned() {
            let (receipt, appended) = saved.apply(op).unwrap();
            assert!(!appended);
            assert_eq!(receipt.position, n);
            assert_eq!(receipt.request_id, prepared.key(n).unwrap());
            assert_eq!(receipt.step, observed.trace.steps[n - 1]);
            assert_eq!(prepared.verify_prefix(INPUT, &saved), Ok(n));
        }
    }
    assert_eq!(prepared.key(0), Err("INVALID_STEP"));
    for n in [11, usize::MAX] {
        assert_eq!(prepared.key(n), Err("INVALID_STEP"));
        assert_eq!(prepared.prefix(INPUT, n), Err("INVALID_STEP"));
    }
}

#[test]
fn even_equivalent_traces_do_not_authorize_a_foreign_prefix() {
    let prepared = plan(INPUT, OBSERVED, "MOVE1").unwrap();
    let other = plan(INPUT, OBSERVED, "MOVE2").unwrap();
    let original = prepared.prefix(INPUT, 7).unwrap();
    let conflict = |saved: &History| {
        assert_eq!(
            prepared.verify_prefix(INPUT, saved),
            Err("TRANSFER_CONFLICT")
        );
    };
    conflict(&other.prefix(INPUT, 7).unwrap());
    let mut changed = original.clone();
    changed.entries[0].command.lines.swap(0, 1);
    assert_eq!(
        changed.report().unwrap().trace,
        original.report().unwrap().trace
    );
    conflict(&changed);

    let mut peer = prepared.prefix(INPUT, 6).unwrap();
    peer.apply_scoped(RequestScope::Peer(42), original.entries[6].clone())
        .unwrap();
    assert_eq!(peer.report(), original.report());
    conflict(&peer);
    let mut duplicate = original.clone();
    duplicate.entries[1].request_id = prepared.key(1).unwrap();
    conflict(&duplicate);
    let mut changed = original;
    changed.initial.opening[0].milli += 1;
    conflict(&changed);
    let mut later = prepared.prefix(INPUT, 10).unwrap();
    let mut op = later.entries[0].clone();
    op.request_id = "LATER".into();
    assert!(later.apply(op).unwrap().1);
    conflict(&later);
}

#[test]
fn an_empty_checkpoint_requires_a_separate_plan_digest() {
    let report = serde_json::to_vec(&replay(OPENING).unwrap()).unwrap();
    let prepared = plan(OPENING, &report, "A").unwrap();
    let saved = prepared.prefix(OPENING, 0).unwrap();
    assert_eq!(prepared.steps(), 0);
    assert_eq!(prepared.key(1), Err("INVALID_STEP"));
    assert!(saved.entries.is_empty());
    let other = plan(OPENING, &report, "B").unwrap();
    let padded = plan(OPENING, &[report.as_slice(), b"\n"].concat(), "A").unwrap();
    for candidate in [other, padded] {
        assert_eq!(candidate.verify_prefix(OPENING, &saved), Ok(0));
        assert_ne!(candidate.digest().unwrap(), prepared.digest().unwrap());
    }
    let input = [OPENING, b" "].concat();
    assert_eq!(prepared.prefix(&input, 0), Err("TRANSFER_MISMATCH"));
    assert_eq!(
        prepared.verify_prefix(&input, &saved),
        Err("TRANSFER_MISMATCH")
    );
}

#[test]
fn malformed_inputs_and_tampering_before_the_final_balance_fail_closed() {
    for id in ["", "lower", "U1:X", "A B", "123456789012345678901"] {
        assert_eq!(plan(INPUT, OBSERVED, id), Err("INVALID_RUN_ID"));
    }
    let mut large = INPUT.to_vec();
    large.resize(MAX_SCENARIO + 1, b' ');
    assert_eq!(plan(&large, OBSERVED, "A"), Err("INVALID_SCENARIO"));
    let mut large = OBSERVED.to_vec();
    large.resize(MAX_REPORT + 1, b' ');
    assert_eq!(plan(INPUT, &large, "A"), Err("INVALID_REPORT"));
    assert_eq!(plan(INPUT, b"{}", "A"), Err("INVALID_REPORT"));
    let changes: &[fn(&mut Report)] = &[
        |r| r.scenario.commands[0].lines.swap(0, 1),
        |r| r.trace.steps[5].status = "OK".into(),
        |r| r.trace.steps[5].balances[0].milli += 1,
        |r| r.trace.steps[7].movements[0].delta_milli -= 1,
    ];
    for change in changes {
        let mut report: Report = serde_json::from_slice(OBSERVED).unwrap();
        change(&mut report);
        let bytes = serde_json::to_vec(&report).unwrap();
        assert_eq!(plan(INPUT, &bytes, "A"), Err("TRANSFER_MISMATCH"));
    }
}

#[test]
fn resuming_the_last_cancellation_at_capacity_keeps_every_posting_link() {
    let mut scenario: Scenario = serde_json::from_slice(INPUT).unwrap();
    let template = std::mem::take(&mut scenario.commands);
    for revision in 0..64 {
        let mut command = template[if revision % 2 == 0 { 0 } else { 7 }].clone();
        command.expected_revision = revision;
        scenario.commands.push(command);
    }
    let input = serde_json::to_vec(&scenario).unwrap();
    let report = serde_json::to_vec(&replay(&input).unwrap()).unwrap();
    let prepared = plan(&input, &report, "MOVE_1234567890-ABCD").unwrap();
    assert_eq!(prepared.key(64).unwrap(), "MIG-MOVE_1234567890-ABCD-64");
    let pairs: Vec<_> = (1..=32).map(|n| [2 * n, 2 * n - 1]).collect();
    assert_eq!(
        serde_json::to_value(&prepared).unwrap()["reversals"],
        json!(pairs)
    );
    let mut saved = prepared.prefix(&input, 63).unwrap();
    assert_eq!(prepared.verify_prefix(&input, &saved), Ok(63));
    let complete = prepared.prefix(&input, 64).unwrap();
    let (receipt, appended) = saved.apply(complete.entries[63].clone()).unwrap();
    assert!(appended);
    assert_eq!(receipt.step.balances, scenario.opening);
    assert_eq!(saved, complete);
    assert_eq!(prepared.verify_prefix(&input, &saved), Ok(64));
}

#[test]
fn cli_emits_the_exact_digest_input_or_only_an_error_code() {
    let cli = |input: &str, run: &str| {
        Command::new(env!("CARGO_BIN_EXE_rentgen-expense"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["transfer-plan", input, "fixtures/expected.json", run])
            .output()
            .unwrap()
    };
    let output = cli("fixtures/expense.json", "MOVE1");
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let prepared = plan(INPUT, OBSERVED, "MOVE1").unwrap();
    let mut expected = serde_json::to_vec(&prepared).unwrap();
    expected.push(b'\n');
    assert_eq!(output.stdout, expected);
    assert_eq!(prepared.digest().unwrap(), sha256(&output.stdout));
    for (input, id, message) in [
        ("fixtures/expense.json", "bad", "INVALID_RUN_ID"),
        ("fixtures/opening.json", "MOVE1", "TRANSFER_MISMATCH"),
        ("-", "MOVE1", "USAGE: rentgen-expense --help"),
    ] {
        let output = cli(input, id);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, format!("{message}\n").as_bytes());
    }
}
