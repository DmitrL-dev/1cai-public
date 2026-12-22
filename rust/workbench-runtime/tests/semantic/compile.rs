//! Core wire contracts on isolated bytes. Does not execute Designer.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_runtime::revision::compile::Check;
use serde_json::{json, Value};

const PROJECT: &str = "11111111-1111-4111-8111-111111111111";
const RUN: &str = "22222222-2222-4222-8222-222222222222";
const DRAFT: &str = "33333333-3333-4333-8333-333333333333";
const SAVE: &str = "44444444-4444-4444-8444-444444444444";
const REPLACEMENT: &str = "\u{feff}// Замена\r\n";
const CONFIG: &str = "base/Configuration.xml";
const PEER: &str = "base/Данные/Файл.bin";

fn sha(bytes: &[u8]) -> String {
    hex(digest(bytes))
}
fn seal(value: &mut Value, key: &str) {
    value.as_object_mut().unwrap().remove(key);
    value[key] = sha(value.to_string().as_bytes()).into();
}

struct Case {
    source: Source,
    draft: Value,
    proposal: Value,
    record: Value,
    before: Value,
    after: Value,
    layers: Vec<(String, String, String)>,
}

fn fixture() -> Case {
    let mut source = identity_sources();
    source.files.remove(ADDON);
    source.files.insert(CONFIG.into(),
      r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration uuid="9b0642aa-3bb0-48f0-81f2-362bab9205a1"><Properties><Name>Test</Name></Properties></Configuration></MetaDataObject>"#.into());
    source.files.insert(PEER.into(), PRIVATE.into());
    source.reverse = true;
    let listing = |replace: bool| {
        Value::Array(
            source
                .files
                .iter()
                .map(|(p, s)| {
                    let data = if replace && p == FORM_MODULE {
                        REPLACEMENT
                    } else {
                        s
                    };
                    json!({"path":&p[5..],"size":data.len(),"sha256":sha(data.as_bytes())})
                })
                .collect(),
        )
    };
    let (before, after) = (listing(false), listing(true));
    let mut target = source_ref(&source, FORM_MODULE);
    target["snapshot"]["project_id"] = PROJECT.into();
    let mut proposal = json!({"schema_version":1,"domain":"rentgen.source-proposal","source_ref":target,
        "original":{"size_bytes":source.files[FORM_MODULE].len(),"raw_sha256":target["raw_sha256"]},
        "replacement":{"size_bytes":REPLACEMENT.len(),"base64":STANDARD.encode(REPLACEMENT),"raw_sha256":sha(REPLACEMENT.as_bytes())},
        "policy":{"encoding":"utf-8","bom":true,"newline":"crlf","original_final_newline":true,"replacement_final_newline":true}});
    seal(&mut proposal, "content_id");
    let draft = json!({"project_id":PROJECT,"draft_id":DRAFT,"revision":5,"operation_id":SAVE,
        "source_ref":target,"proposal_content_id":proposal["content_id"],"action":"draft.saved",
        "status":"active","outcome":"committed"});
    let binding = json!({"profile":"native-compile-v1","platform_executable_sha256":hex([4;32]),
        "proposal_content_id":proposal["content_id"],"source_ref":target});
    let mut report = json!({"schema":1,"run_id":RUN,"platform_executable_sha256":binding["platform_executable_sha256"],
        "source_ref":target,"proposal_content_id":proposal["content_id"],"candidate_sha256":proposal["replacement"]["raw_sha256"],
        "baseline_input_sha256":sha(before.to_string().as_bytes()),"candidate_input_sha256":sha(after.to_string().as_bytes()),
        "analysis":{"baseline":{"status":"passed"},"candidate":{"status":"passed"}},
        "evidence":"local_unattested","runtime_dependencies":"not_fully_pinned",
        "tests":{"status":"not_run"},"apply":{"status":"unavailable"}});
    seal(&mut report, "report_sha256");
    let record = json!({"run_id":RUN,"status":"completed","report":report,
        "request":{"schema":1,"run_id":RUN,"project_id":PROJECT,"input":binding}});
    Case {
        source,
        draft,
        proposal,
        record,
        before,
        after,
        layers: vec![("base".into(), "base".into(), "designer_xml".into())],
    }
}

impl Case {
    fn run(&mut self, status: Result<&str>) -> Result<Value> {
        let request = Check {
            project: PROJECT,
            snapshot: &hex([2; 32]),
            draft: DRAFT,
            revision: 5,
            run: RUN,
            executable_sha256: &hex([4; 32]),
            layers: &self.layers,
        };
        request.verify(
            &mut self.source,
            self.draft.to_string().as_bytes(),
            self.proposal.to_string().as_bytes(),
            self.record.to_string().as_bytes(),
            |before, after| {
                assert_eq!(before, self.before.to_string().as_bytes());
                assert_eq!(after, self.after.to_string().as_bytes());
                status.map(String::from)
            },
        )
    }
}

#[test]
fn exact_inputs_pin_content_without_asserting_a_build_or_draft_operation() {
    let mut case = fixture();
    let result = case.run(Ok("passed")).unwrap();
    assert_eq!(result["files"], case.source.files.len());
    assert_eq!(case.source.reads, case.source.files.len());
    case.source.read_log.sort();
    assert!(case.source.read_log.iter().eq(case.source.files.keys()));
    assert_eq!(case.source.closed, 1);
    assert_eq!(result["draft_binding"], "proposal_content_only");
    assert_eq!(result["build"], "unobserved");
    assert_eq!(result["database"], "unobserved");
    assert_eq!(result["write_allowed"], false);
    assert_eq!(result["live_verified"], false);
    let body = result.to_string();
    for hidden in [
        PEER,
        PRIVATE,
        REPLACEMENT,
        FORM_MODULE,
        &STANDARD.encode(REPLACEMENT),
    ] {
        assert!(!body.contains(hidden));
    }
    let mut again = fixture();
    again.draft["operation_id"] = PROJECT.into();
    let other = again.run(Ok("passed")).unwrap();
    assert_ne!(other["build_inputs_id"], result["build_inputs_id"]);
    assert_eq!(
        other["candidate_input_sha256"],
        result["candidate_input_sha256"]
    );
}

#[test]
fn rehashing_does_not_rebind_another_subject_or_input_tree() {
    for (key, other) in [
        ("run_id", json!(SAVE)),
        ("schema", json!(2)),
        ("candidate_sha256", json!(hex([6; 32]))),
        ("baseline_input_sha256", json!(hex([7; 32]))),
        ("candidate_input_sha256", json!(hex([8; 32]))),
        ("proposal_content_id", json!(hex([9; 32]))),
        ("platform_executable_sha256", json!(hex([1; 32]))),
        ("source_ref", Value::Null),
        ("apply", json!({"status":"passed"})),
        ("evidence", json!("verified")),
    ] {
        let mut case = fixture();
        case.record["report"][key] = other;
        seal(&mut case.record["report"], "report_sha256");
        assert_eq!(case.run(Ok("passed")), Err(Failure::RefMismatch), "{key}");
    }
    let mut case = fixture();
    case.source.files.get_mut(PEER).unwrap().push('!');
    assert_eq!(case.run(Ok("passed")), Err(Failure::RefMismatch));
}

#[test]
fn invalid_capture_or_retained_evidence_never_returns_a_result() {
    for n in 0..13 {
        let mut case = fixture();
        match n {
            0 => case.record["request"]["input"]["source_ref"]["layer_id"] = "other".into(),
            1 => case.record["status"] = "incomplete".into(),
            2 => case.proposal["replacement"]["base64"] = "".into(),
            3 => case.draft["revision"] = 4.into(),
            4 => case.draft["status"] = "archived".into(),
            5 => case.layers[0].1 = "extension".into(),
            6 => case.layers[0].2 = "edt".into(),
            7 => case
                .layers
                .push(("second".into(), "base".into(), "designer_xml".into())),
            8 => case.source.corrupt_path = Some(PEER.into()),
            9 => case.source.exit_error = true,
            10 => case.source.cancel = true,
            11 => {
                case.source.files.remove(CONFIG);
            }
            12 => case.record["report"]["report_sha256"] = hex([0; 32]).into(),
            _ => unreachable!(),
        }
        assert!(case.run(Ok("passed")).is_err(), "case {n}");
    }
    let mut original = fixture();
    original.run(Ok("passed")).unwrap();
    let mut late = fixture();
    late.source.refuse = original.source.checks;
    assert_eq!(late.run(Ok("passed")), Err(Failure::Access));
    assert_eq!(late.source.closed, 1);
    assert_eq!(fixture().run(Err(Failure::Access)), Err(Failure::Access));
}

#[test]
fn diagnostics_on_either_side_remain_visible() {
    for side in ["baseline", "candidate"] {
        let mut case = fixture();
        case.record["report"]["analysis"][side]["status"] = "diagnostics_present".into();
        seal(&mut case.record["report"], "report_sha256");
        let row = case.run(Ok("diagnostics")).unwrap();
        assert_eq!(row["status"], "diagnostics");
        assert_eq!(row[side], "diagnostics_present");
        assert_eq!(case.run(Ok("passed")), Err(Failure::RefMismatch));
    }
}
