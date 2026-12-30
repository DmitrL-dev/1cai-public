//! Projection for the cursor in the already-open, verified BSL editor.
//! Core columns count Unicode scalars from one. Editor offsets count UTF-16
//! units from zero. Neither paths nor executable bytes are returned here.
use super::{hash, Result};
use crate::{attachment_hint, scan::ident_part, AttachmentHint};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const INVALID: &str = "WORKBENCH_BINDING_MISMATCH";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    sha256: String,
    line: u32,
    character: u32,
    visible_bom: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Point {
    line: u32,
    character: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    anchor: Point,
    active: Point,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Return {
    sha256: String,
    visible_bom: bool,
    original: Selection,
    current: Selection,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Working {
    revision: crate::revision::Selection,
    version: u64,
    original: Selection,
    back: Option<Back>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Back {
    mark: String,
    current: Selection,
}

fn row(mut text: &str, index: u32) -> Option<&str> {
    for _ in 0..index {
        let split = text.find(['\r', '\n'])?;
        let tail = &text[split..];
        text = tail.strip_prefix("\r\n").unwrap_or(&tail[1..]);
    }
    Some(text.split(['\r', '\n']).next().unwrap_or_default())
}

fn column(text: &str, offset: u32) -> Option<u32> {
    let mut start = 1;
    let mut at = 0;
    for (i, c) in text.chars().enumerate() {
        if at == offset {
            return Some(start);
        }
        at += c.len_utf16() as u32;
        if at > offset {
            return None;
        }
        if !ident_part(c) {
            start = i as u32 + 2;
        }
    }
    (at == offset).then_some(start)
}

pub fn target(header: &[u8], bytes: &[u8]) -> Result<Value> {
    if bytes.len() > 1024 * 1024 || header.len() > 256 {
        return Err("MODULE_INDEX_LIMIT");
    }
    let c: Cursor = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let raw = std::str::from_utf8(bytes).map_err(|_| "DOCUMENT_NOT_UTF8")?;
    project(&c, raw)
}

fn project(c: &Cursor, raw: &str) -> Result<Value> {
    let Some((_, site)) = site_at(c, raw)? else {
        return Ok(Value::Null);
    };
    destination(&site, raw, c.visible_bom)
}

fn site_at<'a>(c: &Cursor, raw: &'a str) -> Result<Option<(u32, AttachmentHint<'a>)>> {
    let source = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    if c.visible_bom && raw.len() == source.len() {
        return Err(INVALID);
    }
    let bom = |line| u32::from(line == 0 && c.visible_bom);
    let cursor = c.character.checked_sub(bom(c.line)).ok_or(INVALID)?;
    let line = row(source, c.line).ok_or(INVALID)?;
    let scalar = column(line, cursor).ok_or(INVALID)?;
    let expected = hash(&c.sha256).map_err(|_| INVALID)?;
    attachment_hint(raw, expected, c.line + 1, scalar, || true)
        .map(|site| site.map(|hint| (scalar, hint)))
        .map_err(|_| INVALID)
}

fn destination(site: &AttachmentHint<'_>, raw: &str, visible_bom: bool) -> Result<Value> {
    let source = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let bom = |line| u32::from(line == 0 && visible_bom);
    let target = site.line - 1;
    let text = row(source, target).ok_or(INVALID)?;
    let prefix = text.chars().take((site.column - 1) as usize);
    let character = prefix.map(|c| c.len_utf16() as u32).sum::<u32>() + bom(target);
    let keyword: String = text
        .chars()
        .skip((site.column - 1) as usize)
        .take_while(|&ch| ident_part(ch))
        .collect();
    let candidates: Vec<_> = site.call.candidates.iter().map(|x| x.name).collect();
    Ok(
        json!({"line":target,"character":character,"keyword":keyword,
        "template":site.template,"alias":site.alias,"candidates":candidates,
        "confirmed":false}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnedReview {
    source_ref: super::Source,
    original: Selection,
    visible_bom: bool,
    previous_snapshot: String,
    review_id: String,
    report_sha256: String,
    report: Value,
}

/// The caller owns the private Core channel. The first authorized response
/// pins the complete presentation, including text omitted from review_id.
/// Neither digest can establish provenance or replace a fresh Core read.
pub fn owned_review(header: &[u8], bytes: &[u8]) -> Result<Value> {
    if bytes.len() > 1024 * 1024 || header.len() > 32768 {
        return Err("MODULE_INDEX_LIMIT");
    }
    let request: OwnedReview = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let report = &request.report;
    let reference = &request.source_ref;
    let snapshot = &reference.snapshot;
    let current = &snapshot.snapshot_id;
    let previous = &request.previous_snapshot;
    let digest = |s: &str| hash(s).is_ok() && !s.bytes().any(|c| c.is_ascii_uppercase());
    let encoded = serde_json::to_vec(report).map_err(|_| INVALID)?;
    if format!("{:x}", Sha256::digest(encoded)) != request.report_sha256
        || !digest(&request.review_id)
        || report["review_id"] != request.review_id
        || report["schema"] != 1
        || report["profile"] != "owned-delivery-review-linux-x86_64"
        || report["runtime_observed"] != false
        || report["analyzer_started"] != false
        || report["call_to_export_confirmed"] != false
        || snapshot.project_id.is_empty()
        || report["project_id"] != snapshot.project_id
        || !digest(current)
        || !digest(previous)
        || current != &snapshot.manifest_hash
        || previous == current
        || report["old"]["snapshot"] != *previous
        || report["new"]["snapshot"] != *current
        || reference.layer_id != "base"
        || reference.relative_path != "CommonModules/Shipping/Ext/Module.bsl"
        || !digest(&reference.raw_sha256)
        || report["archive_source"] != "base/CommonTemplates/Delivery/Ext/Template.bin"
        || report["template_declaration"]["source"] != "base/CommonTemplates/Delivery.xml"
        || report["template_declaration"]["payload_verified"] != true
    {
        return Err(INVALID);
    }
    let raw = std::str::from_utf8(bytes).map_err(|_| "DOCUMENT_NOT_UTF8")?;
    let anchor = &request.original.anchor;
    let visible = if request.visible_bom {
        raw
    } else {
        raw.strip_prefix('\u{feff}').unwrap_or(raw)
    };
    column(row(visible, anchor.line).ok_or(INVALID)?, anchor.character).ok_or(INVALID)?;
    let cursor = Cursor {
        sha256: reference.raw_sha256.clone(),
        visible_bom: request.visible_bom,
        line: request.original.active.line,
        character: request.original.active.character,
    };
    let (scalar, site) = site_at(&cursor, raw)?.ok_or(INVALID)?;
    let types: Vec<_> = site
        .call
        .candidates
        .iter()
        .map(|c| json!({"name":c.name,"line":c.line,"column":c.column}))
        .collect();
    let call = json!({
        "source":format!("{}/{}", reference.layer_id, reference.relative_path),
        "raw_sha256":reference.raw_sha256, "line":cursor.line + 1, "column":scalar,
        "method":site.call.method, "receiver":site.call.receiver, "candidates":types, "confirmed":null,
        "attachment":{"template":site.template,"alias":site.alias,"line":site.line,"column":site.column}
    });
    if site.template != "Delivery" || types.len() != 2 || report["callsite"] != call {
        return Err(INVALID);
    }
    let explanation = &report["explanation"];
    let limitations = explanation["limitations"].as_array().ok_or(INVALID)?;
    let views = report["comparison"].as_array().ok_or(INVALID)?;
    let message = |v: &Value| {
        v.as_str().is_some_and(|s| {
            !s.is_empty() && s.chars().count() <= 256 && !s.chars().any(char::is_control)
        })
    };
    if explanation
        .as_object()
        .is_none_or(|fields| fields.len() != 7)
        || explanation["schema"] != 1
        || !["location", "changed", "identical", "unconfirmed"]
            .iter()
            .all(|&field| message(&explanation[field]))
        || limitations.len() > 9
        || !limitations.iter().all(message)
        || explanation["partial"] != !limitations.is_empty()
        || views.len() != 2
        || !views[0]["diff_id"].as_str().is_some_and(digest)
        || views[0]["diff_id"] != views[1]["diff_id"]
        || views[0]["partial_codes"] != views[1]["partial_codes"]
        || views[0]["partial_codes"].as_array().ok_or(INVALID)?.len() != limitations.len()
    {
        return Err(INVALID);
    }
    // The two projections may classify either export in either list.
    // Check the displayed names against the authorized views, including an empty view.
    let mut names = Vec::with_capacity(2);
    for (view, (field, label)) in views
        .iter()
        .zip([("changed", "Изменения"), ("identical", "Совпадения")])
    {
        let start = names.len();
        for value in view["inferred"].as_array().ok_or(INVALID)? {
            let name = value.as_str().ok_or(INVALID)?;
            if !matches!(name, "rentgen_delivery_days" | "rentgen_delivery_fee")
                || names.contains(&name)
            {
                return Err(INVALID);
            }
            names.push(name);
        }
        let listed = if names.len() == start {
            "нет в этой выборке".to_owned()
        } else {
            names[start..].join(", ")
        };
        if view["view"] != field
            || view["partial_causes"] != limitations.len()
            || explanation[field] != format!("{label} по данным Zword — {listed}.")
        {
            return Err(INVALID);
        }
    }
    if names.len() != 2 {
        return Err(INVALID);
    }
    Ok(json!({
        "review_id":request.review_id,
        "target":destination(&site,raw,request.visible_bom)?,
        "explanation":explanation,
        "runtime_observed":false, "call_to_export_confirmed":false
    }))
}

/// The host owns the original selection for this document. Resolve the
/// attachment again on fresh bytes and require that its exact highlighted
/// keyword is still selected. Preserve direction, including reversed ranges.
pub fn return_to_call(header: &[u8], bytes: &[u8]) -> Result<Value> {
    if bytes.len() > 1024 * 1024 || header.len() > 512 {
        return Err("MODULE_INDEX_LIMIT");
    }
    let back: Return = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let raw = std::str::from_utf8(bytes).map_err(|_| "DOCUMENT_NOT_UTF8")?;
    restore(back, raw)
}

/// The host authorizes the saved base on each command. Resolve the method
/// against the current buffer, keeping only a digest for the return trip.
/// The digest detects a change. It cannot authorize a read or start a save.
pub fn working(header: &[u8], bytes: &[u8]) -> Result<Value> {
    if bytes.len() > 1024 * 1024 || header.len() > 32768 {
        return Err("MODULE_INDEX_LIMIT");
    }
    let request: Working = serde_json::from_slice(header).map_err(|_| INVALID)?;
    if !(1..=9_007_199_254_740_991).contains(&request.version) {
        return Err(INVALID);
    }
    let raw = std::str::from_utf8(bytes).map_err(|_| "DOCUMENT_NOT_UTF8")?;
    let visible_bom = raw.starts_with('\u{feff}');
    let binding = request.revision.working_binding()?;
    let sha256 = format!("{:x}", Sha256::digest(bytes));
    let key = serde_json::to_vec(&(
        "rentgen-editor-attachment-v1",
        binding,
        request.version,
        &request.original,
        &sha256,
    ))
    .map_err(|_| INVALID)?;
    let mark = format!("{:x}", Sha256::digest(key));
    if let Some(back) = request.back {
        if back.mark != mark {
            return Err(INVALID);
        }
        return restore(
            Return {
                sha256,
                visible_bom,
                original: request.original,
                current: back.current,
            },
            raw,
        );
    }
    let anchor = &request.original.anchor;
    column(row(raw, anchor.line).ok_or(INVALID)?, anchor.character).ok_or(INVALID)?;
    let cursor = Cursor {
        sha256,
        visible_bom,
        line: request.original.active.line,
        character: request.original.active.character,
    };
    let mut jump = project(&cursor, raw)?;
    if !jump.is_null() {
        jump["edit_mark"] = json!(mark);
    }
    Ok(jump)
}

fn restore(back: Return, raw: &str) -> Result<Value> {
    let cursor = Cursor {
        sha256: back.sha256,
        visible_bom: back.visible_bom,
        line: back.original.active.line,
        character: back.original.active.character,
    };
    let jump = project(&cursor, raw)?;
    let keyword = jump["keyword"].as_str().ok_or(INVALID)?;
    let selected = &back.current;
    if selected.anchor.line != selected.active.line
        || jump["line"] != selected.anchor.line
        || jump["character"] != selected.anchor.character
        || selected
            .active
            .character
            .checked_sub(selected.anchor.character)
            != Some(keyword.encode_utf16().count() as u32)
    {
        return Err(INVALID);
    }
    let visible = if back.visible_bom {
        raw
    } else {
        raw.strip_prefix('\u{feff}').unwrap_or(raw)
    };
    let anchor = &back.original.anchor;
    column(row(visible, anchor.line).ok_or(INVALID)?, anchor.character).ok_or(INVALID)?;
    Ok(json!(back.original))
}
