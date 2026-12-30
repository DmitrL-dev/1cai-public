use rentgen_workbench_runtime::bsl_update::{preview, resolve};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const PROJECT: &str = "47e7f728-3aa3-43b7-b89a-cd706cd0444e";
const PATH: &str = "Documents/Заказ/Forms/Форма/Ext/Form/Module.bsl";
const MODULE: &str = "\u{feff}// сохранённый контекст\r\nПроцедура Первая()\r\n    X = 1;\r\nКонецПроцедуры\r\n\r\nFunction Second() Export\r\n    Return 2;\r\nEndFunction\r\n";

fn sha(raw: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(raw.as_ref()))
}
fn inputs(texts: [&str; 3]) -> (Value, Vec<u8>) {
    let snapshot = |s: &str| json!({"project_id":PROJECT,"snapshot_id":s.repeat(64),"manifest_hash":s.repeat(64)});
    let source = |s: &str, v: &str| {
        json!({"snapshot":snapshot(s),"layer_id":"base",
        "relative_path":PATH,"raw_sha256":sha(v)})
    };
    let binding = |s: &str, v: &str| {
        json!({"project_id":PROJECT,"snapshot":s.repeat(64),
        "path":format!("base/{PATH}"),"sha256":sha(v),"source_format":"designer_xml","encoding":"xml",
        "object":{"path":"base/Documents/Заказ/Forms/Форма.xml","name":"Форма","kind":"Form",
            "uuid":"93488776-f253-4bef-9545-971df0124e76","sha256":sha("form")},
        "owner":{"path":"base/Documents/Заказ.xml","name":"Заказ","kind":"Document",
            "uuid":"6c3aa139-ff21-41d5-9da5-14479999d588","sha256":sha("owner")}})
    };
    (
        json!({"base":binding("a",texts[0]),"upstream":binding("b",texts[2]),
        "source_ref":source("a",texts[0]), "upstream_ref":source("b",texts[2]),
        "head":{"project_id":PROJECT,"revision":7,"source_revision":2,"snapshot":snapshot("b")},
        "draft":{"draft_id":"ad9e0db2-be68-4ad1-8550-491db562ea0d","revision":4,
            "operation_id":"41a0045b-ac8f-4975-a68f-a29bff86629b","sha256":sha(texts[1])},
        "proposal_content_id":sha("proposal"),"sizes":texts.map(str::len)}),
        texts.concat().into_bytes(),
    )
}
fn run(texts: [&str; 3]) -> Value {
    let (input, data) = inputs(texts);
    preview(&serde_json::to_vec(&input).unwrap(), &data).unwrap()
}

fn wire(v: &Value) -> Vec<u8> {
    serde_json::to_vec(v).unwrap()
}

fn decisions(parent: &Value, sides: &[&str]) -> Value {
    let entries: Vec<_> = sides
        .iter()
        .enumerate()
        .map(|(i, side)| json!({"index":i,"side":side}))
        .collect();
    json!({"schema":1,"conflict_plan_id":parent["plan"]["plan_id"],"choices":entries})
}

#[test]
fn picker_offsets_stop_at_the_end_of_the_shorter_body_without_exposing_the_source() {
    let local = MODULE.replace("X = 1;", "X = 10;\r\n    // только в черновике");
    let incoming = MODULE.replace("X = 1;", "X = 10;");
    let empty = MODULE.replace("    X = 1;\r\n", "");
    for (a, b, prefix) in [
        (&local, &incoming, 1),
        (&incoming, &local, 1),
        (&local, &empty, 0),
        (&empty, &local, 0),
    ] {
        let parent = run([MODULE, a, b]);
        assert_eq!(parent["common_prefix_lines"], json!([prefix]));
        assert!(parent["plan"].get("common_prefix_lines").is_none());
        assert!(!parent.to_string().contains("только в черновике"));
        assert!(!parent.to_string().contains("X = 10"));
        let (header, data) = inputs([MODULE, a, b]);
        let choice = decisions(&parent, &["upstream"]);
        let resolved = resolve(&wire(&header), &data, &wire(&choice)).unwrap();
        assert!(resolved.get("common_prefix_lines").is_none());
        assert_eq!(resolved["candidate"], **b);
    }
}

