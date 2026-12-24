//! Bounded projection of the pinned Zword diff listing, never a runtime trace.
use super::{Error, Selected};
use serde::{Deserialize, Serialize};

pub const PROFILE: &str = "9c1c018516588125ae42fa8869b19bb490ae880b";
pub const MAX_REPLY: usize = 65536;
const EXPORTS: [&str; 2] = ["rentgen_delivery_days", "rentgen_delivery_fee"];

#[derive(Deserialize, Serialize, Copy, Clone, Debug, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Changed,
    Identical,
}

impl View {
    /// The launcher and the review identity must describe the same query.
    /// The store and mount points are private to the isolated runner.
    pub fn listing_arguments(self) -> [&'static str; 10] {
        [
            "--view",
            self.argument(),
            "--name-contains",
            "rentgen_delivery_",
            "--limit",
            "2",
            "--max-input-bytes",
            "1048576",
            "--budget-ms",
            "10000",
        ]
    }

    pub fn argument(self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Identical => "identical",
        }
    }
}

#[derive(Deserialize)]
struct Side {
    binary_id: String,
}

#[derive(Deserialize)]
struct Function {
    name: String,
    #[serde(default)]
    name_inferred: bool,
    #[serde(default)]
    import_thunk: bool,
}

#[derive(Deserialize)]
struct Pair {
    old: Function,
    new: Function,
    class: View,
    basis: String,
}

#[derive(Deserialize)]
struct Page {
    status: String,
    #[serde(default)]
    partial: Vec<String>,
    diff_id: String,
    old: Side,
    new: Side,
    view: View,
    total: usize,
    offset: usize,
    next_offset: serde_json::Value,
    rows: Vec<Pair>,
}

/// Names are limited to the reviewed fixture exports. Even a complete listing
/// supplies an inferred match, never evidence of a call or a cause.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Comparison {
    pub diff_id: String,
    pub view: View,
    pub inferred: Vec<String>,
    pub partial_causes: usize,
    pub partial_codes: Vec<String>,
}

/// The same closed vocabulary drives validation and display. Never use
/// details from the analyzer as user-facing text, even for an unknown key.
pub fn limitation(code: &str) -> Option<&'static str> {
    Some(match code {
        "old_function_index_partial" => "Индекс функций старой библиотеки неполный.",
        "new_function_index_partial" => "Индекс функций новой библиотеки неполный.",
        "old_unreadable_functions" => "Часть функций старой библиотеки не удалось прочитать.",
        "new_unreadable_functions" => "Часть функций новой библиотеки не удалось прочитать.",
        "old_truncated_functions" => "В старой библиотеке есть функции, прочитанные не целиком.",
        "new_truncated_functions" => "В новой библиотеке есть функции, прочитанные не целиком.",
        "old_skipped_functions" => "При анализе старой библиотеки пропущены функции.",
        "new_skipped_functions" => "При анализе новой библиотеки пропущены функции.",
        "work_bound_reached" => "Анализ остановился по достижении лимита работы.",
        _ => return None,
    })
}

fn cause_codes(reasons: &[String]) -> Result<Vec<String>, Error> {
    let mut codes = Vec::new();
    for reason in reasons {
        let (code, detail) = reason.split_once(':').ok_or(Error::Schema)?;
        if detail.trim().is_empty()
            || limitation(code).is_none()
            || codes.iter().any(|v: &String| v == code)
        {
            return Err(Error::Schema);
        }
        codes.push(code.to_owned());
    }
    Ok(codes)
}

fn digest_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Only the two exports of the owned Delivery fixture are in scope. Bind both
/// views to one run before returning either one. The engine may still mark the
/// function indexes partial even when both fixture names are accounted for.
pub fn compare(
    profile: &str,
    old: &Selected,
    new: &Selected,
    mut fetch: impl FnMut(View) -> Result<Vec<u8>, Error>,
) -> Result<[Comparison; 2], Error> {
    if profile != PROFILE {
        return Err(Error::Schema);
    }
    for side in [old, new] {
        if !digest_id(&side.sha256) || !digest_id(&side.manifest_sha256) {
            return Err(Error::Digest);
        }
        if !(1..=super::MAX_BYTES).contains(&side.bytes) {
            return Err(Error::Limit);
        }
    }
    if old.sha256 == new.sha256 && old.bytes != new.bytes {
        return Err(Error::Binding);
    }
    let mut read = |view| listing(profile, old, new, view, &fetch(view)?);
    let changed = read(View::Changed)?;
    if old.sha256 == new.sha256 && !changed.inferred.is_empty() {
        return Err(Error::Binding);
    }
    let identical = read(View::Identical)?;
    if changed.diff_id != identical.diff_id
        || changed.partial_codes != identical.partial_codes
        || changed
            .inferred
            .iter()
            .any(|n| identical.inferred.contains(n))
    {
        return Err(Error::Binding);
    }
    if changed.inferred.len() + identical.inferred.len() != EXPORTS.len() {
        return Err(Error::Page);
    }
    Ok([changed, identical])
}

