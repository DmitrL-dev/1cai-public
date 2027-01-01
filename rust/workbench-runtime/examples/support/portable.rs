//! Bind the development binaries to the installed Linux capture receipts.
//! This does not create a distribution or attest a public release.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
#[path = "portable_files.rs"]
mod files;
#[path = "portable_merge.rs"]
mod merge;

fn hash(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

fn is_hex(value: &str, n: usize) -> bool {
    value.len() == n
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn samples_valid(m: &Value, calls: Option<(usize, usize)>) -> bool {
    let Some(samples) = m["samples"].as_array() else {
        return false;
    };
    let paths: &[&str] = if calls.is_some() {
        &["before", "after"]
    } else {
        &["before", "cold", "reopen"]
    };
    if samples.len() != 6 * paths.len() {
        return false;
    }
    for (i, group) in samples.chunks_exact(paths.len()).enumerate() {
        for (j, row) in group.iter().enumerate() {
            let name = paths[(j + i % 2) % paths.len()];
            if row["trial"] != i
                || row["path"] != name
                || calls.is_some_and(|(before, after)| {
                    row["processes"] != if name == "before" { before } else { after }
                })
            {
                return false;
            }
        }
    }
    let mut computed = json!({});
    for &name in paths {
        for key in ["elapsed_us", "peak_rss_bytes"] {
            let mut raw: Vec<_> = samples
                .iter()
                .filter(|s| s["path"] == name)
                .filter_map(|s| s[key].as_u64().filter(|v| *v > 0))
                .collect();
            if raw.len() != 6 {
                return false;
            }
            raw.sort_unstable();
            computed[name][key] = json!(raw[2].midpoint(raw[3]));
        }
    }
    computed == m["medians"]
}

// Independent fixture pin for the base layer, Designer format and the only
// non-selected file, CommonModules/Склад.xml. The three BSL variants are
// regenerated from the shared source fixture when checking the receipt.
const XML_INPUT: &str = "f8367ac91e27e485a49d77f70ee7e0e80147359c194d80f3ebd66972cccd13e3";
const XML_BYTES: usize = 192;

fn expected_read(page: &Value, side: &str) -> Value {
    let draft = side == "draft";
    let pin = if draft { "base" } else { side };
    let bytes = super::preview_module::module(draft, pin == "upstream");
    let retained = if draft {
        super::preview_module::module(false, false).len()
    } else {
        bytes.len()
    };
    json!({"schema":1,"scope":"retained-input-verification-v1",
        "origin":if draft {"draft"} else {"snapshot"}, "revision":draft.then_some(1),
        "editor":"read_only","save_unresolved":false,"selected_snapshot":page[pin],
        "module_input_id":page["module_inputs"][side],"build_inputs_id":page["build_inputs"][side],
        "saved_sha256":hash(bytes.as_bytes()),"saved_bytes":XML_BYTES+bytes.len(),
        "live_verified":false,"write_allowed":false,"verification":{
            "schema":1,"scope":"verified-retained-sources-v1","files":2,
            "source_set_id":page["source_sets"][pin]["source_set_id"],
            "bytes":XML_BYTES+retained,"module_bytes":retained,
            "live_verified":false,"write_allowed":false
        }
    })
}

fn expected_drafts(reads: &Value) -> Value {
    let saved = &reads["draft"]["saved_sha256"];
    json!({"scope":"linux-pinned-snapshot-drafts-v1","wrong_pin_refused":true,
        "start_sha256":reads["base"]["saved_sha256"],"edit_sha256":saved,"save_sha256":saved,
        "edit_replayed":true,"revisions":[1,2,1]})
}

fn expected_discard(reads: &Value) -> Value {
    json!({"schema":1,"scope":"retained-document-discard","revoked":true,"retired_after_regrant":true,
        "old_document_refused":true,"other_snapshot_refused":true,"stale_revision_refused":true,
        "edited_sha256":reads["draft"]["saved_sha256"],"saved_sha256":reads["base"]["saved_sha256"],
        "definitions":1024,"scanned":1})
}

fn verified_preview(page: &Value) -> bool {
    use super::retained_receipts::bindings;
    let (sets, reads) = (&page["source_sets"], &page["verified_inputs"]);
    let access = &page["access"];
    let comparison = &page["input_comparison"];
    bindings(page, &reads["draft"], 1, 2)
        && sets["base"]["other_sha256"] == XML_INPUT
        && sets["base"]["other_bytes"] == XML_BYTES
        && ["base", "draft", "upstream"]
            .iter()
            .all(|side| reads[side] == expected_read(page, side))
        && comparison["head"]["snapshot"]["snapshot_id"] == page["upstream"]
        && comparison["head"] == page["git"]["observation"]["head"]
        && comparison["head_sha256"] == reads["upstream"]["saved_sha256"]
        && comparison["object_matches"] == true
        && access["scope"] == "linux-two-profiles-one-uid-v1"
        && access["start_revision"] == 0
        && access["end_revision"] == 4
        && access["final_access"] == false
        && access["head_unchanged"] == true
        && access["index_unchanged"] == true
        && access["discard"] == expected_discard(reads)
        && access["pinned_drafts"] == expected_drafts(reads)
        && access["pinned_source_denials"]
            == json!(["initial", "revoked", "receipt_replay", "final"])
        && access["module_and_draft_denials"]
            == json!(["initial", "revoked", "receipt_replay", "final"])
        && access["reads"].as_array().is_some_and(|returned| {
            returned.len() == 2
                && returned.iter().all(|r| {
                    r["draft_sha256"] == reads["draft"]["saved_sha256"]
                        && r["pinned_source_sha256"] == reads["base"]["saved_sha256"]
                        && r["module_input_id"] == page["module_inputs"]["base"]
                })
        })
        && merge::verified(page)
}

#[cfg(test)]
fn preview_receipts(page: &mut Value) {
    merge::synthetic(page);
    super::retained_receipts::with_sets(page, 1, 2, XML_BYTES as u64, XML_INPUT);
    for name in ["base", "draft", "upstream"] {
        page["verified_inputs"][name] = expected_read(page, name);
    }
    let draft = &page["verified_inputs"]["draft"];
    let debug = super::retained_receipts::breakpoint_record(draft);
    page["input_comparison"] = json!({"schema":1,"scope":"retained-input-comparison-v1",
        "origin":"draft","revision":1,"selected_snapshot":page["base"],"saved_sha256":draft["saved_sha256"],
        "write_allowed":false,"live_verified":false,"module_matches":false,"inputs_match":false,
        "other_files_match":true,"object_matches":true,"descriptors_match":true,"same_snapshot":false,
        "head_sha256":page["verified_inputs"]["upstream"]["saved_sha256"],
        "head":page["git"]["observation"]["head"],
        "selected_inputs_id":page["build_inputs"]["draft"],"head_inputs_id":page["build_inputs"]["upstream"]});
    page["breakpoint_replay"] = debug;
    let read = json!({"draft_sha256":page["verified_inputs"]["draft"]["saved_sha256"],
        "pinned_source_sha256":page["verified_inputs"]["base"]["saved_sha256"],
        "module_input_id":page["module_inputs"]["base"]});
    page["access"] = json!({"scope":"linux-two-profiles-one-uid-v1","start_revision":0,"end_revision":4,
        "discard":expected_discard(&page["verified_inputs"]),
        "pinned_drafts":expected_drafts(&page["verified_inputs"]),
        "pinned_source_denials":["initial","revoked","receipt_replay","final"],
        "head_unchanged":true,"index_unchanged":true,"final_access":false,"reads":[read,read],
        "module_and_draft_denials":["initial","revoked","receipt_replay","final"]});
}

struct Artifacts<'a> {
    commit: &'a str,
    tree: &'a str,
    module: &'a [u8],
    helper: &'a [u8],
    wheel: &'a [u8],
}

impl Artifacts<'_> {
    fn preview_verified(&self, capture: &Value, receipt: &Value) -> bool {
        let page = &receipt["measurement"];
        let inputs = &page["module_inputs"];
        let candidate = "7c69fc1a379839716e145020709334c2b1509a340ef83871ed977eed6658d5d6";
        receipt["source_commit"] == self.commit
            && receipt["wheel_sha256"] == hash(self.wheel)
            && receipt["helper_sha256"] == hash(self.helper)
            && page["schema"] == 1
            && page["installed"] == true
            && page["identical_inputs"] == true
            && page["same_commands"] == false
            && super::measurements::module_inputs_valid(inputs)
            && page["module_sha256"] == hash(self.module)
            && page["prior_module_sha256"] == page["module_sha256"]
            && page["scanner_sha256"] == capture["scanner"]["sha256"]
            && page["sizes"] == json!([199465, 199468, 199467])
            && page["candidate_sha256"] == candidate
            && verified_preview(page)
            && page["base"] != page["upstream"]
            && ["base", "upstream", "plan_id", "scanner_sha256"]
                .iter()
                .all(|key| page[key].as_str().is_some_and(|s| is_hex(s, 64)))
            && samples_valid(page, Some((7, 5)))
    }

    fn verified(
        &self,
        capture: &Value,
        semantic: &Value,
        sources: &Value,
        metadata: &Value,
    ) -> bool {
        let first = &capture["first"]["snapshot_id"];
        let second = &capture["second"]["snapshot_id"];
        if !is_hex(self.commit, 40)
            || !is_hex(self.tree, 40)
            || self.module.is_empty()
            || self.helper.is_empty()
            || self.wheel.is_empty()
            || first == second
            || ![first, second]
                .iter()
                .all(|p| p.as_str().is_some_and(|s| is_hex(s, 64)))
            || capture["schema"] != 1
            || capture["source_tree"] != self.tree
            || capture["installed_product_bytes_equal_checkout"] != true
            || capture["isolated_installed_core_and_graph"] != true
            || capture["every_cli_call_fresh_isolated_process"] != true
            || ![
                "capture",
                "historical_snapshot",
                "forged_ref_refused",
                "replay_without_source_or_scanner",
            ]
            .iter()
            .all(|key| capture["outcomes"][key] == true)
            || semantic["schema"] != 1
            || semantic["refused_wrong_pin"] != true
            || semantic["refused_mixed_snapshots"] != true
            || semantic["refused_unverified_module_identity"] != true
            || semantic["refused_unverified_module_source"] != true
            || semantic["absent_live_and_scanner"] != true
            || semantic["batches"]
                != json!([
                {"snapshot_id":first,"files":4,"total_bytes":314},
                {"snapshot_id":second,"files":2,"total_bytes":127}])
        {
            return false;
        }
        let Some(pages) = semantic["pages"].as_array() else {
            return false;
        };
        if pages.len() != 4 {
            return false;
        }
        for (i, p) in pages.iter().enumerate() {
            let scans = [2, 0, 1, 0][i];
            if &p["snapshot_id"] != if i < 2 { first } else { second }
                || p["scanned"] != scans
                || p["reused"] != 2 - scans
                || p["line"] != 2 + i / 2
                || p["text_hits"] != 2
                || p["text_read_modules"] != 2
            {
                return false;
            }
        }
        let (module, helper, wheel) = (hash(self.module), hash(self.helper), hash(self.wheel));
        if ![capture, semantic, sources, metadata]
            .iter()
            .all(|r| r["source_commit"] == self.commit)
            || capture["wheel"]["sha256"] != wheel
            || capture["wheel"]["size_bytes"] != self.wheel.len()
            || semantic["wheel_sha256"] != wheel
            || semantic["module_sha256"] != module
        {
            return false;
        }
        let rows = &sources["measurement"]["rows_sha256"];
        if !rows.as_str().is_some_and(|s| is_hex(s, 64))
            || sources["measurement"]["individual_pinned"] != false
            || sources["pinned"]["individual_pinned"] != true
            || &sources["pinned"]["rows_sha256"] != rows
        {
            return false;
        }
        for (receipt, key, batches) in [
            (sources, "measurement", true),
            (sources, "pinned", true),
            (metadata, "measurement", false),
        ] {
            let m = &receipt[key];
            if receipt["helper_sha256"] != helper
                || receipt["wheel_sha256"] != wheel
                || m["module_sha256"] != module
                || m["schema"] != 1
                || &m["snapshot"] != first
                || m["installed"] != true
                || m["identical_rows"] != true
                || (batches && (m["files"] != 4 || m["total_bytes"] != 314))
                || (!batches && (m["matches"] != 1 || m["candidates"] != 1))
                || !samples_valid(m, batches.then_some((4, 1)))
            {
                return false;
            }
        }
        true
    }
}