#[test]
fn explicit_mixed_decisions_preserve_uncontested_work_and_replay_both_diffs() {
    let base = MODULE.to_owned()+"\r\nProcedure KeepMe()\r\n    A = 0;\r\nEndProcedure\r\n\r\nProcedure FromTip()\r\n    B = 0;\r\nEndProcedure\r\n";
    let local = base
        .replace("X = 1;", "X = 10;\r\n    // своё")
        .replace("Return 2;", "Return 20;")
        .replace("A = 0;", "A = 42;");
    let next = base
        .replace("X = 1;", "X = 99;")
        .replace("Return 2;", "Return 77;\r\n    // входящее")
        .replace("B = 0;", "B = 11;");
    let sources = [base.as_str(), local.as_str(), next.as_str()];
    let parent = run(sources);
    let (header, data) = inputs(sources);
    assert_eq!(parent["plan"]["conflicts"].as_array().unwrap().len(), 2);
    assert_eq!(parent["common_prefix_lines"], json!([0, 0]));
    assert!(parent.get("candidate").is_none());
    let request = decisions(&parent, &["current", "upstream"]);
    let replay = || resolve(&wire(&header), &data, &wire(&request)).unwrap();
    let result = replay();
    assert_eq!(result, replay());
    let expected = local
        .replace("Return 20;", "Return 77;\r\n    // входящее")
        .replace("B = 0;", "B = 11;");
    assert_eq!(result["candidate"], expected);
    assert_eq!(result["module_inputs"], parent["module_inputs"]);
    let plan = &result["plan"];
    assert_eq!(plan["scope"], "bsl-body-resolution-v1");
    assert_eq!(plan["status"], "preview");
    assert_eq!(plan["resolution"], request);
    assert_eq!(plan["candidate_sha256"], sha(&expected));
    assert_eq!(
        plan["expected_diff"],
        json!({"current":[1,3],"upstream":[0,2]})
    );
    for flag in ["write_allowed", "ancestry_verified", "live_verified"] {
        assert_eq!(plan[flag], false);
    }
    let mut body = plan.clone();
    let id = body.as_object_mut().unwrap().remove("plan_id").unwrap();
    assert_ne!(id, parent["plan"]["plan_id"]);
    assert_eq!(id, sha(wire(&body)));
    for (i, row) in plan["changes"].as_array().unwrap().iter().enumerate() {
        if i < 2 {
            assert_eq!(row["conflict_index"], i);
            for key in ["name", "base", "current", "upstream"] {
                assert_eq!(row[key], parent["plan"]["conflicts"][i][key]);
            }
        } else {
            assert!(row.get("conflict_index").is_none());
        }
    }
    for (side, mut bytes) in [("current", local), ("upstream", next)] {
        for n in plan["expected_diff"][side].as_array().unwrap().iter().rev() {
            let row = &plan["changes"][n.as_u64().unwrap() as usize];
            let [start, end]: [usize; 2] =
                serde_json::from_value(row[side]["bytes"].clone()).unwrap();
            bytes.replace_range(start..end, span(&expected, &row["candidate"]));
        }
        assert_eq!(bytes, expected);
    }
}

#[test]
fn decisions_must_be_complete_ordered_and_bound_to_the_same_conflict() {
    let local = MODULE
        .replace("X = 1", "X = 11")
        .replace("Return 2", "Return 22");
    let tip = MODULE
        .replace("X = 1", "X = 33")
        .replace("Return 2", "Return 44");
    let sources = [MODULE, &local, &tip];
    let (header, data) = inputs(sources);
    let parent = run(sources);
    let request = decisions(&parent, &["current", "upstream"]);
    let call = |v: &Value| resolve(&wire(&header), &data, &wire(v));
    let both = call(&decisions(&parent, &["current", "current"])).unwrap();
    assert_eq!(both["candidate"], local);
    assert_eq!(both["plan"]["expected_diff"]["current"], json!([]));
    assert_ne!(
        both["plan"]["plan_id"],
        call(&request).unwrap()["plan"]["plan_id"]
    );
    for choices in [
        json!([]),
        json!([{"index":0,"side":"upstream"}]),
        json!([{"index":0,"side":"upstream"},{"index":0,"side":"current"}]),
        json!([{"index":1,"side":"current"},{"index":0,"side":"upstream"}]),
        json!([{"index":0,"side":"current"},{"index":2,"side":"current"}]),
        json!([{"index":0,"side":"guess"},{"index":1,"side":"upstream"}]),
        json!([{"index":0,"side":"current","text":"injected"},{"index":1,"side":"current"}]),
    ] {
        let mut wrong = request.clone();
        wrong["choices"] = choices;
        assert_eq!(call(&wrong), Err("BSL_UPDATE_DECISION"));
    }
    let mut wrong = request.clone();
    wrong["schema"] = json!(2);
    assert_eq!(call(&wrong), Err("BSL_UPDATE_DECISION"));
    wrong = request.clone();
    wrong["conflict_plan_id"] = json!("f".repeat(64));
    assert_eq!(call(&wrong), Err("BSL_UPDATE_STALE_DECISION"));
    for pointer in ["/head/revision", "/head/source_revision", "/draft/revision"] {
        let mut stale = header.clone();
        *stale.pointer_mut(pointer).unwrap() = json!(100);
        assert_eq!(
            resolve(&wire(&stale), &data, &wire(&request)),
            Err("BSL_UPDATE_STALE_DECISION")
        );
    }
    let (other, bytes) = inputs([MODULE, &local, MODULE]);
    assert_eq!(
        resolve(&wire(&other), &bytes, &wire(&request)),
        Err("BSL_UPDATE_STALE_DECISION")
    );
    let dup = request
        .to_string()
        .replace("\"schema\":1", "\"schema\":1,\"schema\":1");
    assert_eq!(
        resolve(&wire(&header), &data, dup.as_bytes()),
        Err("BSL_UPDATE_DECISION")
    );
    assert_eq!(
        resolve(&wire(&header), &data, &vec![0; 16385]),
        Err("BSL_UPDATE_LIMIT")
    );
    let mut damaged = data;
    damaged[0] ^= 1;
    assert_eq!(
        resolve(&wire(&header), &damaged, &wire(&request)),
        Err("BSL_UPDATE_MISMATCH")
    );
}

