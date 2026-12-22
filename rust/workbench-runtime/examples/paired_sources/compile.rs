//! Private two-version cost control. Keep synthetic reports and source
//! bytes in memory only. No native compilation or installation is timed.
use super::{digest, fs, hex, json, measure, summarize, TRIALS};

pub(super) fn run(args: Vec<String>, prior: (String, String, String)) {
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
            let i = (trial / 2
                + if trial % 2 == 0 {
                    n
                } else {
                    paths.len() - 1 - n
                })
                % paths.len();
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
