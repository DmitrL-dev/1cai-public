//! Verify a proposed undoable replacement of the working buffer. The host
//! reads the exact confirmed version twice. This function never receives
//! unsaved text, requests editor changes or grants permission to save a file.
use super::{id, Result, Selection, INVALID, MISMATCH};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    selection: Selection,
    version: u32,
    encoding: String,
    eol: String,
    expected: Option<String>,
}

/// Validate bytes from a fresh Core read. A second matching call after the
/// user confirms must name the same proposal, not just the same text.
pub fn discard_plan(header: &[u8], raw: &[u8]) -> Result<Value> {
    if header.len() > 32768 || raw.len() > 1024 * 1024 {
        return Err(INVALID);
    }
    let request: Request = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let selected = &request.selection;
    let binding = selected.working_binding()?;
    let saved = selected.saved()?;
    let working = selected.working.as_ref().ok_or(MISMATCH)?;
    if !working.dirty || working.disk_sha256 != saved || request.version == 0 {
        return Err(MISMATCH);
    }
    if format!("{:x}", Sha256::digest(raw)) != saved {
        return Err(MISMATCH);
    }
    let text = std::str::from_utf8(raw).map_err(|_| INVALID)?;
    let bom = text.starts_with('\u{feff}');
    let encoding = if bom { "utf8bom" } else { "utf8" };
    if request.encoding != encoding
        || text.contains('\0')
        || !matches!(request.eol.as_str(), "LF" | "CRLF")
    {
        return Err(MISMATCH);
    }
    let crlf = request.eol == "CRLF";
    for (i, byte) in raw.iter().enumerate() {
        let prev_cr = i != 0 && raw[i - 1] == b'\r';
        if (*byte == b'\n' && crlf != prev_cr) || (*byte == b'\r' && raw.get(i + 1) != Some(&b'\n'))
        {
            return Err(MISMATCH);
        }
    }
    let plan = id(&json!({
        "schema":1, "kind":"rentgen.restore-buffer", "binding":binding,
        "version":request.version,"encoding":encoding,"eol":request.eol
    }))?;
    if request.expected.as_ref().is_some_and(|p| p != &plan) {
        return Err(MISMATCH);
    }
    Ok(json!({
        "schema":1,"scope":"working-buffer-only","plan_id":plan,"saved_sha256":saved,
        "revision":selected.draft.as_ref().map_or(0,|draft| draft.revision),
        "bom":bom,"confirmed":request.expected.is_some(),"write_allowed":false
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(raw: &[u8]) -> Value {
        let sha = format!("{:x}", Sha256::digest(raw));
        json!({
            "selection":{
                "source_ref":{
                    "snapshot":{"project_id":"11111111-1111-4111-8111-111111111111",
                                "snapshot_id":"a".repeat(64),"manifest_hash":"a".repeat(64)},
                    "layer_id":"base","relative_path":"Общий/Module.bsl","raw_sha256":sha
                },
                "working":{"dirty":true,"save_unresolved":false,"disk_sha256":sha}
            },
            "version":3,"encoding":"utf8","eol":"LF"
        })
    }

    fn plan(request: &Value, raw: &[u8]) -> Result<Value> {
        discard_plan(&serde_json::to_vec(request).unwrap(), raw)
    }

    #[test]
    fn confirmation_pins_the_operation_even_when_text_is_identical() {
        let raw = "Процедура Тест()\nКонецПроцедуры\n".as_bytes();
        let mut request = request(raw);
        let initial = plan(&request, raw).unwrap();
        assert_eq!(initial["revision"], 0);
        assert_eq!(initial["confirmed"], false);
        assert_eq!(initial["write_allowed"], false);
        request["expected"] = initial["plan_id"].clone();
        assert_eq!(plan(&request, raw).unwrap()["confirmed"], true);
        request["selection"]["draft"] = json!({
            "draft_id":"11111111-1111-4111-8111-111111111111","revision":2,
            "operation_id":"22222222-2222-4222-8222-222222222222",
            "sha256":format!("{:x}",Sha256::digest(raw))
        });
        request["selection"]["proposal_content_id"] = json!("4".repeat(64));
        request["selection"]["source_ref"]["raw_sha256"] = json!("5".repeat(64));
        assert!(plan(&request, raw).is_err());
        request["expected"] = Value::Null;
        let draft = plan(&request, raw).unwrap();
        assert_eq!(draft["revision"], 2);
        request["expected"] = draft["plan_id"].clone();
        assert_eq!(plan(&request, raw).unwrap()["confirmed"], true);
        for (path, value) in [
            (
                "/selection/draft/operation_id",
                json!("33333333-3333-4333-8333-333333333333"),
            ),
            ("/selection/draft/revision", json!(3)),
            (
                "/selection/source_ref/relative_path",
                json!("Другой/Module.bsl"),
            ),
            ("/selection/proposal_content_id", json!("c".repeat(64))),
            ("/version", json!(4)),
        ] {
            let mut other = request.clone();
            *other.pointer_mut(path).unwrap() = value;
            assert_eq!(plan(&other, raw), Err(MISMATCH));
        }
    }

    #[test]
    fn reject_unresolved_changed_or_malformed_working_copies() {
        let raw = b"one\n";
        let original = request(raw);
        for (path, value) in [
            ("/selection/working/disk_sha256", json!("b".repeat(64))),
            ("/selection/working/dirty", json!(false)),
            ("/selection/working/save_unresolved", json!(true)),
            ("/selection/working/dirty", json!(1)),
            ("/version", json!(0)),
            ("/version", json!(-1)),
            ("/eol", json!("auto")),
            ("/encoding", json!("windows1251")),
        ] {
            let mut candidate = original.clone();
            *candidate.pointer_mut(path).unwrap() = value;
            assert!(plan(&candidate, raw).is_err());
        }
        assert!(plan(&original, b"two\n").is_err());
        let mut unknown = original;
        unknown["file"] = json!("module.bsl");
        assert!(plan(&unknown, raw).is_err());
        for bytes in [b"a\0b".as_slice(), b"\xff", b"a\rb", b"a\r\nb\n", b"x\r\n"] {
            assert!(plan(&request(bytes), bytes).is_err());
        }
        let huge = vec![b'a'; 1024 * 1024 + 1];
        assert!(plan(&request(&huge), &huge).is_err());
    }

    #[test]
    fn bom_and_endings_must_match_the_open_model() {
        let raw = "\u{feff}Тест();\r\n".as_bytes();
        let mut req = request(raw);
        req["eol"] = json!("CRLF");
        assert!(plan(&req, raw).is_err());
        req["encoding"] = json!("utf8bom");
        assert_eq!(plan(&req, raw).unwrap()["bom"], true);
        req["eol"] = json!("LF");
        assert!(plan(&req, raw).is_err());
    }
}
