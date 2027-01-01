//! Shared immutable inputs for the installed preview and its offline replay.
//! Captures receive fresh project and snapshot IDs from the installed Core.
use rentgen_workbench_runtime::{digest, semantic::hex};
use serde_json::{json, Value};

pub(super) const MODULE: &str = "CommonModules/Склад/Ext/Module.bsl";
const UUID: &str = "1779fb0b-402b-4da9-ae35-b3d5c5d22fff";
pub(super) const DECLARATION: &str = "CommonModules/Склад.xml";
pub(super) const DRAFT_ID: &str = "73115a9a-95e4-4829-9589-fd7f0646571a";
pub(super) const OPERATION_ID: &str = "f55939c3-702c-4c7d-8d12-9239a7b84d3e";

pub(super) fn declaration() -> String {
    descriptor("Склад", UUID)
}

pub(super) fn descriptor(name: &str, uuid: &str) -> String {
    format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonModule uuid="{uuid}"><Properties><Name>{name}</Name></Properties></CommonModule></MetaDataObject>"#
    )
}

pub(super) fn texts() -> [String; 3] {
    use super::preview_module::module;
    [
        module(false, false),
        module(true, false),
        module(false, true),
    ]
}

pub(super) fn reference(snapshot: &Value, text: &str) -> Value {
    json!({"snapshot":snapshot,"layer_id":"base","relative_path":MODULE,"raw_sha256":hex(digest(text.as_bytes()))})
}

fn binding(reference: &Value, xml: &str) -> Value {
    let pin = &reference["snapshot"];
    json!({"project_id":pin["project_id"],"snapshot":pin["snapshot_id"],"path":format!("base/{MODULE}"),
        "sha256":reference["raw_sha256"],"source_format":"designer_xml","encoding":"xml",
        "object":{"path":format!("base/{DECLARATION}"),"name":"Склад","kind":"CommonModule","uuid":UUID,
            "sha256":hex(digest(xml.as_bytes()))},"owner":null})
}

pub(super) fn header(base: &Value, head: &Value, proposal: &Value, texts: &[String; 3]) -> Value {
    let xml = declaration();
    let original = reference(base, &texts[0]);
    let incoming = reference(&head["snapshot"], &texts[2]);
    json!({"base":binding(&original,&xml),"upstream":binding(&incoming,&xml),
        "source_ref":original,"upstream_ref":incoming,"head":head,
        "draft":{"draft_id":DRAFT_ID,"revision":1,"operation_id":OPERATION_ID,
            "sha256":hex(digest(texts[1].as_bytes()))},
        "proposal_content_id":proposal,"sizes":texts.each_ref().map(String::len)})
}
