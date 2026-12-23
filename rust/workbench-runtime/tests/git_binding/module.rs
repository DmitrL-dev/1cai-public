use super::{correlate_files, file_plan, refresh_files};
use rentgen_workbench_runtime::git_binding::files::module::{observe, Choice, Side};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn selected(change: &str) -> (Value, Value) {
    let (mut request, mut body) = file_plan(40);
    let path = "Source/Мой слой/CommonModules/Orders/Ext/Module.bsl";
    body["plan"]["items"][0]["path"] = json!(path);
    refresh_files(&mut body);
    request["module"] = json!({"path":path,"plan_id":body["plan"]["plan_id"]});
    let choice: Choice = serde_json::from_value(request["module"].clone()).unwrap();
    let sides=["base","current","upstream"].map(|role|{
        let selected=role=="current";
        let layer=if selected && change=="layer" {"addon"}else{"other"};
        let fmt=if selected && change=="format" {"edt"}else{"designer_xml"};
        let uuid=if selected && change=="object" {"dacf19ed-bef8-4b7d-8966-15441a7b285a"}
            else {"e907b315-5664-4ac4-b783-83cb92ddb542"};
        let binding=json!({"project_id":body["project_id"],"snapshot":body[role]["snapshot"]["snapshot_id"],
            "sha256":body["plan"]["items"][0][role]["sha256"],
            "source_format":fmt,"encoding":"xml","owner":null,
            "path":format!("{layer}/CommonModules/Orders/Ext/Module.bsl"),
            "object":{"kind":"CommonModule","path":format!("{layer}/CommonModules/Orders.xml"),
                "name":"Orders","uuid":uuid,"sha256":if selected && !change.is_empty() {"e".repeat(64)}else{"8".repeat(64)}}});
        let key=json!({"schema":1,"kind":"rentgen.snapshot-module","identity":binding});
        let id=format!("{:x}",Sha256::digest(key.to_string()));
        Some(Side{identity:serde_json::from_value(binding).unwrap(),module_input_id:id,
            layer_root:"Source/Мой слой".to_owned(),layer_kind:"extension".to_owned()})
    });
    let proof = observe(&body, &choice, sides).unwrap();
    (request, json!({"git_base":body,"module_review":proof}))
}

#[test]
fn a_nested_layer_is_not_a_source_path_and_does_not_imply_origin() {
    for (kind, state) in [
        ("", "same_identity"),
        ("descriptor", "same_identity"),
        ("layer", "layer_changed"),
        ("object", "object_changed"),
        ("format", "format_changed"),
    ] {
        let (request, report) = selected(kind);
        let view = correlate_files(&request, &report).unwrap();
        let review = &view["module_review"];
        assert_eq!(review["state"], state);
        assert_eq!(review["descriptors_match"], kind.is_empty());
        assert_eq!(review["write_allowed"], false);
        assert_eq!(review["live_verified"], false);
        assert_eq!(review["vendor_verified"], false);
        assert_eq!(
            view["module_display"]["detail"]
                .as_str()
                .unwrap()
                .matches("CommonModule.Orders")
                .count(),
            3
        );
        assert_ne!(review["review_id"], review["evidence_id"]);
    }
}

#[test]
fn same_file_and_new_envelope_do_not_bind_a_different_input() {
    let (request, report) = selected("");
    for (field, value) in [
        ("/current/layer_root", json!(".")),
        ("/base/layer_kind", json!("developer")),
        ("/upstream/identity/object/name", json!("Returns")),
        (
            "/upstream/identity/object/path",
            json!("other/CommonModules/Else.xml"),
        ),
        (
            "/current/identity/project_id",
            json!("9a27f367-fd39-4623-b924-1d4e4ac1f65d"),
        ),
        ("/base/identity/sha256", json!("d".repeat(64))),
        ("/base/identity/snapshot", json!("c".repeat(64))),
        (
            "/current/identity/path",
            json!("OTHER/CommonModules/Orders/Ext/Module.bsl"),
        ),
        ("/current/identity/encoding", json!("mdo")),
        (
            "/current/identity/object/uuid",
            json!("00000000-0000-0000-0000-000000000000"),
        ),
        ("/base/module_input_id", json!("9".repeat(64))),
        ("/vendor_verified", json!(true)),
        ("/write_allowed", json!(true)),
        ("/action", json!("take_upstream")),
        ("/evidence_id", json!("d".repeat(64))),
    ] {
        let mut changed = report.clone();
        let review = &mut changed["module_review"];
        *review.pointer_mut(field).unwrap() = value;
        if field.contains("/identity/") {
            let side = &mut review[field.split('/').nth(1).unwrap()];
            let key =
                json!({"kind":"rentgen.snapshot-module","schema":1,"identity":side["identity"]});
            side["module_input_id"] = json!(format!("{:x}", Sha256::digest(key.to_string())));
        }
        review.as_object_mut().unwrap().remove("review_id");
        review["review_id"] = json!(format!("{:x}", Sha256::digest(review.to_string())));
        assert!(correlate_files(&request, &changed).is_err(), "{field}");
    }
}