pub(super) fn package(args: &[String]) {
    let [dir, commit, tree, module, helper, wheel, out] = args else {
        panic!("Expected Linux receipts, commit, tree, module, helper, wheel and output directory")
    };
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(Path::new(dir).join(name)).unwrap()).unwrap()
    };
    let files = Artifacts {
        commit,
        tree,
        module: &fs::read(module).unwrap(),
        helper: &fs::read(helper).unwrap(),
        wheel: &fs::read(wheel).unwrap(),
    };
    let capture = read("acceptance.json");
    assert!(
        files.verified(
            &capture,
            &read("semantic.json"),
            &read("source-pairs.json"),
            &read("metadata-pairs.json")
        ) && files.preview_verified(&capture, &read("preview-pairs.json")),
        "Linux installed evidence or artifact binding differs"
    );
    let text = super::notices("x86_64-unknown-linux-gnu", "rust/semantic-core/Cargo.toml");
    assert!(text.contains("--- pyo3 0.29.0 ---") && text.contains("--- base64 0.22.1 ---"));
    let dir = Path::new(out);
    fs::create_dir(dir).unwrap();
    fs::write(dir.join("_rentgen_semantic.so"), files.module).unwrap();
    fs::write(dir.join("paired_sources"), files.helper).unwrap();
    fs::write(dir.join("NOTICES.txt"), text).unwrap();
}

