//! Measure the same saved bytes, check, build and application before adding
//! a captured session. The fixture has no dependency on a running debugger.
use rentgen_workbench_runtime::revision;
use serde_json::{json, Value};
use std::{hint::black_box, time::Instant};

const INPUT: &str = include_str!("../../tests/fixtures/breakpoint-session.json");

type Replay = fn(&[u8], &[u8], &[u8], &[u8]) -> Result<Value, &'static str>;

// The same driver compiles on revisions predating the replay ABI.
pub fn run(replay: Option<Replay>) {
    let mut args = std::env::args().skip(1);
    let mode = args.next().expect("receipts or breakpoints");
    let count: u32 = args.next().unwrap().parse().unwrap();
    assert!(args.next().is_none() && (1..=100_000).contains(&count));
    let v: Value = serde_json::from_str(INPUT).unwrap();
    let selection = v["selection"].to_string();
    let observations = v["observations"].to_string();
    let header = json!({"selection":v["selection"],"verification":v["verification"]}).to_string();
    let bytes = v["text"].as_str().unwrap().repeat(2);
    let session =
        json!({"selection":v["selection"],"verification":v["verification"],"target":v["target"]})
            .to_string();
    let trace = v["trace"].to_string();
    assert!(matches!(mode.as_str(), "receipts" | "breakpoints"));
    let read = || {
        if mode == "breakpoints" {
            let report = replay.expect("breakpoint replay requires the breakpoint_cost example")(
                session.as_bytes(),
                observations.as_bytes(),
                trace.as_bytes(),
                bytes.as_bytes(),
            )
            .unwrap();
            assert_eq!(report["points"][0]["state"], "bound");
            assert_eq!(report["points"][1]["state"], "rejected");
            assert_eq!(report["points"][2]["state"], "pending");
            black_box(report);
            return;
        }
        let verified = revision::verify_inputs(header.as_bytes(), bytes.as_bytes()).unwrap();
        let report = revision::compare(selection.as_bytes(), observations.as_bytes()).unwrap();
        assert_eq!(verified["saved_sha256"], report["saved_sha256"]);
        assert_eq!(report["receipts_match"], true);
        assert_eq!(report["build_inputs_binding"], "matched");
        black_box((verified, report));
    };
    for _ in 0..100 {
        read()
    }
    let started = Instant::now();
    for _ in 0..count {
        read()
    }
    let ns = started.elapsed().as_nanos();
    println!(
        "{}",
        json!({"mode":mode,"iterations":count,"ns":ns,"payload_bytes":bytes.len()})
    );
}
