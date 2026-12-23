//! Read-only module identity review for one row of a freshly checked Git page.
//! A path match alone never establishes object, vendor or platform provenance.
use super::{check_paths, digest, hash, File, Report, Tree, INVALID};
use crate::{module_identity::Binding, revision::snapshot_input_id};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
mod description;
mod relocation;
#[cfg(not(target_arch = "wasm32"))]
pub use description::observe_described;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub path: String,
    pub plan_id: String,
    #[serde(default, deserialize_with = "super::super::present")]
    pub follow_moves: Option<bool>,
    #[serde(default, deserialize_with = "super::super::present")]
    pub descriptor: Option<bool>,
    #[serde(default, deserialize_with = "super::super::present")]
    pub current_layer: Option<String>,
    #[serde(default, deserialize_with = "super::super::present")]
    pub upstream_layer: Option<String>,
}

fn layer_id(layer: &str) -> bool {
    layer.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && layer.len() <= 64
        && layer
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}
impl Choice {
    pub fn destinations(&self) -> impl Iterator<Item = &str> {
        [
            self.current_layer.as_deref(),
            self.upstream_layer.as_deref(),
        ]
        .into_iter()
        .flatten()
    }
    pub fn cross_layer(&self) -> bool {
        self.current_layer.is_some() || self.upstream_layer.is_some()
    }
    pub fn valid(&self) -> bool {
        if self.cross_layer()
            && (self.follow_moves != Some(true) || !self.destinations().all(layer_id))
        {
            return false;
        }
        (match (self.descriptor, self.follow_moves) {
            (Some(true), None) => self.path.ends_with(".xml") || self.path.ends_with(".mdo"),
            (None, None | Some(true)) => self.path.ends_with(".bsl"),
            _ => false,
        }) && hash(&self.plan_id)
            && self.path.len() <= 4096
            && check_paths(std::iter::once(self.path.as_str())).is_ok()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    pub layer_root: String,
    pub layer_kind: String,
    pub module_input_id: String,
    pub identity: Binding,
}

impl Side {
    pub fn repository_path(&self) -> Option<String> {
        self.relative_path(&self.identity.path)
    }
    fn relative_path(&self, path: &str) -> Option<String> {
        let (_, relative) = path.split_once('/')?;
        Some(if self.layer_root == "." {
            relative.to_owned()
        } else {
            format!("{}/{relative}", self.layer_root)
        })
    }

    fn matches(&self, project: &str, path: &str, tree: &Tree, file: &File) -> bool {
        self.matches_input(project, path, tree) && self.identity.sha256 == file.sha256
    }
    fn matches_input(&self, project: &str, path: &str, tree: &Tree) -> bool {
        let b = &self.identity;
        let Some((layer, _)) = b.path.split_once('/') else {
            return false;
        };
        layer_id(layer)
            && matches!(self.layer_kind.as_str(), "base" | "extension")
            && self.repository_path().as_deref() == Some(path)
            && b.valid()
            && b.project_id == project
            && tree.snapshot.matches(project, &b.snapshot)
            && snapshot_input_id(b).is_ok_and(|id| id == self.module_input_id)
    }
    fn detail(&self, label: &str, show_path: bool) -> Result<String, &'static str> {
        let binding = &self.identity;
        let layer = binding.path.split_once('/').ok_or(INVALID)?.0;
        let object =
            |o: &crate::module_identity::Object| format!("{}.{} · {}", o.kind, o.name, o.uuid);
        let mut row = format!(
            "{label} · {layer} · {}\n{}",
            binding.source_format,
            object(&binding.object)
        );
        if show_path {
            row.push_str(&format!(
                "\nПуть · {}",
                self.repository_path().ok_or(INVALID)?
            ));
        }
        if let Some(owner) = &binding.owner {
            row.push_str(&format!("\nВладелец · {}", object(owner)));
        }
        Ok(row)
    }

