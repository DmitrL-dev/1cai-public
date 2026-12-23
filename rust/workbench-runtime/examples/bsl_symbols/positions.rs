//! LSP columns count UTF-16 units. Core columns count Unicode scalars from one.
use super::protocol::Result;
use rentgen_workbench_runtime::key;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd, Serialize)]
pub struct Span {
    pub line: u32,
    pub start: u32,
    pub end: u32,
}
pub type Symbols = BTreeMap<String, Vec<Span>>;
pub fn lines(source: &str) -> Vec<&str> {
    let mut rest = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut rows = Vec::new();
    while let Some(i) = rest.find(['\n', '\r']) {
        rows.push(&rest[..i]);
        let n = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
        rest = &rest[i + n..];
    }
    rows.push(rest);
    rows
}
fn offset(value: &Value) -> Result<u32> {
    value
        .as_u64()
        .and_then(|v| v.try_into().ok())
        .ok_or("POSITION")
}
fn cut(text: &str, units: u32) -> Result<usize> {
    let mut seen = 0;
    for (i, ch) in text.char_indices() {
        if seen == units {
            return Ok(i);
        }
        seen += ch.len_utf16() as u32;
        if seen > units {
            return Err("SURROGATE");
        }
    }
    (seen == units).then_some(text.len()).ok_or("COLUMN")
}
pub fn span(range: &Value, rows: &[&str], name: &str) -> Result<Span> {
    let line = offset(&range["start"]["line"])?;
    let start = offset(&range["start"]["character"])?;
    let end = offset(&range["end"]["character"])?;
    if offset(&range["end"]["line"])? != line || end <= start {
        return Err("RANGE");
    }
    let text = rows.get(line as usize).ok_or("LINE")?;
    let word = &text[cut(text, start)?..cut(text, end)?];
    if key(word) != key(name) {
        return Err("NAME");
    }
    Ok(Span { line, start, end })
}
pub fn local(rows: &[&str], (line, column): (u32, u32), name: &str) -> Result<Span> {
    let line = line.checked_sub(1).ok_or("CORE_LINE")?;
    let text = rows.get(line as usize).ok_or("CORE_ROW")?;
    let col = column.checked_sub(1).ok_or("CORE_COLUMN")? as usize;
    let (begin, _) = text.char_indices().nth(col).ok_or("CORE_OFFSET")?;
    let token = &text[begin..];
    let bytes = token
        .find(|c: char| c != '_' && !c.is_alphanumeric())
        .unwrap_or(token.len());
    if key(&token[..bytes]).as_ref() != name || bytes == 0 {
        return Err("CORE_NAME");
    }
    let start = text[..begin].encode_utf16().count() as u32;
    let end = start + token[..bytes].encode_utf16().count() as u32;
    Ok(Span { line, start, end })
}

#[derive(Clone, Copy, Debug, Serialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum CallbackKind {
    Idle,
    ThisForm,
    ThisObject,
}

/// Dispatch coordinates point to the constructor, not its first argument.
/// Only a single identifier literal is compared, never a concatenation.
pub fn literal(
    rows: &[&str],
    (line, column): (u32, u32),
    name: &str,
    idle: bool,
) -> Result<(Span, CallbackKind)> {
    let mut row = line.checked_sub(1).ok_or("CORE_LINE")? as usize;
    let text = rows.get(row).ok_or("CORE_ROW")?;
    let col = column.checked_sub(1).ok_or("CORE_COLUMN")? as usize;
    let (i, _) = text.char_indices().nth(col).ok_or("CORE_OFFSET")?;
    let mut rest = &text[i..];
    let n = rest
        .find(|c: char| c != '_' && !c.is_alphanumeric())
        .ok_or("DISPATCH")?;
    let k = key(&rest[..n]);
    if !(if idle {
        matches!(&*k, "подключитьобработчикожидания" | "attachidlehandler")
    } else {
        matches!(
            &*k,
            "описаниеоповещения" | "notifydescription" | "notificationdescription"
        )
    }) {
        return Err("DISPATCH_KIND");
    }
    rest = &rest[n..];
    for token in ['(', '"'] {
        while rest.trim_start().is_empty() {
            row += 1;
            rest = rows.get(row).ok_or("DISPATCH_ROW")?;
        }
        rest = rest
            .trim_start()
            .strip_prefix(token)
            .ok_or("DISPATCH_ARGUMENT")?;
    }
    let (word, end) = rest.split_once('"').ok_or("DISPATCH_LITERAL")?;
    if word.is_empty() || key(word).as_ref() != name || !end.trim_start().starts_with(',') {
        return Err("DISPATCH_LITERAL");
    }
    let kind = if idle {
        CallbackKind::Idle
    } else {
        let mut receiver = end
            .trim_start()
            .strip_prefix(',')
            .ok_or("DISPATCH_RECEIVER")?
            .trim_start();
        let mut next = row;
        while receiver.is_empty() {
            next += 1;
            receiver = rows.get(next).ok_or("DISPATCH_RECEIVER")?.trim_start();
        }
        let length = receiver
            .find(|c: char| c != '_' && !c.is_alphanumeric())
            .unwrap_or(receiver.len());
        match &*key(&receiver[..length]) {
            "этаформа" | "thisform" => CallbackKind::ThisForm,
            "этотобъект" | "thisobject" => CallbackKind::ThisObject,
            _ => return Err("DISPATCH_RECEIVER"),
        }
    };
    let source = rows[row];
    let start = source[..source.len() - rest.len() - 1]
        .encode_utf16()
        .count() as u32;
    Ok((
        Span {
            line: row as u32,
            start,
            end: start + word.encode_utf16().count() as u32 + 2,
        },
        kind,
    ))
}