#[test]
fn complete_limit_and_combined_size_are_checked_before_returning_a_candidate() {
    let base = (0..256)
        .map(|i| format!("Procedure P{i}()\nX = 0;\nEndProcedure\n"))
        .collect::<String>();
    let a = base.replace("X = 0", "X = 1");
    let b = base.replace("X = 0", "X = 2");
    let (h, d) = inputs([&base, &a, &b]);
    let p = run([&base, &a, &b]);
    let result = resolve(&wire(&h), &d, &wire(&decisions(&p, &["upstream"; 256]))).unwrap();
    assert_eq!(result["candidate"], b);
    assert_eq!(result["plan"]["changes"][255]["conflict_index"], 255);
    assert_eq!(
        resolve(&wire(&h), &d, &wire(&decisions(&p, &["current"; 257]))),
        Err("BSL_UPDATE_LIMIT")
    );
    let big = format!("//{}", "x".repeat(530_000));
    let a = MODULE
        .replace("X = 1;", &big)
        .replace("Return 2;", "Return 33;");
    let b = MODULE
        .replace("X = 1;", "X = 2;")
        .replace("Return 2;", &big);
    let (h, d) = inputs([MODULE, &a, &b]);
    let p = run([MODULE, &a, &b]);
    assert_eq!(
        resolve(
            &wire(&h),
            &d,
            &wire(&decisions(&p, &["current", "upstream"]))
        ),
        Err("BSL_UPDATE_LIMIT")
    );
}
fn span<'a>(text: &'a str, row: &Value) -> &'a str {
    let bounds = &row["bytes"];
    let start = bounds[0].as_u64().unwrap() as usize;
    let end = bounds[1].as_u64().unwrap() as usize;
    let result = &text[start..end];
    assert_eq!(row["sha256"], sha(result));
    let line = |idx| text[..idx].matches('\n').count() + 1;
    assert_eq!(row["lines"], json!([line(start), line(end)]));
    result
}

#[test]
fn preview_and_conflict_share_the_revision_comparators_input_ids() {
    for (incoming, status) in [("Return 3", "preview"), ("X = 3", "conflict")] {
        let current = MODULE.replace("X = 1", "X = 22");
        let upstream = if status == "preview" {
            MODULE.replace("Return 2", incoming)
        } else {
            MODULE.replace("X = 1", incoming)
        };
        let result = run([MODULE, &current, &upstream]);
        let source = &result["plan"]["inputs"];
        assert_eq!(result["plan"]["status"], status);
        for (key, reference, id) in [
            ("base", "source_ref", "base"),
            ("base", "source_ref", "draft"),
            ("upstream", "upstream_ref", "upstream"),
        ] {
            let mut selection = json!({"source_ref":source[reference],"identity":source[key]});
            if id == "draft" {
                selection["draft"] = source["draft"].clone();
                selection["proposal_content_id"] = source["proposal_content_id"].clone();
            }
            let bytes = serde_json::to_vec(&selection).unwrap();
            let check = rentgen_workbench_runtime::revision::compare(&bytes, b"").unwrap();
            assert!(check["module_input_id"].is_string());
            assert_eq!(result["module_inputs"][id], check["module_input_id"]);
        }
    }
}

