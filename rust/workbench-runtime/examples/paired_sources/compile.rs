//! Private two-version cost control. Keep synthetic reports and source
//! bytes in memory only. No native compilation or installation is timed.
use super::{digest, fs, hex, json, measure, summarize, TRIALS};

pub(super) fn run(mut args: Vec<String>, prior: (String, String, String)) {
    if args.get(9).is_some_and(|v| v == "--saved-run") {
        let [_, run, operation, binding]: [String; 4] = args.split_off(9).try_into().unwrap();
        return compare_saved(args, prior, run, operation, binding);
    }
    let [python, launcher, registry, library, hash, project, run, draft, executable]: [String; 9] =
        args.try_into().unwrap();
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), hash);
    let paths = ["before", "ordinary", "verified"];
    let common = [
        "--registry",
        &registry,
        "--project",
        &project,
        "--operation-id",
        &run,
    ];
    let strict = [
        "--verify-draft-id",
        draft.as_str(),
        "--revision",
        "1",
        "--platform-sha256",
        &executable,
        "--semantic-module",
        &library,
        "--semantic-sha256",
        &hash,
    ];
    let mut saved = None;
    let mut proof = None;
    let mut samples = vec![];
    for trial in 0..TRIALS {
        for n in 0..paths.len() {
            let i = position(trial, n);
            let entry = if i == 0 { &prior.0 } else { &launcher };
            let (time, mem, result) = measure(
                &python,
                entry,
                "proposal-platform-result",
                &common,
                if i == 2 { &strict } else { &[] },
            );
            if i == 2 {
                let check = &result["compile_inputs"];
                assert!(
                    check["status"] == "diagnostics"
                        && check["revision"] == 1
                        && check["draft_id"] == draft
                        && check["run_id"] == run
                        && check["write_allowed"] == false
                        && check["live_verified"] == false
                        && proof.get_or_insert_with(|| check.clone()) == check
                );
            } else {
                assert!(
                    result["status"] == "completed"
                        && result["run_id"] == run
                        && *saved.get_or_insert_with(|| result.clone()) == result
                );
            }
            samples.push(
                json!({"trial":trial,"path":paths[i],"elapsed_us":time,"peak_rss_bytes":mem}),
            );
        }
    }
    let proof = proof.unwrap();
    let saved = saved.unwrap();
    for name in [
        "report_sha256",
        "platform_executable_sha256",
        "baseline_input_sha256",
        "candidate_input_sha256",
        "candidate_sha256",
        "proposal_content_id",
    ] {
        assert_eq!(proof[name], saved["report"][name]);
    }
    println!(
        "{}",
        json!({"method":"synthetic-compile-inputs-v1","installed":false,"native_executed":false,
        "files":proof["files"],"module_sha256":hash, "samples":samples,"medians":summarize(&samples,&paths)})
    );
}

fn position(trial: usize, n: usize) -> usize {
    (trial / 2 + if trial.is_multiple_of(2) { n } else { 2 - n }) % 3
}

/// Compare real CLI processes for the same draft and retained trees. The old
/// reader never sees the new request format. All six orderings are covered.
fn compare_saved(
    args: Vec<String>,
    prior: (String, String, String),
    run: String,
    operation: String,
    binding: String,
) {
    let [python, launcher, registry, library, hash, project, legacy, draft, executable]: [String;
        9] = args.try_into().unwrap();
    assert_ne!(run, legacy);
    assert_eq!(hex(digest(&fs::read(&library).unwrap())), hash);
    let paths = ["before", "legacy", "bound"];
    let mut samples = Vec::with_capacity(TRIALS * 3);
    let mut proofs = [None, None, None];
    for trial in 0..TRIALS {
        for n in 0..3 {
            let i = position(trial, n);
            let (entry, module, sha) = if i == 0 {
                (&prior.0, &prior.1, &prior.2)
            } else {
                (&launcher, &library, &hash)
            };
            let id = if i == 2 { &run } else { &legacy };
            let common = [
                "--registry",
                &registry,
                "--project",
                &project,
                "--operation-id",
                id,
            ];
            let mut flags = vec![
                "--verify-draft-id",
                draft.as_str(),
                "--revision",
                "1",
                "--platform-sha256",
                &executable,
                "--semantic-module",
                module,
                "--semantic-sha256",
                sha,
            ];
            if i == 2 {
                flags.extend(["--save-operation-id", operation.as_str()]);
            }
            let (time, mem, mut output) =
                measure(&python, entry, "proposal-platform-result", &common, &flags);
            let proof = output["compile_inputs"].take();
            assert!(
                proof["run_id"] == *id
                    && proof["draft_id"] == draft
                    && proof["operation_id"] == operation
                    && proof["status"] == "diagnostics"
                    && proof["live_verified"] == false
                    && proof["write_allowed"] == false
            );
            assert_eq!(proofs[i].get_or_insert_with(|| proof.clone()), &proof);
            samples.push(
                json!({"trial":trial,"path":paths[i],"elapsed_us":time,"peak_rss_bytes":mem}),
            );
        }
    }
    let [before, after, mut bound] = proofs.map(Option::unwrap);
    assert_eq!(before, after);
    assert_eq!(before["draft_binding"], "proposal_content_only");
    assert_eq!(bound["draft_binding"], "saved_operation");
    assert_eq!(
        bound.as_object_mut().unwrap().remove("binding_id").unwrap(),
        binding
    );
    assert_ne!(bound["report_sha256"], before["report_sha256"]);
    for key in ["run_id", "report_sha256", "draft_binding"] {
        bound[key] = before[key].clone();
    }
    assert_eq!(bound, before);
    println!(
        "{}",
        json!({"method":"synthetic-saved-compile-v1","installed":false,"native_executed":false,
        "files":before["files"],"module_sha256":hash,"prior_sha256":prior.2,
        "samples":samples,"medians":summarize(&samples,&paths)})
    );
}
