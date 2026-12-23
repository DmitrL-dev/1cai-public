//! Verify the descriptor stamp separately from the input of each linked module.
//! Unchanged BSL is intentionally absent from the changed file page.
use super::*;
use crate::module_identity::MAX_LINKED_MODULES;
use std::collections::BTreeMap;

fn project(
    report: &Report,
    choice: &Choice,
    groups: [Vec<Side>; 3],
) -> Result<Value, &'static str> {
    if !choice.valid() || choice.descriptor != Some(true) || report.plan.plan_id != choice.plan_id {
        return Err(INVALID);
    }
    let row = report
        .plan
        .items
        .iter()
        .find(|r| r.path == choice.path)
        .ok_or(INVALID)?;
    let mut paths: BTreeMap<String, [Option<Side>; 3]> = BTreeMap::new();
    let trees = [&report.base, &report.current, &report.upstream];
    for (index, group) in groups.into_iter().enumerate() {
        if group.len() > MAX_LINKED_MODULES {
            return Err(INVALID);
        }
        for side in group {
            let stamp = row.sides()[index].as_ref().ok_or(INVALID)?;
            let path = side.repository_path().ok_or(INVALID)?;
            let b = &side.identity;
            if !side.matches_input(&report.project_id, &path, trees[index])
                || !std::iter::once(&b.object).chain(&b.owner).any(|object| {
                    side.relative_path(&object.path).as_ref() == Some(&choice.path)
                        && object.sha256 == stamp.sha256
                })
            {
                return Err(INVALID);
            }
            if let Some(module) = report.plan.items.iter().find(|item| item.path == path) {
                if !module.sides()[index]
                    .as_ref()
                    .is_some_and(|file| file.sha256 == b.sha256)
                {
                    return Err(INVALID);
                }
            }
            let group = paths.entry(path).or_default();
            if group[index].replace(side).is_some() {
                return Err(INVALID);
            }
        }
    }
    if paths.is_empty() || paths.len() > MAX_LINKED_MODULES {
        return Err(INVALID);
    }
    check_paths(paths.keys().map(String::as_str))?;
    let mut modules = vec![];
    for (path, sides) in paths {
        let mut link = compare(&path, &sides, None)?;
        link["same_bsl"] = json!(
            matches!(&sides,[Some(a),Some(b),Some(c)] if a.identity.sha256==b.identity.sha256 && a.identity.sha256==c.identity.sha256)
        );
        modules.push(link);
    }
    let mut result = json!({"schema":1,"scope":"git-descriptor-review-v1","path":choice.path,"action":row.action,
        "plan_id":choice.plan_id,"evidence_id":report.evidence_id,"modules":modules,
        "vendor_verified":false,"write_allowed":false,"live_verified":false});
    result["review_id"] = json!(digest(&result));
    Ok(result)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn observe_described(
    body: &Value,
    choice: &Choice,
    groups: [Vec<Side>; 3],
) -> Result<Value, &'static str> {
    let report = Report::deserialize(body).map_err(|_| INVALID)?;
    project(&report, choice, groups)
}

pub(super) fn confirm(
    report: &Report,
    choice: &Choice,
    raw: Value,
) -> Result<(Value, Value), &'static str> {
    let links = raw["modules"].as_array().ok_or(INVALID)?;
    if links.len() > MAX_LINKED_MODULES {
        return Err(INVALID);
    }
    let mut groups: [Vec<Side>; 3] = Default::default();
    let mut summaries = Vec::with_capacity(links.len());
    for link in links {
        let mut lines = Vec::with_capacity(3);
        let labels = [
            ("base", "Общий предок"),
            ("current", "Своя версия"),
            ("upstream", "Входящая версия"),
        ];
        for ((name, label), group) in labels.into_iter().zip(&mut groups) {
            if let Some(side) =
                Option::<Side>::deserialize(link.get(name).ok_or(INVALID)?).map_err(|_| INVALID)?
            {
                lines.push(side.detail(label, false)?);
                group.push(side);
            } else {
                lines.push(format!("{label} · связь не подтверждена"));
            }
        }
        summaries.push(lines.join("\n\n"));
    }
    let expected = project(report, choice, groups)?;
    if raw != expected {
        return Err(INVALID);
    }
    let mut items = vec![];
    let mut unchanged = 0;
    for (link, summary) in links.iter().zip(summaries) {
        let state = match link["state"].as_str().ok_or(INVALID)? {
            "same_identity" => "те же идентификаторы",
            "owner_changed" => "сменился владелец формы",
            "object_changed" => "сменился объект",
            "format_changed" => "изменился формат",
            "layer_changed" => "изменился слой",
            "presence_changed" => "связь подтверждена не во всех версиях",
            _ => return Err(INVALID),
        };
        let bytes = if link["same_bsl"] == true {
            unchanged += 1;
            " · BSL совпадает"
        } else if link["state"] == "presence_changed" {
            ""
        } else {
            " · BSL различается"
        };
        let path = link["path"].as_str().ok_or(INVALID)?;
        let description = format!("{state}{bytes}");
        let body=format!("{}\n{path}\n{description}\n\n{summary}\n\nТолько чтение. Версия поставщика не подтверждена.",choice.path);
        items
            .push(json!({"label":path.replace("$(","\\$("),"description":description,"body":body}));
    }
    let mut view = json!({"message":format!("Связанных модулей {}. С одинаковым BSL во всех версиях {unchanged}",links.len())});
    if items.len() == 1 {
        view["detail"] = items.pop().ok_or(INVALID)?["body"].take();
    } else {
        view["detail"] = json!(choice.path);
        view["modules"] = Value::Array(items);
    }
    Ok((expected, view))
}
