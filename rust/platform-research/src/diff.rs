//! Bounded projection of the pinned Zword diff listing, never a runtime trace.
use super::{Error, Selected};
use serde::{Deserialize, Serialize};

pub const PROFILE: &str = "9c1c018516588125ae42fa8869b19bb490ae880b";
pub const MAX_REPLY: usize = 65536;

#[derive(Deserialize, Serialize, Copy, Clone, Debug, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Changed,
    Identical,
}

impl View {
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

// Keep only the pinned engine's documented cause keys. Free text from an
// engine reply must never enter the public report.
fn cause_codes(reasons: &[String]) -> Result<Vec<String>, Error> {
    let mut codes = Vec::new();
    for reason in reasons {
        let (code, detail) = reason.split_once(':').ok_or(Error::Schema)?;
        if detail.trim().is_empty()
            || !matches!(
                code,
                "old_function_index_partial"
                    | "new_function_index_partial"
                    | "old_unreadable_functions"
                    | "new_unreadable_functions"
                    | "old_truncated_functions"
                    | "new_truncated_functions"
                    | "old_skipped_functions"
                    | "new_skipped_functions"
                    | "work_bound_reached"
            )
            || codes.iter().any(|v: &String| v == code)
        {
            return Err(Error::Schema);
        }
        codes.push(code.to_owned());
    }
    Ok(codes)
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
    if page.diff_id.len() != 64
        || !page
            .diff_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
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
        || page.total > 2
    {
        return Err(Error::Page);
    }
    let mut inferred = Vec::new();
    for pair in page.rows {
        if pair.class != view
            || pair.basis != "name"
            || pair.old.name != pair.new.name
            || !matches!(
                pair.old.name.as_str(),
                "rentgen_delivery_days" | "rentgen_delivery_fee"
            )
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

    fn parse(page: &Value) -> Result<Comparison, Error> {
        let selected = |c: &str| Selected {
            sha256: c.repeat(64),
            manifest_sha256: "a".repeat(64),
            bytes: 64,
        };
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