    fn layer(&self) -> (&str, &str, &str) {
        (
            &self.layer_root,
            &self.layer_kind,
            self.identity.path.split_once('/').unwrap().0,
        )
    }
    fn format(&self) -> (&str, &str) {
        (&self.identity.source_format, &self.identity.encoding)
    }
}

fn compare(
    path: &str,
    sides: &[Option<Side>; 3],
    paths: Option<&[Option<String>; 3]>,
) -> Result<Value, &'static str> {
    let moved = paths.is_some_and(|rows| rows.iter().flatten().any(|value| value != path));
    let mut present = sides.iter().flatten();
    let first = present.next().ok_or(INVALID)?;
    let same_layer = present.clone().all(|s| s.layer() == first.layer());
    let same_format = present.clone().all(|s| s.format() == first.format());
    let same_owner = present.clone().all(|s| {
        s.identity.owner.as_ref().map(|o| (&o.kind, &o.uuid))
            == first.identity.owner.as_ref().map(|o| (&o.kind, &o.uuid))
    });
    let same_object = present.clone().all(|s| {
        s.identity.object.kind == first.identity.object.kind
            && s.identity.object.uuid == first.identity.object.uuid
    });
    let same_descriptors = present.all(|s| {
        s.identity.object.sha256 == first.identity.object.sha256
            && s.identity.owner.as_ref().map(|o| &o.sha256)
                == first.identity.owner.as_ref().map(|o| &o.sha256)
    });
    let complete = sides.iter().all(Option::is_some);
    let state = if !complete {
        "presence_changed"
    } else if !same_layer {
        "layer_changed"
    } else if !same_format {
        "format_changed"
    } else if !same_owner {
        "owner_changed"
    } else if !same_object {
        "object_changed"
    } else if matches!(paths, Some([Some(base), Some(current), Some(upstream)])
        if base != current && base != upstream && current != upstream)
    {
        "path_conflict"
    } else if moved {
        "path_changed"
    } else {
        "same_identity"
    };

    Ok(json!({"path":path,"state":state,
        "base":sides[0],"current":sides[1],"upstream":sides[2],
        "layers_match":complete && same_layer,"formats_match":complete && same_format,
        "owners_match":complete && same_owner,"objects_match":complete && same_object,
        "descriptors_match":complete && same_descriptors}))
}

fn summarize(
    report: &Report,
    choice: &Choice,
    sides: &[Option<Side>; 3],
    pages: &[Value],
) -> Result<Value, &'static str> {
    if !choice.valid() || choice.descriptor.is_some() || report.plan.plan_id != choice.plan_id {
        return Err(INVALID);
    }
    let row = report
        .plan
        .items
        .iter()
        .find(|item| item.path == choice.path)
        .ok_or(INVALID)?;
    let paths = if choice.follow_moves == Some(true) {
        Some(relocation::verify(report, choice, sides, pages)?)
    } else {
        if !pages.is_empty() {
            return Err(INVALID);
        }
        for ((side, stamp), tree) in
            sides
                .iter()
                .zip(row.sides())
                .zip([&report.base, &report.current, &report.upstream])
        {
            match (side, stamp) {
                (Some(s), Some(f)) if s.matches(&report.project_id, &choice.path, tree, f) => {}
                (None, None) => {}
                _ => return Err(INVALID),
            }
        }
        None
    };
    let mut review = compare(&choice.path, sides, paths.as_ref())?;
    review["schema"] = json!(1);
    review["scope"] = json!("git-module-review-v1");
    review["action"] = json!(row.action);
    review["plan_id"] = json!(choice.plan_id);
    review["evidence_id"] = json!(report.evidence_id);
    for flag in ["vendor_verified", "write_allowed", "live_verified"] {
        review[flag] = json!(false);
    }
    if let Some([base, current, upstream]) = paths {
        review["schema"] = json!(2);
        review["scope"] = json!("git-module-review-v2");
        review["locations"] = json!({"base":base,"current":current,"upstream":upstream});
        review["move_pages"] = json!(pages);
        if choice.cross_layer() {
            review["schema"] = json!(3);
            review["scope"] = json!("git-module-review-v3");
            review["target_layers"] =
                json!({"current":choice.current_layer,"upstream":choice.upstream_layer});
            if matches!([&base,&current,&upstream],[Some(a),Some(b),Some(c)] if a!=b && a!=c && b!=c)
            {
                review["state"] = json!("layer_conflict");
            }
        }
    }
    review["review_id"] = json!(digest(&review));
    Ok(review)
}

