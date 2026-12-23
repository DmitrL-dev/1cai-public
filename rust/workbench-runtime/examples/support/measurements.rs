//! Shared contract for the Windows install verifier and the package gate.
use serde_json::{json, Value};

pub const BASE: &str = "0c6b93de5460d09c6f360a07fa024a07030e7012";
pub const TRIALS: usize = 6;
pub const MODULE: &str = "module_source";
pub const CASES: [&str; 8] = [
    "cold",
    "reopen",
    "delta",
    "reopen_delta",
    "two_sources",
    "metadata_cold",
    "metadata_reopen",
    MODULE,
];
const READS: [u64; CASES.len()] = [7, 0, 1, 0, 2, 5, 0, 3];

fn exact_distinct_ids(inputs: &Value, keys: &[&str]) -> bool {
    inputs.as_object().is_some_and(|v| v.len() == keys.len())
        && keys.iter().enumerate().all(|(i, key)| {
            inputs[key].as_str().is_some_and(|id| {
                id.len() == 64
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && keys[..i].iter().all(|other| inputs[other] != id)
            })
        })
}

pub fn module_inputs_valid(inputs: &Value) -> bool {
    exact_distinct_ids(inputs, &["base", "upstream", "draft"])
}

pub fn git_proof_valid(proof: &Value) -> bool {
    exact_distinct_ids(
        proof,
        &[
            "plan_id",
            "evidence_id",
            "comparison_id",
            "selection_id",
            "selection_evidence_id",
            "resolution_id",
            "resolution_comparison_id",
            "merge_evidence_id",
            "merge_comparison_id",
            "merge_resolution_evidence_id",
            "merge_resolution_comparison_id",
            "file_plan_id",
            "file_evidence_id",
            "common_review_id",
            "form_review_id",
            "renamed_plan_id",
            "renamed_evidence_id",
            "move_review_id",
            "xml_review_id",
            "edt_review_id",
            "layer_review_id",
        ],
    )
}

pub fn session_counts_valid(counts: &Value) -> bool {
    counts.as_object().is_some_and(|v| v.len() == CASES.len())
        && CASES.iter().zip(READS).all(|(&key, reads)| {
            counts[key] == json!({"__enter__":1,"read_source":reads,"__exit__":1})
        })
}

fn median(mut values: [u64; TRIALS]) -> u64 {
    values.sort_unstable();
    values[TRIALS / 2 - 1].midpoint(values[TRIALS / 2])
}

/// A Python launcher and its workers all count towards Job totals. Count the
/// actual Core sessions separately, then check process reduction for each pair.
pub fn medians(samples: &[Value]) -> Option<Value> {
    if samples.len() != CASES.len() * TRIALS * 2 {
        return None;
    }
    let mut out = json!({});
    for (i, case) in CASES.iter().copied().enumerate() {
        let mut rows = samples.iter().filter(|m| m["case"] == case);
        let mut data = [[[0; 3]; 2]; TRIALS];
        for (trial, pair) in data.iter_mut().enumerate() {
            for kind in [trial % 2, 1 - trial % 2] {
                let row = rows.next()?;
                if row["trial"] != trial || row["path"] != ["before", "after"][kind] {
                    return None;
                }
                for (k, key) in ["elapsed_us", "peak_job_bytes", "processes"]
                    .iter()
                    .enumerate()
                {
                    pair[kind][k] = row[*key].as_u64().filter(|n| *n > 0)?;
                }
            }
            let (before, after) = (pair[0][2], pair[1][2]);
            if (i < 4 && before < 4 + READS[i]) || ((i <= 4 || case == MODULE) && after >= before) {
                return None;
            }
        }
        for (kind, label) in ["before", "after"].into_iter().enumerate() {
            let [time, peak, processes] = [0, 1, 2].map(|k| median(data.map(|pair| pair[kind][k])));
            out[case][label] =
                json!({"elapsed_us":time,"peak_job_bytes":peak,"processes":processes});
        }
    }
    Some(out)
}

#[cfg(test)]
pub fn fixture() -> Value {
    let mut counts = json!({});
    let mut samples = vec![];
    for (case, reads) in CASES.into_iter().zip(READS) {
        counts[case] = json!({"__enter__":1,"read_source":reads,"__exit__":1});
        for trial in 0..TRIALS {
            for kind in [trial % 2, 1 - trial % 2] {
                samples.push(
                    json!({"case":case,"trial":trial,"path":(["before","after"][kind]),
                    "elapsed_us":trial+1,"peak_job_bytes":100+trial,"processes":([13,2][kind])}),
                );
            }
        }
    }
    json!({"baseline_commit":BASE,"session_counts":counts,"medians":medians(&samples).unwrap(),"samples":samples})
}

#[test]
fn verifies_every_pair_and_every_session() {
    let mut report = fixture();
    let counts = &mut report["session_counts"];
    assert!(session_counts_valid(counts));
    counts[MODULE]["read_source"] = json!(4);
    assert!(!session_counts_valid(counts));
    counts[MODULE]["read_source"] = json!(3);
    counts["metadata_reopen"]["read_source"] = json!(1);
    assert!(!session_counts_valid(counts));
    let samples = report["samples"].as_array_mut().unwrap();
    assert_eq!(medians(samples).unwrap()["cold"]["after"]["elapsed_us"], 3);
    assert!(medians(&samples[1..]).is_none());
    let joint = samples
        .iter()
        .position(|s| s["case"] == MODULE && s["path"] == "after")
        .unwrap();
    samples[joint]["processes"] = json!(13);
    assert!(medians(samples).is_none());
    samples[joint]["processes"] = json!(2);
    samples.swap(0, 1);
    assert!(medians(samples).is_none());
    samples.swap(1, 0);
    samples[1]["processes"] = json!(13);
    assert!(medians(samples).is_none());
    samples[1]["processes"] = json!(2);
    samples[1]["peak_job_bytes"] = json!(0);
    assert!(medians(samples).is_none());
}
