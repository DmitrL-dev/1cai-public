//! Projection for the cursor in the already-open, verified BSL editor.
//! Core columns count Unicode scalars from one. Editor offsets count UTF-16
//! units from zero. Neither paths nor executable bytes are returned here.
use super::{hash, Result};
use crate::{attachment_hint, scan::ident_part};
use serde::Deserialize;
use serde_json::{json, Value};

const INVALID: &str = "WORKBENCH_BINDING_MISMATCH";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    sha256: String,
    line: u32,
    character: u32,
    visible_bom: bool,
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
    let source = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    if c.visible_bom && raw.len() == source.len() {
        return Err(INVALID);
    }
    let bom = |line| u32::from(line == 0 && c.visible_bom);
    let cursor = c.character.checked_sub(bom(c.line)).ok_or(INVALID)?;
    let line = row(source, c.line).ok_or(INVALID)?;
    let scalar = column(line, cursor).ok_or(INVALID)?;
    let expected = hash(&c.sha256).map_err(|_| INVALID)?;
    let Some(site) =
        attachment_hint(raw, expected, c.line + 1, scalar, || true).map_err(|_| INVALID)?
    else {
        return Ok(Value::Null);
    };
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