#[test]
fn independent_blocks_replay_exact_expected_diff_against_both_branches() {
    let current = MODULE.replace("X = 1;", "X = 111;\r\n    // Локально");
    let upstream = MODULE.replace("Return 2;", "Return 3;");
    let candidate = current.replace("Return 2;", "Return 3;");
    let out = run([MODULE, &current, &upstream]);
    assert_eq!(out, run([MODULE, &current, &upstream]));
    assert_eq!(out["candidate"], candidate);
    let plan = &out["plan"];
    assert_eq!(plan["status"], "preview");
    assert_eq!(plan["candidate_sha256"], sha(&candidate));
    assert_eq!(plan["write_allowed"], false);
    assert_eq!(plan["live_verified"], false);
    assert_eq!(plan["inputs"]["draft"]["revision"], 4);
    assert_eq!(plan["inputs"]["base"]["owner"]["name"], "Заказ");
    let changes = plan["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["name"], "Первая");
    assert_eq!(changes[0]["action"], "keep_current");
    assert_eq!(changes[1]["name"], "Second");
    assert_eq!(changes[1]["action"], "take_upstream");
    for row in changes {
        for (side, text) in [
            ("base", MODULE),
            ("current", &current),
            ("upstream", &upstream),
            ("candidate", &candidate),
        ] {
            span(text, &row[side]);
        }
    }
    for (side, text) in [("current", &current), ("upstream", &upstream)] {
        let mut reconstructed = text.clone();
        for idx in plan["expected_diff"][side].as_array().unwrap().iter().rev() {
            let row = &changes[idx.as_u64().unwrap() as usize];
            let range = &row[side]["bytes"];
            reconstructed.replace_range(
                range[0].as_u64().unwrap() as usize..range[1].as_u64().unwrap() as usize,
                span(&candidate, &row["candidate"]),
            );
        }
        assert_eq!(reconstructed, candidate);
    }
    let mut body = plan.clone();
    let pin = body.as_object_mut().unwrap().remove("plan_id").unwrap();
    assert_eq!(pin, sha(serde_json::to_vec(&body).unwrap()));
    assert!(!body.to_string().contains("Локально"));
}

#[test]
fn two_distinct_edits_to_one_block_never_emit_a_candidate_or_a_partial_diff() {
    let current = MODULE
        .replace("X = 1", "X = 12345")
        .replace("Return 2", "Return 22");
    let upstream = MODULE
        .replace("X = 1", "X = 56789")
        .replace("Return 2", "Return 33");
    let out = run([MODULE, &current, &upstream]);
    let plan = &out["plan"];
    assert_eq!(plan["status"], "conflict");
    assert_eq!(plan["conflicts"].as_array().unwrap().len(), 2);
    assert_eq!(plan["conflicts"][0]["name"], "Первая");
    assert_eq!(plan["conflicts"][1]["action"], "conflict");
    assert!(out.get("candidate").is_none());
    for field in ["candidate_sha256", "changes", "expected_diff"] {
        assert!(plan.get(field).is_none());
    }
    assert!(!out.to_string().contains("X = 12345"));
    assert!(!out.to_string().contains("X = 56789"));
}

#[test]
fn identical_one_sided_empty_and_unchanged_bodies() {
    let empty = MODULE.replace("    X = 1;\r\n", "");
    for (current, upstream, action) in [
        (&empty[..], MODULE, "keep_current"),
        (MODULE, &empty[..], "take_upstream"),
        (&empty[..], &empty[..], "same_change"),
    ] {
        let result = run([MODULE, current, upstream]);
        assert_eq!(result["candidate"], empty);
        assert_eq!(result["plan"]["changes"][0]["action"], action);
    }
    let unchanged = run([MODULE, MODULE, MODULE]);
    assert_eq!(unchanged["plan"]["changes"], json!([]));
    assert_eq!(unchanged["candidate"], MODULE);
}

#[test]
fn identities_receipts_dimensions_and_all_three_hashes_are_mandatory() {
    let current = MODULE.replace("X = 1", "X = 12345");
    let (input, data) = inputs([MODULE, &current, MODULE]);
    let call = |i: &Value, b: &[u8]| preview(&serde_json::to_vec(i).unwrap(), b);
    for (pointer, value) in [
        (
            "/base/owner/uuid",
            json!("28e595d6-4db7-485e-9dac-2a9d2c69b71e"),
        ),
        ("/upstream/object/sha256", json!(sha("other"))),
        (
            "/upstream/object/uuid",
            json!("aff11111-1234-1234-1234-123456789012"),
        ),
        ("/base/source_format", json!("edt")),
        ("/base/path", json!("another/path")),
        ("/base/sha256", json!(sha("x"))),
        ("/upstream_ref/snapshot/manifest_hash", json!(sha("x"))),
        ("/source_ref/layer_id", json!("other")),
        ("/upstream_ref/raw_sha256", json!(sha("x"))),
        ("/head/revision", json!(0)),
        ("/head/snapshot", input["source_ref"]["snapshot"].clone()),
        ("/head/project_id", json!("another-project")),
        ("/head/source_revision", json!(0)),
        ("/proposal_content_id", json!("bad")),
        ("/draft/revision", json!(0)),
        ("/draft/operation_id", json!("invalid")),
        ("/draft/sha256", json!(sha("other"))),
        ("/sizes/1", json!(current.len() + 1)),
        ("/sizes/0", json!(1_048_577)),
    ] {
        let mut other = input.clone();
        *other.pointer_mut(pointer).unwrap() = value;
        assert!(call(&other, &data).is_err(), "{pointer}");
    }
    let mut extra = input.clone();
    extra["draft"]["other"] = json!("extra");
    assert!(call(&extra, &data).is_err());
    for i in [0, MODULE.len(), data.len() - 1] {
        let mut bad = data.clone();
        bad[i] ^= 1;
        assert!(call(&input, &bad).is_err());
    }
    assert!(call(&input, &data[..data.len() - 1]).is_err());
    let mut same = input.clone();
    same["upstream_ref"] = input["source_ref"].clone();
    same["upstream"] = input["base"].clone();
    same["head"]["snapshot"] = input["source_ref"]["snapshot"].clone();
    assert!(call(&same, &data).is_err());
    let mut other = input.clone();
    other["draft"]["revision"] = json!(5);
    assert_ne!(
        call(&other, &data).unwrap()["plan"]["plan_id"],
        call(&input, &data).unwrap()["plan"]["plan_id"]
    );
}

#[test]
fn declarations_inside_strings_and_comments_are_never_executable_anchors() {
    let text = "#Область Проба\n&НаКлиенте\nАсинх Процедура Пуск(\n    А = \"Проверка\") Экспорт\n    // КонецПроцедуры\n    Т = \"\"\"Так\"\"\n    |КонецПроцедуры\n    |Procedure FalseMatch()\";\nКонецПроцедуры\n#КонецОбласти";
    let ours = text.replace("FalseMatch", "ДругоеИмя");
    let out = run([text, &ours, text]);
    assert_eq!(out["candidate"], ours);
    assert_eq!(out["plan"]["blocks"], 1);
    assert_eq!(out["plan"]["changes"][0]["name"], "Пуск");
}

#[test]
fn unknown_or_changed_envelopes_and_ambiguous_layouts_are_blocked() {
    let valid = "Procedure A()\n    Message(1);\nEndProcedure\n";
    for invalid in [
        valid.replace("A()", "B()"),
        valid.replace("A()", "A(P)"),
        valid.replace("EndProcedure", "EndFunction"),
        valid.replace("Message(1);", "Message(1;"),
        valid.replace("Message(1);", "Message(\"not closed);"),
        valid.replace("Message(1);", "Message(\"bad\nProcedure Fake()\");"),
        valid.replace("Message(1);", "Message(1);\nProcedure Fake()"),
        valid.replace("Message(1);", "#If Client Then\n// x\n#EndIf"),
        valid.replace("Message(1);", "&Annotation"),
        format!("{valid}{}", valid.to_lowercase()),
        format!("\u{feff}{valid}"),
        format!("// file header\n{valid}"),
        format!("{valid}x=1;"),
        valid.replacen('\n', "\r\n", 1),
        valid.replace('\n', "\r\n"),
        valid.replace('\n', "\r"),
        valid.replace("Message", "M\0"),
        String::new(),
    ] {
        let (input, data) = inputs([valid, &invalid, valid]);
        let result = preview(&serde_json::to_vec(&input).unwrap(), &data);
        assert!(
            matches!(result, Err("BSL_UPDATE_LAYOUT" | "BSL_UPDATE_FORMAT")),
            "{invalid:?}"
        );
    }
    for text in [
        format!("{valid}{}", valid.to_lowercase()),
        format!("#If A Then\n{valid}#Else\n{valid}#EndIf\n"),
        valid.replace("Message(1);", "Message(\"bad\nProcedure Fake()\");"),
        format!("X = F(\n{valid});"),
        format!("#Область Дела\n{valid}"),
        "Procedure A() EndProcedure".to_string(),
        "// no methods\n".to_string(),
    ] {
        let (input, data) = inputs([&text, &text, &text]);
        assert_eq!(
            preview(&serde_json::to_vec(&input).unwrap(), &data),
            Err("BSL_UPDATE_LAYOUT"),
            "{text}"
        );
    }
}

#[test]
fn fixed_conditional_envelopes_do_not_mix_branches_or_require_execution() {
    let base = "#Если Сервер Или (Не Клиент И Флаг) Тогда\n#Область Сервер\nПроцедура Сформировать()\n#If Flag Then\nX = 1;\n#ElsIf B Then\nX = 2;\n#Else\nX = 3;\n#EndIf\nКонецПроцедуры\n#КонецОбласти\n#Иначе\nFunction Local()\nReturn 4;\nEndFunction\n#КонецЕсли\n";
    let current = base.replace("X = 2;", "X = 22;");
    let upstream = base.replace("Return 4;", "Return 44;");
    let out = run([base, &current, &upstream]);
    assert_eq!(out["candidate"], current.replace("Return 4;", "Return 44;"));
    let overlap = run([base, &current, &base.replace("X = 3;", "X = 33;")]);
    assert_eq!(overlap["plan"]["status"], "conflict");
    for drift in [
        base.replace("#If Flag Then", "#If Other Then"),
        base.replace("#ElsIf B Then", "#ElsIf C Then"),
        base.replace("#Если Сервер", "#Если Клиент"),
        base.replace("#Else\n", "#Else // moved\n"),
    ] {
        let (h, b) = inputs([base, &drift, &upstream]);
        assert_eq!(
            preview(&serde_json::to_vec(&h).unwrap(), &b),
            Err("BSL_UPDATE_LAYOUT")
        );
    }
}

#[test]
fn conditional_nesting_must_preserve_method_and_region_boundaries() {
    use rentgen_workbench_runtime::bsl_update::inspect_layout;
    let valid = "Procedure Work()\n    Message(1);\nEndProcedure\n";
    for guard in [
        "#If Then",
        "#If X",
        "#If A And Then",
        "#If (A Then",
        "#If A B Then",
        "#If 1 Then",
        "#If Or A Then",
        "#Else",
        "#ElsIf X Then",
        "#Unsupported X",
        "#Region X",
    ] {
        let s = format!("{guard}\n{valid}#EndIf");
        assert_eq!(
            inspect_layout(s.as_bytes()),
            Err("BSL_UPDATE_LAYOUT"),
            "{guard}"
        );
    }
    for s in [
        format!("#If Flag Then\n{valid}#Else\n#Else\n#EndIf"),
        format!("#If Flag Then\n{valid}#Else\n#ElsIf X Then\n#EndIf"),
        format!("#If Flag Then\n{valid}#EndIf invalid"),
        format!("#If Flag Then\n{valid}#Region Test\n#EndIf\n#EndRegion"),
        format!("#If Flag Then\n{}", valid.replace("Message(1);", "#EndIf")),
        format!("{}#EndIf", valid.replace("Message(1);", "#If Flag Then")),
        valid.replace("Message(1);", "F(\n#If Flag Then\n1\n#EndIf\n);"),
        valid.replace("Message(1);", "#If Flag Then\nF(\n#Else\n);\n#EndIf"),
    ] {
        assert_eq!(
            inspect_layout(s.as_bytes()),
            Err("BSL_UPDATE_LAYOUT"),
            "{s}"
        );
    }
    assert_eq!(
        inspect_layout(
            format!(
                "{}{}{}",
                "#If Flag Then\n".repeat(65),
                valid,
                "#EndIf\n".repeat(65)
            )
            .as_bytes()
        ),
        Err("BSL_UPDATE_LIMIT")
    );
}

#[cfg(not(target_arch = "wasm32"))]
mod corpus_diagnostics {
    use super::*;
    use rentgen_workbench_runtime::bsl_update::{
        inspect_layout, inspect_layout_diagnostic, inspect_layout_site, DeclarationSite, MAX_SOURCE,
    };

    fn rejected(bytes: &[u8], code: &'static str, reason: &'static str) {
        let (actual, first, site) = inspect_layout_site(bytes).unwrap_err();
        assert_eq!((actual, first), (code, reason));
        assert_eq!(
            site.is_some(),
            matches!(
                reason,
                "declaration_depth" | "declaration_nested" | "declaration_semicolon"
            )
        );
        assert_eq!(inspect_layout_diagnostic(bytes), Err((code, reason)));
        assert_eq!(inspect_layout(bytes), Err(code));

        // Bind even malformed UTF-8 to the correct draft hash. Both old
        // routes must stop at the original code before returning any plan.
        let (mut header, _) = inputs([MODULE, "", MODULE]);
        header["sizes"][1] = json!(bytes.len());
        header["draft"]["sha256"] = json!(sha(bytes));
        let payload = [MODULE.as_bytes(), bytes, MODULE.as_bytes()].concat();
        let decision = json!({"schema":1,"conflict_plan_id":"f".repeat(64),"choices":[]});
        let header = wire(&header);
        assert_eq!(preview(&header, &payload), Err(code));
        assert_eq!(resolve(&header, &payload, &wire(&decision)), Err(code));
    }

    fn site(text: &str, reason: &'static str) -> DeclarationSite {
        rejected(text.as_bytes(), "BSL_UPDATE_LAYOUT", reason);
        inspect_layout_site(text.as_bytes()).unwrap_err().2.unwrap()
    }

    #[test]
    fn semicolon_uses_the_closing_line_and_checks_the_whole_pair() {
        let reason = "declaration_semicolon";
        let plain = site("Procedure Hidden(); // Private", reason);
        assert_eq!(
            plain,
            DeclarationSite {
                scope: "declaration",
                keyword: "procedure_en",
                dot: "none",
                shape: "semicolon",
                closing: "same_line",
                enclosing: "none",
                line: "comment",
            }
        );
        let text = "\u{feff}Асинх Функция Имя(\r\nЗначение = \"// ; )\") Экспорт; // Скрыто\r\nКонецФункции";
        assert_eq!(
            site(text, reason),
            DeclarationSite {
                keyword: "function_ru",
                shape: "export_semicolon",
                closing: "multiline",
                line: "literal_comment",
                ..plain
            }
        );
        for text in [
            "Procedure Hidden(X = \"// ; \"\"quoted\"\"\");",
            "Procedure Hidden(X = \"Text\n|// Hidden\");",
        ] {
            assert_eq!(site(text, reason).line, "literal");
        }
        assert_eq!(site("Procedure P(X = \"//\"\n);", reason).line, "code");
        assert_eq!(site("Procedure P(X]);", reason).closing, "unbalanced");
        rejected(
            b"Procedure P(X];",
            "BSL_UPDATE_LAYOUT",
            "unmatched_delimiter",
        );
    }

    #[test]
    fn dot_is_lexical_evidence_and_never_a_permission_to_merge() {
        for (line, keyword, dot, shape, closing) in [
            (
                "Объект.ФуНкЦиЯ = 1;",
                "function_ru",
                "identifier",
                "before_equal",
                "none",
            ),
            (
                "Список[0].Процедура;",
                "procedure_ru",
                "postfix",
                "before_separator",
                "none",
            ),
            (
                "Get().Function(\n1);",
                "function_en",
                "postfix",
                "call",
                "multiline",
            ),
            (
                "X.Procedure[2];",
                "procedure_en",
                "identifier",
                "before_index",
                "same_line",
            ),
            (
                "X. // Text\nФункция.Y;",
                "function_ru",
                "split",
                "before_dot",
                "none",
            ),
            ("1.Procedure", "procedure_en", "other", "other", "none"),
            (
                "Async Function Inner()",
                "function_en",
                "none",
                "header",
                "same_line",
            ),
            (
                "Функция Имя\n()",
                "function_ru",
                "none",
                "split_header",
                "same_line",
            ),
            (
                "Procedure Inner(",
                "procedure_en",
                "none",
                "header",
                "unmatched",
            ),
        ] {
            let text = format!("Procedure Outer()\n{line}\nEndProcedure");
            let found = site(&text, "declaration_nested");
            assert_eq!((found.scope, found.enclosing), ("body", "none"));
            assert_eq!((found.keyword, found.dot), (keyword, dot));
            assert_eq!((found.shape, found.closing), (shape, closing));
        }
        let name = site("Procedure Function()\nEndProcedure", "declaration_nested");
        assert_eq!((name.scope, name.shape), ("declaration", "call"));
    }

    #[test]
    fn enclosing_delimiter_is_distinct_from_the_following_call() {
        let reason = "declaration_depth";
        let parameter = site("Procedure P(A = X.Функция)\nEndProcedure", reason);
        assert_eq!(
            (parameter.scope, parameter.enclosing),
            ("parameters", "paren")
        );
        assert_eq!(
            (parameter.shape, parameter.closing),
            ("before_separator", "none")
        );
        let body = site("Procedure P()\nX[Y.Процедура()];\nEndProcedure", reason);
        assert_eq!((body.scope, body.enclosing), ("body", "bracket"));
        assert_eq!((body.shape, body.closing), ("call", "same_line"));
        let annotation = site("&Before(X.Function)\nProcedure P()\nEndProcedure", reason);
        assert_eq!(
            (annotation.scope, annotation.dot),
            ("directive", "identifier")
        );
        let module = site("Call(Procedure Hidden());", reason);
        assert_eq!((module.scope, module.shape), ("module", "inline_header"));
    }

    #[test]
    fn layout_failures_have_one_fixed_reason_without_module_text_or_names() {
        for (text, reason) in [
            ("", "empty_or_comments"),
            ("\u{feff}\r\n// Procedure Secret()\r\n", "empty_or_comments"),
            ("X = \"Procedure Secret()\";", "no_bodies"),
            ("Procedure Secret()\nEndFunction", "body_end"),
            ("EndProcedure", "body_end"),
            ("Procedure Secret()\n", "body_end"),
            (
                "Procedure Secret()\nEndProcedure\nFunction SECRET()\nEndFunction",
                "duplicate_name",
            ),
            ("Procedure Secret(\nEndProcedure", "unmatched_delimiter"),
            (
                "Procedure Secret()\nX[0);\nEndProcedure",
                "unmatched_delimiter",
            ),
            (
                "Procedure Secret()\n&Private\nEndProcedure",
                "annotation_in_body",
            ),
            (
                "Secret(\n#If A Then\n1\n#EndIf\n);",
                "preprocessor_placement",
            ),
            ("#If Secret And Then", "preprocessor_condition"),
            ("#Else", "preprocessor_section"),
            (
                "#Region Secret\nProcedure P()\nEndProcedure",
                "preprocessor_section",
            ),
            (
                "Procedure P()\n#If Secret Then\nEndProcedure",
                "preprocessor_section",
            ),
            ("X = \"Secret", "unterminated_literal"),
            ("X = \"Secret\nNoPipe\";", "multiline_literal"),
        ] {
            rejected(text.as_bytes(), "BSL_UPDATE_LAYOUT", reason);
        }
    }

    #[test]
    fn rejected_signatures_report_only_the_first_failed_boundary() {
        for (text, reason) in [
            ("Call(Procedure Hidden());", "declaration_depth"),
            (
                "Procedure Outer()\nFunction Inner()\nEndFunction\nEndProcedure",
                "declaration_nested",
            ),
            ("X Async Procedure Hidden()", "declaration_start"),
            ("Procedure", "declaration_name_missing"),
            ("Function ()\nEndFunction", "declaration_name_missing"),
            ("Процедура\nКонецПроцедуры", "declaration_name_missing"),
            ("Function 123()\nEndFunction", "declaration_name_invalid"),
            ("Procedure\n\"// Hidden\"", "declaration_name_invalid"),
            ("Procedure\nHidden()\nEndProcedure", "declaration_name_line"),
            ("Procedure Secret\nEndProcedure", "declaration_open_missing"),
            (
                "Function Secret // Private\nEndFunction",
                "declaration_open_missing",
            ),
            (
                "Функция Пример\r\n()\r\nКонецФункции",
                "declaration_open_line",
            ),
            (
                "Procedure\n#If Secret Then\nHidden()",
                "declaration_directive",
            ),
            (
                "Функция Пример\n#Если Сервер Тогда\n()",
                "declaration_directive",
            ),
            (
                "\u{feff}Асинх Процедура // Скрыто\r\nПример()\r\nКонецПроцедуры",
                "declaration_comment",
            ),
            (
                "Procedure Secret\n // Private\n()\nEndProcedure",
                "declaration_comment",
            ),
            ("Procedure Secret(); // Private", "declaration_semicolon"),
            ("Функция Пример() Экспорт;", "declaration_semicolon"),
            ("Procedure Secret() Extra\nEndProcedure", "declaration_tail"),
            ("Procedure Secret(); Hidden()", "declaration_tail"),
            ("Function F() Export Extra", "declaration_export_tail"),
            // The existing checks for duplicate names and directives within
            // parameters still take precedence over later signature problems.
            (
                "Procedure Secret()\nEndProcedure\nFunction SECRET\n()",
                "duplicate_name",
            ),
            (
                "Procedure Secret(\n#If A Then\nX\n#EndIf\n)\nEndProcedure",
                "preprocessor_placement",
            ),
        ] {
            rejected(text.as_bytes(), "BSL_UPDATE_LAYOUT", reason);
        }
        let long = format!("Procedure {}()\nEndProcedure", "Я".repeat(257));
        rejected(
            long.as_bytes(),
            "BSL_UPDATE_LAYOUT",
            "declaration_name_invalid",
        );
    }

    #[test]
    fn format_checks_still_precede_lexical_rejections() {
        rejected(b"\xff\0", "BSL_UPDATE_FORMAT", "invalid_utf8");
        rejected(b"\0\r", "BSL_UPDATE_FORMAT", "nul_or_bom");
        rejected("X\u{feff}".as_bytes(), "BSL_UPDATE_FORMAT", "nul_or_bom");
        rejected(b"\r\n\n", "BSL_UPDATE_FORMAT", "line_endings");
        rejected(b"Procedure P()\r", "BSL_UPDATE_FORMAT", "line_endings");
    }

    #[test]
    fn every_layout_limit_retains_its_public_code() {
        let code = "BSL_UPDATE_LIMIT";
        rejected(&vec![0xff; MAX_SOURCE + 1], code, "source_bytes");
        rejected(&vec![b'\n'; 200_001], code, "lines");
        rejected(&vec![b';'; 100_001], code, "tokens");
        let bodies = (0..2049)
            .map(|n| format!("Procedure P{n}()\nEndProcedure\n"))
            .collect::<String>();
        rejected(bodies.as_bytes(), code, "bodies");
        rejected(
            "#If A Then\n".repeat(65).as_bytes(),
            code,
            "preprocessor_depth",
        );
    }

    #[test]
    fn accepted_counts_include_empty_bodies_and_guarded_declarations() {
        for (text, count) in [
            ("Procedure Secret()\nEndProcedure", 1),
            ("Procedure Secret( // X\nArg)\nEndProcedure", 1),
            ("Асинх Функция Пример() Экспорт // Текст\nКонецФункции", 1),
            ("#If A Then\nFunction Secret()\nEndFunction\n#EndIf", 1),
            ("#Region Function\nProcedure P()\n// X.Procedure\nY = \"X.Функция\";\nEndProcedure\n#EndRegion", 1),
            (MODULE, 2),
        ] {
            assert_eq!(inspect_layout_site(text.as_bytes()), Ok(count));
            assert_eq!(inspect_layout_diagnostic(text.as_bytes()), Ok(count));
            assert_eq!(inspect_layout(text.as_bytes()), Ok(count));
        }
    }
}

#[test]
fn bounded_output_rejects_oversized_assembly_and_unrepresentable_evidence() {
    fn check(texts: [&str; 3]) {
        let (input, data) = inputs(texts);
        assert_eq!(
            preview(&serde_json::to_vec(&input).unwrap(), &data),
            Err("BSL_UPDATE_LIMIT")
        );
    }
    let body = "//".to_string() + &"x".repeat(530_000);
    check([
        MODULE,
        &MODULE.replace("X = 1;", &body),
        &MODULE.replace("Return 2;", &body),
    ]);
    let many = (0..257)
        .map(|n| format!("Procedure P{n}()\nX = 1;\nEndProcedure\n"))
        .collect::<String>();
    check([&many, &many.replace("X = 1", "X = 2"), &many]);
    let maximum = many.replacen("X = 1", "X = 2", 256);
    let result = run([&many, &maximum, &many]);
    assert_eq!(result["plan"]["changes"].as_array().unwrap().len(), 256);
    let tokens = MODULE.replace("X = 1;", &";".repeat(100_001));
    check([MODULE, &tokens, MODULE]);
    let lines = MODULE.replace("X = 1;", &"\r\n".repeat(200_001));
    check([MODULE, &lines, MODULE]);
    assert_eq!(preview(&vec![0; 32769], &[]), Err("BSL_UPDATE_LIMIT"));
}