/// A new request does not modify the file inventory or its v3 identifier.
#[cfg(not(target_arch = "wasm32"))]
pub fn observe(
    body: &Value,
    choice: &Choice,
    sides: [Option<Side>; 3],
) -> Result<Value, &'static str> {
    let report = Report::deserialize(body).map_err(|_| INVALID)?;
    summarize(&report, choice, &sides, &[])
}

#[cfg(not(target_arch = "wasm32"))]
pub fn observe_pages(
    body: &Value,
    choice: &Choice,
    sides: [Option<Side>; 3],
    pages: &[Value],
) -> Result<Value, &'static str> {
    let report = Report::deserialize(body).map_err(|_| INVALID)?;
    summarize(&report, choice, &sides, pages)
}

pub(super) fn confirm(
    report: &Report,
    choice: &Choice,
    raw: Value,
) -> Result<(Value, Value), &'static str> {
    if choice.descriptor == Some(true) {
        return description::confirm(report, choice, raw);
    }
    let parse = |name: &str| {
        Option::<Side>::deserialize(raw.get(name).ok_or(INVALID)?).map_err(|_| INVALID)
    };
    let sides = [parse("base")?, parse("current")?, parse("upstream")?];
    let pages = if choice.follow_moves == Some(true) {
        raw["move_pages"].as_array().ok_or(INVALID)?.as_slice()
    } else {
        &[]
    };
    let expected = summarize(report, choice, &sides, pages)?;
    if expected != raw {
        return Err(INVALID);
    }
    let display = describe(&expected, &sides)?;
    Ok((expected, display))
}

/// Only render a recomputed review. The host never guesses a side from a label.
fn describe(raw: &Value, sides: &[Option<Side>; 3]) -> Result<Value, &'static str> {
    let message = match raw["state"].as_str().ok_or(INVALID)? {
        "same_identity" if raw["descriptors_match"] == true => {
            "Идентификаторы и описания совпадают"
        }
        "same_identity" => "Идентификаторы совпадают, описания изменились",
        "path_conflict" => "Обе стороны перенесли модуль в разные места",
        "path_changed" => "Путь модуля изменился. Идентификаторы совпадают",
        "owner_changed" => "Владелец формы изменился",
        "object_changed" => "У версий по этому пути разные объекты",
        "format_changed" => "Форматы исходников различаются",
        "layer_changed" if raw["schema"] == 3 => {
            "В другом слое найден модуль с теми же UUID и ролью"
        }
        "layer_conflict" => "Стороны выбрали разные пути при смене слоя",
        "layer_changed" => "Слои проекта различаются",
        "presence_changed" if raw["schema"] != 1 => "Не во всех версиях удалось подтвердить модуль",
        "presence_changed" => "В одной или нескольких версиях файла нет",
        _ => return Err(INVALID),
    };
    let mut lines = vec![raw["path"].as_str().ok_or(INVALID)?.to_owned()];
    for (label, side) in ["Общий предок", "Своя версия", "Входящая версия"]
        .into_iter()
        .zip(sides)
    {
        let Some(side) = side else {
            let reason = if raw["schema"] != 1 {
                "модуль не подтверждён"
            } else {
                "нет файла"
            };
            lines.push(format!("{label} · {reason}"));
            continue;
        };
        lines.push(side.detail(label, raw["schema"] != 1)?);
    }
    lines.push("Только чтение. Версия поставщика не подтверждена.".to_owned());
    Ok(json!({"message":message,"detail":lines.join("\n\n")}))
}