pub fn listing(
    profile: &str,
    old: &Selected,
    new: &Selected,
    view: View,
    bytes: &[u8],
) -> Result<Comparison, Error> {
    if bytes.len() > MAX_REPLY {
        return Err(Error::Limit);
    }
    if profile != PROFILE {
        return Err(Error::Schema);
    }
    let page: Page = serde_json::from_slice(bytes).map_err(|_| Error::Schema)?;
    if page.old.binary_id != old.sha256 || page.new.binary_id != new.sha256 || page.view != view {
        return Err(Error::Binding);
    }
    if !digest_id(&page.diff_id)
        || !matches!(
            (page.status.as_str(), page.partial.is_empty()),
            ("complete", true) | ("partial", false)
        )
    {
        return Err(Error::Schema);
    }
    if page.offset != 0
        || !page.next_offset.is_null()
        || page.total != page.rows.len()
        || page.total > EXPORTS.len()
    {
        return Err(Error::Page);
    }
    let mut inferred = Vec::new();
    for pair in page.rows {
        if pair.class != view
            || pair.basis != "name"
            || pair.old.name != pair.new.name
            || !EXPORTS.contains(&pair.old.name.as_str())
            || pair.old.name_inferred
            || pair.new.name_inferred
            || pair.old.import_thunk
            || pair.new.import_thunk
            || inferred.contains(&pair.old.name)
        {
            return Err(Error::Binding);
        }
        inferred.push(pair.old.name);
    }
    inferred.sort();
    Ok(Comparison {
        diff_id: page.diff_id,
        view,
        inferred,
        partial_causes: page.partial.len(),
        partial_codes: cause_codes(&page.partial)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn selected(c: &str) -> Selected {
        Selected {
            sha256: c.repeat(64),
            manifest_sha256: "a".repeat(64),
            bytes: 64,
        }
    }

    fn parse(page: &Value) -> Result<Comparison, Error> {
        listing(
            PROFILE,
            &selected("a"),
            &selected("b"),
            View::Changed,
            &serde_json::to_vec(page).unwrap(),
        )
    }

    fn example() -> Value {
        json!({
            "status":"complete", "diff_id":"d".repeat(64), "view":"changed",
            "old":{"binary_id":"a".repeat(64)}, "new":{"binary_id":"b".repeat(64)},
            "offset":0, "next_offset":null, "total":1,
            "rows":[{"class":"changed","basis":"name",
                     "old":{"name":"rentgen_delivery_days"},
                     "new":{"name":"rentgen_delivery_days"}}]
        })
    }

    #[test]
    fn two_views_must_explain_each_owned_export_once_in_the_same_comparison() {
        let mut changed = example();
        changed["status"] = json!("partial");
        changed["partial"] = json!(["new_function_index_partial: detail"]);
        let mut equal = changed.clone();
        equal["view"] = json!("identical");
        equal["rows"][0]["class"] = json!("identical");
        let overlap = equal.clone();
        for side in ["old", "new"] {
            equal["rows"][0][side]["name"] = json!(EXPORTS[1]);
        }
        let run = |second: &Value| {
            compare(PROFILE, &selected("a"), &selected("b"), |view| {
                let page = match view {
                    View::Changed => &changed,
                    View::Identical => second,
                };
                Ok(serde_json::to_vec(page).unwrap())
            })
        };
        let pages = run(&equal).unwrap();
        for (index, page) in pages.iter().enumerate() {
            assert_eq!(page.inferred, [EXPORTS[index]]);
            assert_eq!(page.partial_codes, ["new_function_index_partial"]);
        }
        assert_eq!(run(&overlap), Err(Error::Binding));
        for (key, value) in [
            ("diff_id", json!("e".repeat(64))),
            ("partial", json!(["old_function_index_partial: detail"])),
            ("old", json!({"binary_id":"b".repeat(64)})),
        ] {
            let mut wrong = equal.clone();
            wrong[key] = value;
            assert_eq!(run(&wrong), Err(Error::Binding));
        }
        equal["rows"] = json!([]);
        equal["total"] = json!(0);
        assert_eq!(run(&equal), Err(Error::Page));
    }

    #[test]
    fn invalid_pins_and_failed_first_pages_stop_before_the_next_fetch() {
        let old = selected("a");
        let mut new = selected("b");
        fn never(_: View) -> Result<Vec<u8>, Error> {
            panic!("unvalidated input reached the engine")
        }
        assert_eq!(compare("unknown", &old, &new, never), Err(Error::Schema));
        new.bytes = 0;
        assert_eq!(compare(PROFILE, &old, &new, never), Err(Error::Limit));
        new = selected("X");
        assert_eq!(compare(PROFILE, &old, &new, never), Err(Error::Digest));
        let mut changed = example();
        changed["new"]["binary_id"] = json!(old.sha256);
        let result = compare(PROFILE, &old, &old, |view| {
            assert_eq!(view, View::Changed);
            Ok(serde_json::to_vec(&changed).unwrap())
        });
        assert_eq!(result, Err(Error::Binding));
        let result = compare(PROFILE, &old, &selected("b"), |view| match view {
            View::Changed => Ok(serde_json::to_vec(&example()).unwrap()),
            View::Identical => Err(Error::Limit),
        });
        assert_eq!(result, Err(Error::Limit));
    }

    #[test]
    fn limitations_preserve_side_and_discard_engine_details() {
        let mut reasons = Vec::new();
        for (side, adjective) in [("old", "старой"), ("new", "новой")] {
            for suffix in [
                "function_index_partial",
                "unreadable_functions",
                "truncated_functions",
                "skipped_functions",
            ] {
                let key = format!("{side}_{suffix}");
                assert!(limitation(&key).unwrap().contains(adjective));
                reasons.push(format!("{key}: private details"));
            }
        }
        reasons.push("work_bound_reached: private details".into());
        let keys = cause_codes(&reasons).unwrap();
        assert_eq!(keys.len(), 9);
        let labels = keys
            .iter()
            .map(|key| limitation(key).unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(labels.len(), keys.len());
        assert!(labels.iter().all(|label| !label.contains("private")));
        assert!(limitation("new_function_index_partial: detail").is_none());
        assert!(limitation("other").is_none());
    }

    #[test]
    fn partial_analysis_remains_visible_and_page_must_be_whole() {
        let mut row = example();
        assert_eq!(parse(&row).unwrap().partial_causes, 0);
        row["status"] = json!("partial");
        assert_eq!(parse(&row), Err(Error::Schema));
        row["partial"] = json!(["unknown: anything"]);
        assert_eq!(parse(&row), Err(Error::Schema));
        row["partial"] = json!(["old_function_index_partial: untrusted detail"]);
        assert_eq!(parse(&row).unwrap().partial_causes, 1);
        assert_eq!(
            parse(&row).unwrap().partial_codes,
            ["old_function_index_partial"]
        );
        let mut repeated = row.clone();
        repeated["partial"] = json!(["new_skipped_functions: 1", "new_skipped_functions: 2"]);
        assert_eq!(parse(&repeated), Err(Error::Schema));
        for key in ["offset", "next_offset", "total"] {
            let mut bad = row.clone();
            bad[key] = json!(2);
            assert_eq!(parse(&bad), Err(Error::Page));
        }
        row.as_object_mut().unwrap().remove("next_offset");
        assert_eq!(parse(&row), Err(Error::Schema));
    }

    #[test]
    fn reject_wrong_provenance_or_unreviewed_names() {
        for (at, value) in [
            ("/old/binary_id", json!("b".repeat(64))),
            ("/new/binary_id", json!("a".repeat(64))),
            ("/view", json!("identical")),
            ("/rows/0/class", json!("identical")),
            ("/rows/0/basis", json!("structure")),
            ("/rows/0/new/name", json!("rentgen_delivery_fee")),
        ] {
            let mut bad = example();
            *bad.pointer_mut(at).unwrap() = value;
            assert_eq!(parse(&bad), Err(Error::Binding));
        }
        let mut bad = example();
        bad["rows"][0]["old"]["name_inferred"] = json!(true);
        assert_eq!(parse(&bad), Err(Error::Binding));
        let mut dup = example();
        dup["total"] = json!(2);
        dup["rows"] = json!([dup["rows"][0], dup["rows"][0]]);
        assert_eq!(parse(&dup), Err(Error::Binding));
    }

    #[test]
    fn profile_and_bounds_precede_parsing() {
        let input = Selected {
            sha256: "a".repeat(64),
            manifest_sha256: "b".repeat(64),
            bytes: 64,
        };
        let decode = |pin, raw: &[u8]| listing(pin, &input, &input, View::Changed, raw);
        assert_eq!(decode("unknown", b""), Err(Error::Schema));
        assert_eq!(decode(PROFILE, &[0; MAX_REPLY + 1]), Err(Error::Limit));
        assert_eq!(decode(PROFILE, b"{}"), Err(Error::Schema));
    }
}