#[test]
fn linux_evidence_is_bound_to_both_snapshots_and_executables() {
    let (commit, tree) = ("a".repeat(40), "b".repeat(40));
    let (first, second) = ("1".repeat(64), "2".repeat(64));
    let mut inputs = Artifacts {
        commit: &commit,
        tree: &tree,
        module: b"core",
        helper: b"pairs",
        wheel: b"wheel",
    };
    let mut capture = json!({"schema":1,"source_commit":commit,"source_tree":tree,
        "wheel":{"sha256":hash(inputs.wheel),"size_bytes":5},
        "installed_product_bytes_equal_checkout":true,"isolated_installed_core_and_graph":true,
        "every_cli_call_fresh_isolated_process":true,
        "outcomes":{"capture":true,"historical_snapshot":true,"forged_ref_refused":true,
        "replay_without_source_or_scanner":true},
        "first":{"snapshot_id":first},"second":{"snapshot_id":second}});
    let mut page = json!({"schema":1,"source_commit":commit,"module_sha256":hash(inputs.module),
        "wheel_sha256":hash(inputs.wheel),"absent_live_and_scanner":true,"refused_mixed_snapshots":true,
        "refused_unverified_module_identity":true,"refused_unverified_module_source":true,
        "refused_wrong_pin":true,"batches":[{"snapshot_id":first,"files":4,"total_bytes":314},
        {"snapshot_id":second,"files":2,"total_bytes":127}],"pages":[]});
    for (i, scans) in [2, 0, 1, 0].into_iter().enumerate() {
        page["pages"].as_array_mut().unwrap().push(json!({
            "snapshot_id":if i < 2 {&first} else {&second}, "line":2+i/2,"scanned":scans,
            "reused":2-scans,"text_read_modules":2,"text_hits":2
        }));
    }
    let receipt = |paths: &[&str]| {
        let mut m = json!({"schema":1,"installed":true,"identical_rows":true,"snapshot":first,
            "module_sha256":hash(inputs.module),"samples":[],"medians":{}});
        if paths.len() == 2 {
            m["files"] = json!(4);
            m["total_bytes"] = json!(314);
        } else {
            m["candidates"] = json!(1);
            m["matches"] = json!(1);
        }
        for i in 0..6 {
            let mut trial = paths.to_vec();
            trial.rotate_left(i % 2);
            for name in trial {
                m["samples"].as_array_mut().unwrap().push(json!({"trial":i,"path":name,
                    "elapsed_us":13,"peak_rss_bytes":202,"processes":if name=="before" {4} else {1}}));
                m["medians"][name] = json!({"elapsed_us":13,"peak_rss_bytes":202});
            }
        }
        json!({"source_commit":commit,"wheel_sha256":hash(inputs.wheel),
            "helper_sha256":hash(inputs.helper),"measurement":m})
    };
    let mut a = receipt(&["before", "after"]);
    a["measurement"]["rows_sha256"] = json!("3".repeat(64));
    a["measurement"]["individual_pinned"] = json!(false);
    a["pinned"] = a["measurement"].clone();
    a["pinned"]["individual_pinned"] = json!(true);
    let b = receipt(&["before", "cold", "reopen"]);
    assert!(inputs.verified(&capture, &page, &a, &b));
    for key in [
        "/measurement/individual_pinned",
        "/pinned/individual_pinned",
        "/pinned/module_sha256",
        "/pinned/rows_sha256",
        "/pinned/snapshot",
        "/pinned/samples/0/processes",
        "/pinned/medians/before/peak_rss_bytes",
    ] {
        let mut changed = a.clone();
        *changed.pointer_mut(key).unwrap() = Value::Null;
        assert!(!inputs.verified(&capture, &page, &changed, &b), "{key}");
    }
    for flag in [
        "refused_unverified_module_identity",
        "refused_unverified_module_source",
    ] {
        let mut missing = page.clone();
        missing.as_object_mut().unwrap().remove(flag);
        assert!(!inputs.verified(&capture, &missing, &a, &b));
    }
    let mut preview = a.clone();
    let scanner = "f".repeat(64);
    capture["scanner"] = json!({"sha256":scanner});
    let receipt = &mut preview["measurement"];
    receipt.as_object_mut().unwrap().extend(json!({
        "installed":true,"identical_inputs":true,"prior_module_sha256":hash(inputs.module),
        "same_commands":false,"module_inputs":{"base":"3".repeat(64),"upstream":"4".repeat(64),"draft":"6".repeat(64)},
        "scanner_sha256":scanner,"base":first,"upstream":second,"plan_id":"5".repeat(64),
        "sizes":[199465,199468,199467],"candidate_sha256":"7c69fc1a379839716e145020709334c2b1509a340ef83871ed977eed6658d5d6"
    }).as_object().unwrap().clone());
    for row in receipt["samples"].as_array_mut().unwrap() {
        row["processes"] = json!(if row["path"] == "before" { 7 } else { 5 });
    }
    // A valid timing table alone does not establish what was read.
    assert!(!inputs.preview_verified(&capture, &preview));
    preview_receipts(&mut preview["measurement"]);
    assert!(inputs.preview_verified(&capture, &preview));
    for key in [
        "/verified_inputs",
        "/verified_inputs/base/verification/source_set_id",
        "/verified_inputs/draft/saved_sha256",
        "/verified_inputs/upstream/build_inputs_id",
        "/verified_inputs/draft/verification/bytes",
        "/verified_inputs/base/verification/live_verified",
        "/verified_inputs/upstream/write_allowed",
        "/verified_inputs/draft/revision",
        "/breakpoint_replay",
        "/breakpoint_replay/live_verified",
        "/breakpoint_replay/module_input_id",
        "/breakpoint_replay/points/0/resolved/line",
        "/breakpoint_replay/delayed/state",
        "/breakpoint_replay/changes/session_id",
        "/source_sets/base/other_sha256",
        "/input_comparison/selected_inputs_id",
        "/build_inputs/base",
        "/input_comparison/head/snapshot/snapshot_id",
        "/git/observation/git_ancestry_verified",
        "/git/correlation/evidence_id",
        "/git/merge",
        "/git/merge/observation/current/commit",
        "/git/merge/observation/current/draft/operation_id",
        "/git/merge/observation/current/draft/sha256",
        "/git/merge/observation/tracked_files_verified",
        "/git/merge/correlation/comparison_id",
        "/git/merge/elapsed_us",
        "/git/merge/peak_rss_bytes",
        "/access/module_and_draft_denials",
        "/access/discard",
        "/access/discard/schema",
        "/access/discard/scope",
        "/access/discard/revoked",
        "/access/discard/retired_after_regrant",
        "/access/discard/old_document_refused",
        "/access/discard/other_snapshot_refused",
        "/access/discard/stale_revision_refused",
        "/access/discard/edited_sha256",
        "/access/discard/saved_sha256",
        "/access/discard/definitions",
        "/access/discard/scanned",
        "/access/pinned_drafts",
        "/access/pinned_drafts/start_sha256",
        "/access/pinned_drafts/edit_sha256",
        "/access/pinned_drafts/save_sha256",
        "/access/pinned_drafts/edit_replayed",
        "/access/pinned_drafts/wrong_pin_refused",
        "/access/pinned_drafts/revisions",
        "/access/pinned_source_denials",
        "/access/reads/0/pinned_source_sha256",
        "/access/reads/1/pinned_source_sha256",
        "/access/reads/1/module_input_id",
    ] {
        let mut changed = preview.clone();
        *changed["measurement"].pointer_mut(key).unwrap() = Value::Null;
        assert!(
            !inputs.preview_verified(&capture, &changed),
            "unchecked {key}"
        );
    }
    for (key, bad) in [
        ("candidate_sha256", json!("f".repeat(64))),
        ("plan_id", json!("short")),
        ("scanner_sha256", json!("0".repeat(64))),
        ("base", json!(second)),
        ("installed", json!(false)),
        ("prior_module_sha256", json!("1".repeat(64))),
        ("identical_inputs", json!(false)),
        ("same_commands", json!(true)),
        ("module_inputs", Value::Null),
        (
            "module_inputs",
            json!({"base":"1".repeat(64),"draft":"1".repeat(64),"upstream":"2".repeat(64)}),
        ),
    ] {
        let mut changed = preview.clone();
        changed["measurement"][key] = bad;
        assert!(!inputs.preview_verified(&capture, &changed));
    }
    preview["measurement"]["samples"][0]["processes"] = json!(6);
    assert!(!inputs.preview_verified(&capture, &preview));
    assert!(!inputs.verified(&capture, &page, &b, &a));
    inputs.module = b"changed";
    assert!(!inputs.verified(&capture, &page, &a, &b));
    inputs.module = b"core";
    inputs.helper = b"changed";
    assert!(!inputs.verified(&capture, &page, &a, &b));
    inputs.helper = b"pairs";
    inputs.wheel = b"other";
    assert!(!inputs.verified(&capture, &page, &a, &b));
    inputs.wheel = b"wheel";
    page["pages"][3]["text_hits"] = json!(1);
    assert!(!inputs.verified(&capture, &page, &a, &b));
    page["pages"][3]["text_hits"] = json!(2);
    capture["second"]["snapshot_id"] = json!(first);
    assert!(!inputs.verified(&capture, &page, &a, &b));
}

#[test]
fn changed_order_and_invalid_peak_must_not_pass_on_matching_medians() {
    let mut m = json!({"samples":[],"medians":{}});
    for i in 0..6 {
        for j in 0..2 {
            let before = (i + j) % 2 == 0;
            let path = if before { "before" } else { "after" };
            m["samples"]
                .as_array_mut()
                .unwrap()
                .push(json!({"trial":i,"path":path,
                "elapsed_us":i+1,"peak_rss_bytes":777,"processes":if before {4} else {1}}));
            m["medians"][path] = json!({"elapsed_us":3,"peak_rss_bytes":777});
        }
    }
    assert!(samples_valid(&m, Some((4, 1))));
    for (key, bad) in [
        ("path", json!("after")),
        ("trial", json!(1)),
        ("peak_rss_bytes", json!(0)),
        ("elapsed_us", json!(-1)),
        ("processes", json!(1)),
    ] {
        let mut changed = m.clone();
        changed["samples"][0][key] = bad;
        assert!(!samples_valid(&changed, Some((4, 1))));
    }
    m["medians"]["before"]["elapsed_us"] = json!(4);
    assert!(!samples_valid(&m, Some((4, 1))));
}