pub fn table(input: &Value, rows: &[&str]) -> Result<Symbols> {
    fn visit(items: &Value, rows: &[&str], table: &mut Symbols, depth: usize) -> Result<()> {
        if depth > 32 {
            return Err("SYMBOL_DEPTH");
        }
        for node in items.as_array().ok_or("SYMBOLS")? {
            let kind = offset(&node["kind"])?;
            if kind == 6 || kind == 12 {
                let name = node["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("SYMBOL_NAME")?;
                let point = span(&node["selectionRange"], rows, name)?;
                table.entry(key(name).to_string()).or_default().push(point);
            }
            if !node["children"].is_null() {
                visit(&node["children"], rows, table, depth + 1)?;
            }
        }
        Ok(())
    }
    let mut items = BTreeMap::new();
    visit(input, rows, &mut items, 0)?;
    for values in items.values_mut() {
        values.sort_unstable();
    }
    Ok(items)
}
pub fn locations(
    value: &Value,
    uri: &str,
    rows: &[&str],
    name: &str,
    references: bool,
) -> Result<Vec<Span>> {
    let mut out = Vec::new();
    for item in value.as_array().ok_or("LOCATIONS")? {
        if item["uri"] != uri {
            return Err("FOREIGN_LOCATION");
        }
        let range = &item["range"];
        let exact = span(range, rows, name);
        out.push(if references && exact == Err("NAME") {
            span(range, rows, &format!("\"{name}\""))?
        } else {
            exact?
        });
    }
    out.sort_unstable();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn positions_preserve_bom_cr_and_non_bmp_text() {
        let rows = lines("\u{feff}X\r\nY\rZ\n🍁 Вызов();");
        assert_eq!(rows, ["X", "Y", "Z", "🍁 Вызов();"]);
        let good = json!({"start":{"line":3,"character":3},"end":{"line":3,"character":8}});
        assert_eq!(
            span(&good, &rows, "Вызов").unwrap(),
            local(&rows, (4, 3), "вызов").unwrap()
        );
        assert_eq!(span(&good, &rows, "Другой"), Err("NAME"));
        let mut broken = good.clone();
        broken["start"]["character"] = json!(1);
        assert_eq!(span(&broken, &rows, "Вызов"), Err("SURROGATE"));
        broken["end"]["line"] = json!(4);
        assert_eq!(span(&broken, &rows, "Вызов"), Err("RANGE"));
        assert!(locations(
            &json!([{"uri":"file:///Y","range":good}]),
            "file:///X",
            &rows,
            "Вызов",
            false
        )
        .is_err());
    }
    #[test]
    fn callback_range_includes_the_quotes_but_never_a_partial_literal() {
        let source = lines("🙂 Новый ОписаниеОповещения (\r\n \"Вызов\", ЭтотОбъект);");
        let (pos, kind) = literal(&source, (1, 9), "вызов", false).unwrap();
        assert_eq!(kind, CallbackKind::ThisObject);
        let multiline = lines("NotifyDescription(\"Run\",\n \r\n ThisForm)");
        assert_eq!(
            literal(&multiline, (1, 1), "run", false).unwrap().1,
            CallbackKind::ThisForm
        );
        assert!(literal(
            &lines("NotifyDescription(\"Run\",Elsewhere)"),
            (1, 1),
            "run",
            false
        )
        .is_err());
        assert_eq!(
            pos,
            Span {
                line: 1,
                start: 1,
                end: 8
            }
        );
        let location = json!([{"uri":"file:///X","range":{"start":{"line":1,"character":1},"end":{"line":1,"character":8}}}]);
        assert_eq!(
            locations(&location, "file:///X", &source, "вызов", true).unwrap(),
            vec![pos]
        );
        assert!(locations(&location, "file:///X", &source, "вызов", false).is_err());
        assert!(literal(&source, (1, 9), "вызов", true).is_err());
        assert!(literal(
            &lines("AttachIdleHandler(\"A\"+suffix,1)"),
            (1, 1),
            "a",
            true
        )
        .is_err());
    }
    #[test]
    fn a_group_is_not_a_method_and_ambiguities_survive() {
        let item = json!({"kind":6,"name":"A","selectionRange":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}});
        let group = json!([{"kind":2,"name":"A","children":[item,item]}]);
        let names = table(&group, &["A()"]).unwrap();
        assert_eq!(names["a"].len(), 2);
        assert!(table(&Value::Null, &[]).is_err());
    }
}
