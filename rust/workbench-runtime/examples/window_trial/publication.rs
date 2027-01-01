//! A passive extension-host timeline. The provider's internal return time and
//! the end of shell layout restoration are not observable through this API.
use super::visible;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SIGNALS: [&str; 9] = [
    "active", "visible", "focus", "tabs", "groups", "opened", "closed", "edit", "input",
];
const LIMIT: usize = 60;

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Model {
    None,
    File,
    RentgenView,
    Other,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Event {
    us: u64,
    kind: String,
    model: Option<Model>,
    active: Option<Model>,
    dirty: Option<bool>,
    visible: Option<u16>,
    view_visible: Option<bool>,
    tabs: Option<u16>,
    tab: Option<Model>,
    focused: Option<bool>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SourceEvents {
    opened: Option<u8>,
    active: Option<u8>,
    visible: Option<u8>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    schema: u8,
    subscriptions: BTreeMap<String, bool>,
    truncated: bool,
    events: Vec<Event>,
    source_events: Option<SourceEvents>,
}

// Require the independent editor callbacks, not just the expiry of the
// witness timer or a final snapshot after recovery.
fn late_edit(trace: &Trace, activated: u64) -> Option<()> {
    let mut sources = trace
        .events
        .iter()
        .filter(|e| e.kind == "opened" && e.model == Some(Model::RentgenView));
    let opened = sources.next()?.us;
    let first = opened + 1_100_000;
    let index = trace
        .events
        .iter()
        .position(|e| e.kind == "edit" && e.model == Some(Model::File))?;
    let edit = &trace.events[index];
    let active = trace.events[..index]
        .iter()
        .find(|e| e.kind == "active" && e.active == Some(Model::File))?;
    if trace.truncated
        || sources.next().is_some()
        || ["focus", "visible", "tabs", "groups"]
            .iter()
            .any(|&k| !trace.subscriptions[k])
        || !(first < active.us
            && edit.us < opened + visible::EDIT_DEADLINE_US
            && edit.us < activated)
        || active.dirty != Some(false)
        || trace.events[index..]
            .iter()
            .any(|e| e.active != Some(Model::File) || e.dirty != Some(true))
        || trace.events.iter().any(|e| {
            e.focused != Some(true)
                || e.view_visible != Some(false)
                || e.active == Some(Model::RentgenView)
                || e.tab == Some(Model::RentgenView)
                || (e.us <= first
                    && (e.active != Some(Model::None)
                        || e.visible != Some(0)
                        || e.tabs != Some(0)
                        || e.tab != Some(Model::None)))
        })
    {
        return None;
    }
    Some(())
}

// Missing optional APIs and unobserved callbacks are explicit. Never infer an
// open time from the first snapshot of an already active or visible document.
pub(super) fn project(phase: &str, host: &Value, diagnostic: bool) -> Option<Value> {
    let raw = host.get("editor_publication")?;
    if host["phase"] != phase || !(2..=LIMIT + 4).contains(&raw["events"].as_array()?.len()) {
        return None;
    }
    let trace: Trace = serde_json::from_value(raw.clone()).ok()?;
    let clean = serde_json::to_value(&trace).ok()?;
    // Require explicit nulls too. Serde otherwise treats absent Option keys as None.
    if &clean != raw
        || trace.schema != 1
        || trace.subscriptions.len() != SIGNALS.len()
        || SIGNALS
            .iter()
            .any(|key| !trace.subscriptions.contains_key(*key))
        || trace.events.first()?.kind != "entry"
        || !trace.events.iter().map(|event| event.us).is_sorted()
        || trace.events.last()?.us > 155_000_000
    {
        return None;
    }
    let mut markers = Vec::new();
    let mut activated = None;
    let mut count = 0;
    for event in &trace.events {
        let kind = event.kind.as_str();
        if event.model == Some(Model::None)
            || (event.model.is_some() && !matches!(kind, "opened" | "closed" | "edit" | "input"))
            || (event.active == Some(Model::None) && event.dirty.is_some())
            || (event.visible.is_none() && event.view_visible.is_some())
            || (event.visible == Some(0) && event.view_visible != Some(false))
        {
            return None;
        }
        match trace.subscriptions.get(kind) {
            Some(true) => count += 1,
            Some(false) => return None,
            None => {
                // compare.cjs times these calls on the same monotonic clock.
                // Companion's own activation may have started before the probe.
                if kind == "activated" {
                    if event.us - trace.events.first()?.us < host["activate_us"].as_u64()? {
                        return None;
                    }
                    activated = Some(event.us);
                } else if kind == "ready" {
                    if event.us != host["probe_ready_us"].as_u64()?
                        || (visible::interrupted(phase)
                            && event.us - activated? < host["reload_us"].as_u64()?)
                    {
                        return None;
                    }
                }
                markers.push(kind);
            }
        }
    }
    if count > LIMIT || (trace.truncated && count != LIMIT) {
        return None;
    }
    let terminal = trace.events.last()?;
    let end = terminal.kind.as_str();
    if end == "failed" {
        if !diagnostic
            || !matches!(
                markers.as_slice(),
                ["entry", "failed"]
                    | ["entry", "activated", "failed"]
                    | ["entry", "activated", "ready", "failed"]
            )
        {
            return None;
        }
    } else {
        let expected = if visible::interrupted(phase) {
            "recovered"
        } else {
            "verified"
        };
        if end != expected || markers != ["entry", "activated", "ready", expected] {
            return None;
        }
    }
    if end == "verified" {
        if terminal.us - host["probe_ready_us"].as_u64()? < host["recheck_us"].as_u64()?
            || !matches!(terminal.active, None | Some(Model::RentgenView))
            || terminal.dirty == Some(true)
        {
            return None;
        }
        let source = trace.source_events.as_ref()?;
        // Indices identify callbacks for the specific rechecked model. Event
        // order across different APIs is an observation, never an assumption.
        for (name, index) in [
            ("opened", source.opened),
            ("active", source.active),
            ("visible", source.visible),
        ] {
            if let Some(i) = index {
                let event = trace.events.get(usize::from(i))?;
                if event.kind != name
                    || !match name {
                        "opened" => event.model == Some(Model::RentgenView),
                        "active" => event.active == Some(Model::RentgenView),
                        _ => event.view_visible == Some(true),
                    }
                {
                    return None;
                }
            }
        }
    } else if trace.source_events.is_some() {
        return None;
    }
    // The interrupted trial confirms the dirty file after explicit reload.
    // Missing observations cannot contradict the independent witness.
    if end == "recovered"
        && (!matches!(terminal.active, None | Some(Model::File))
            || terminal.dirty == Some(false)
            || terminal.focused == Some(false)
            || terminal.view_visible == Some(true))
    {
        return None;
    }
    if !diagnostic && phase == visible::LATE_EDIT {
        late_edit(&trace, activated?)?;
    }
    Some(clean)
}

// Derive a timing diagnosis only from the bounded witness and the
// validated publication trace. The rejection itself never becomes a pass.
fn publication_edit_us(value: &Value) -> Option<u64> {
    let trace: Trace = serde_json::from_value(value.clone()).ok()?;
    let mut starts = trace
        .events
        .iter()
        .filter(|e| e.kind == "opened" && e.model == Some(Model::RentgenView));
    let start = starts.next()?.us;
    if trace.truncated || starts.next().is_some() {
        return None;
    }
    let edit = trace
        .events
        .iter()
        .find(|e| e.kind == "edit" && e.model == Some(Model::File))?;
    edit.us.checked_sub(start)
}

pub(super) fn failure(commit: &str, shell: &str, phase: &str, host: &Value) -> Value {
    let mut receipt = if phase.starts_with("visible-") {
        visible::failure(commit, phase, host)
    } else {
        json!({"schema":1,"accepted":false,"source_commit":commit,"phase":phase,
            "reason":super::reason_label(host)})
    };
    receipt["shell"] = json!(shell);
    let trace = project(phase, host, true);
    receipt["publication_status"] = json!(if trace.is_some() {
        "recorded"
    } else if host.get("editor_publication").is_some() {
        "invalid"
    } else {
        "missing"
    });
    if phase == visible::LATE_EDIT {
        let observed = trace.as_ref().and_then(publication_edit_us);
        receipt["publication_edit_us"] = json!(observed);
        receipt["edit_deadline_us"] = json!(visible::EDIT_DEADLINE_US);
        if receipt["reason"] == "unknown"
            && [observed, receipt["edited_us"].as_u64()]
                .into_iter()
                .flatten()
                .any(|delta| delta >= visible::EDIT_DEADLINE_US)
        {
            receipt["reason"] = json!("LATE_EDIT_WINDOW_EXCEEDED");
        }
    }
    receipt["editor_publication"] = trace.unwrap_or(Value::Null);
    receipt
}

#[cfg(test)]
pub(super) fn fixture(phase: &str) -> Value {
    let interrupted = visible::interrupted(phase);
    let event = |kind: &str, us: u64| {
        json!({"us":us,"kind":kind,"model":null,"active":null,"visible":null,
            "view_visible":null,"dirty":null,"tabs":null,"tab":null,"focused":null})
    };
    let mut trace = json!({
        "schema":1,"subscriptions":SIGNALS.map(|k|(k,false)).into_iter().collect::<BTreeMap<_,_>>(),
        "truncated":false,"source_events":null,
        "events":[event("entry",0),event("activated",10000),event("ready",12000),
            event(if interrupted {"recovered"} else {"verified"},12300)]
    });
    if !interrupted {
        trace["source_events"] = json!({"opened":null,"active":null,"visible":null});
    }
    trace
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHASE: &str = "nav-reopen";
    fn host() -> Value {
        json!({"phase":PHASE,"probe_ready_us":12000,"activate_us":9005,"recheck_us":143,
            "editor_publication":fixture(PHASE)})
    }

    #[test]
    fn callbacks_require_a_subscription_and_a_matching_model() {
        let mut input = host();
        assert_eq!(project(PHASE, &input, false).unwrap(), fixture(PHASE));
        let trace = &mut input["editor_publication"];
        let sample = trace["events"][0].clone();
        for (offset, kind) in ["opened", "visible", "active"].into_iter().enumerate() {
            let mut event = sample.clone();
            event["kind"] = json!(kind);
            event["us"] = json!(1000 + offset);
            match kind {
                "opened" => event["model"] = json!("rentgen-view"),
                "visible" => {
                    event["visible"] = json!(1);
                    event["view_visible"] = json!(true);
                }
                _ => event["active"] = json!("rentgen-view"),
            }
            trace["events"]
                .as_array_mut()
                .unwrap()
                .insert(offset + 1, event);
            trace["subscriptions"][kind] = json!(true);
            trace["source_events"][kind] = json!(offset + 1);
        }
        assert!(project(PHASE, &input, false).is_some());
        let mut late = input.clone();
        let reordered = &mut late["editor_publication"];
        reordered["events"].as_array_mut().unwrap().swap(1, 3);
        for i in 1..=3 {
            reordered["events"][i]["us"] = json!(1000);
        }
        reordered["source_events"] = json!({"active":1,"visible":2,"opened":3});
        assert!(project(PHASE, &late, false).is_some());
        for (key, bad) in [
            ("/subscriptions/opened", json!(false)),
            ("/source_events/active", json!(2)),
            ("/source_events/opened", json!(65)),
            ("/events/1/model", json!("file")),
            ("/events/2/view_visible", json!(false)),
            ("/events/2/visible", json!(0)),
            ("/events/3/active", json!("other")),
            ("/events/3/us", json!(998)),
            ("/events/0/us", json!(996)),
            ("/events/4/kind", json!("ready")),
            ("/events/4/us", json!(9004)),
            ("/events/5/us", json!(12001)),
            ("/events/6/us", json!(12142)),
            ("/events/6/us", json!(155_000_001)),
            ("/events/6/active", json!("file")),
            ("/events/6/dirty", json!(true)),
            ("/events/0/tabs", json!(65536)),
            ("/events/0/active", json!("file:///private")),
            ("/events/0/tab", json!("private")),
            ("/events/0/focused", json!(0)),
            ("/truncated", json!(true)),
        ] {
            let mut wrong = input.clone();
            *wrong["editor_publication"].pointer_mut(key).unwrap() = bad;
            assert!(project(PHASE, &wrong, false).is_none(), "{key}");
        }
    }

    #[test]
    fn recovery_includes_the_reload_and_keeps_the_edited_file_when_observable() {
        let phase = visible::SWITCH;
        let mut input = json!({"phase":phase,"activate_us":10000,"reload_us":2000,
            "probe_ready_us":12000,"editor_publication":fixture(phase)});
        assert!(project(phase, &input, false).is_some());
        let last = &mut input["editor_publication"]["events"][3];
        last["active"] = json!("file");
        last["dirty"] = json!(true);
        last["focused"] = json!(true);
        last["visible"] = json!(1);
        last["view_visible"] = json!(false);
        assert!(project(phase, &input, false).is_some());
        for (path, bad) in [
            ("/reload_us", json!(2001)),
            ("/editor_publication/events/3/active", json!("rentgen-view")),
            ("/editor_publication/events/3/dirty", json!(false)),
            ("/editor_publication/events/3/focused", json!(false)),
            ("/editor_publication/events/3/view_visible", json!(true)),
        ] {
            let mut wrong = input.clone();
            *wrong.pointer_mut(path).unwrap() = bad;
            assert!(project(phase, &wrong, false).is_none(), "{path}");
        }
    }

    #[test]
    fn overflow_preserves_milestones_and_cannot_widen_the_receipt() {
        let mut input = host();
        let trace = &mut input["editor_publication"];
        trace["truncated"] = json!(true);
        trace["subscriptions"]["tabs"] = json!(true);
        let mut event = trace["events"][0].clone();
        event["kind"] = json!("tabs");
        for _ in 0..LIMIT {
            trace["events"]
                .as_array_mut()
                .unwrap()
                .insert(1, event.clone());
        }
        let clean = project(PHASE, &input, false).unwrap();
        assert_eq!(clean["events"].as_array().unwrap().len(), 64);
        input["editor_publication"]["events"]
            .as_array_mut()
            .unwrap()
            .insert(1, event);
        assert!(project(PHASE, &input, false).is_none());
    }

    #[test]
    fn failure_keeps_only_a_valid_partial_trace_and_never_qualifies_as_success() {
        let mut input = host();
        input["reason"] = json!("private");
        let trace = &mut input["editor_publication"];
        trace["events"].as_array_mut().unwrap().truncate(2);
        trace["events"][1]["kind"] = json!("failed");
        trace["source_events"] = Value::Null;
        input.as_object_mut().unwrap().remove("probe_ready_us");
        let reduce = |host: &Value| failure(&"f".repeat(40), "theia", PHASE, host);
        assert!(project(PHASE, &input, false).is_none());
        let clean = reduce(&input);
        assert_eq!(clean["accepted"], false);
        assert_eq!(clean["publication_status"], "recorded");
        assert_eq!(reduce(&json!({}))["publication_status"], "missing");
        assert_eq!(clean["editor_publication"], input["editor_publication"]);
        assert!(!clean.to_string().contains("private"));
        for path in ["", "/events/0", "/subscriptions"] {
            let mut wrong = input.clone();
            wrong["editor_publication"].pointer_mut(path).unwrap()["pid"] = json!("private");
            let diagnostic = reduce(&wrong);
            assert_eq!(diagnostic["publication_status"], "invalid");
            assert!(diagnostic["editor_publication"].is_null());
            assert!(!diagnostic.to_string().contains("private"));
        }
        input["editor_publication"]["events"][0]
            .as_object_mut()
            .unwrap()
            .remove("tabs");
        assert!(reduce(&input)["editor_publication"].is_null());
    }
}
