//! Restart-safe reconciliation for Companion analysis, test and compile runs.
//! The host authenticates the selected draft and verifies the report first.
//! A local marker never attests process death, execution or success.
use crate::revision::{compile_save, hash, uuid};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const INVALID: &str = "RUN_RECOVERY_INVALID";
const MISMATCH: &str = "RUN_RECOVERY_MISMATCH";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Bsl,
    Tests,
    Platform,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Incomplete,
    Completed,
    Failed,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    BindCompile {
        id: String,
    },
    Stop {
        kind: Kind,
        id: String,
        dispatched: bool,
        cancel_requested: bool,
    },
    Read {
        kind: Kind,
        id: String,
        marker: Option<String>,
        status: Status,
        request: Option<CoreRequest>,
    },
}

#[derive(Deserialize)]
struct CoreRequest {
    run_id: String,
    project_id: String,
    input: Value,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stop {
    schema: u8,
    kind: Kind,
    id: String,
    request_sha256: String,
    dispatched: bool,
    cancel_requested: bool,
    checksum: String,
}

impl Stop {
    fn encode(
        kind: Kind,
        id: String,
        request: &[u8],
        dispatched: bool,
        cancel_requested: bool,
    ) -> Result<String> {
        if !dispatched && !cancel_requested {
            return Err(INVALID);
        }
        let request_sha256 = format!("{:x}", Sha256::digest(request));
        let mut h = Sha256::new();
        h.update(b"rentgen-run-interruption-v1\0");
        h.update(
            serde_json::to_vec(&(kind, &id, &request_sha256, dispatched, cancel_requested))
                .map_err(|_| INVALID)?,
        );
        serde_json::to_string(&Self {
            schema: 1,
            kind,
            id,
            request_sha256,
            dispatched,
            cancel_requested,
            checksum: format!("{:x}", h.finalize()),
        })
        .map_err(|_| INVALID)
    }
}

fn validate_intent(kind: Kind, id: &str, value: &Value) -> Result<Option<Value>> {
    let receipt = &value["receipt"];
    if !uuid(id)
        || value["id"] != id
        || !receipt["project_id"].as_str().is_some_and(uuid)
        || !receipt["draft_id"].as_str().is_some_and(uuid)
        || !receipt["revision"]
            .as_u64()
            .is_some_and(|r| (1..=9_007_199_254_740_991).contains(&r))
        || !receipt["proposal_content_id"].as_str().is_some_and(hash)
        || receipt["source_ref"]["snapshot"]["project_id"] != receipt["project_id"]
        || !receipt["source_ref"]["raw_sha256"]
            .as_str()
            .is_some_and(hash)
        || !value["created_at"].is_string()
    {
        return Err(INVALID);
    }
    let ok = match kind {
        Kind::Bsl => {
            value.get("profile").is_none()
                && value.get("platform").is_none()
                && value.get("platformHash").is_none()
        }
        Kind::Tests => {
            value["profile"]["profile_id"].as_str().is_some_and(hash)
                && value.get("platform").is_none()
                && value.get("platformHash").is_none()
        }
        Kind::Platform => {
            value["platformHash"].as_str().is_some_and(hash)
                && value["platform"].as_str().is_some_and(|s| !s.is_empty())
                && value.get("profile").is_none()
        }
    };
    if !ok {
        return Err(INVALID);
    }
    match value.get("bind_save") {
        None => Ok(None),
        Some(Value::Bool(true)) if kind == Kind::Platform => compile_save::saved_draft(
            id,
            receipt["project_id"].as_str().ok_or(INVALID)?,
            value["platformHash"].as_str().ok_or(INVALID)?,
            receipt,
        )
        .map(Some)
        .ok_or(INVALID),
        _ => Err(INVALID),
    }
}

fn validate_backend(
    kind: Kind,
    intent: &Value,
    request: &CoreRequest,
    save: Option<&Value>,
) -> Result<()> {
    let saved = &intent["receipt"];
    let input = &request.input;
    if request.run_id != intent["id"]
        || request.project_id != saved["project_id"]
        || input["source_ref"] != saved["source_ref"]
        || input["proposal_content_id"] != saved["proposal_content_id"]
    {
        return Err(MISMATCH);
    }
    let matches = match kind {
        Kind::Bsl => false,
        Kind::Tests => input["profile_id"] == intent["profile"]["profile_id"],
        Kind::Platform => {
            let bound = if let Some(pin) = save {
                input["profile"] == compile_save::PROFILE && &input["saved_draft"] == pin
            } else {
                input["profile"] == "native-compile-v1" && input.get("saved_draft").is_none()
            };
            bound
                && input["platform_executable"] == intent["platform"]
                && input["platform_executable_sha256"] == intent["platformHash"]
        }
    };
    if matches {
        Ok(())
    } else {
        Err(MISMATCH)
    }
}

/// The exact request bytes are a separate frame. Recovery is a read-only
/// decision, never a request to start, resume, delete or replay work.
pub fn process(command: &[u8], payload: &[u8]) -> Result<Value> {
    if command.len() > 32768 || payload.len() > 65536 {
        return Err(INVALID);
    }
    let cmd: Command = serde_json::from_slice(command).map_err(|_| INVALID)?;
    let intent: Value = serde_json::from_slice(payload).map_err(|_| INVALID)?;
    match cmd {
        Command::BindCompile { id } => {
            let saved = validate_intent(Kind::Platform, &id, &intent)?.ok_or(INVALID)?;
            Ok(json!({"saved_draft":saved}))
        }
        Command::Stop {
            kind,
            id,
            dispatched,
            cancel_requested,
        } => {
            validate_intent(kind, &id, &intent)?;
            Ok(json!({"marker":Stop::encode(kind,id,payload,dispatched,cancel_requested)?}))
        }
        Command::Read {
            kind,
            id,
            marker,
            status,
            request,
        } => {
            let save = validate_intent(kind, &id, &intent)?;
            let stop = if let Some(raw) = marker {
                if raw.len() > 1024 {
                    return Err(INVALID);
                }
                let m: Stop = serde_json::from_str(&raw).map_err(|_| INVALID)?;
                if Stop::encode(kind, id, payload, m.dispatched, m.cancel_requested)? != raw {
                    return Err(MISMATCH);
                }
                Some(m)
            } else {
                None
            };
            if let Some(r) = &request {
                validate_backend(kind, &intent, r, save.as_ref())?;
            } else if kind != Kind::Bsl && status != Status::Incomplete {
                return Err(MISMATCH);
            }
            let before = stop.as_ref().is_some_and(|m| !m.dispatched);
            if before && (request.is_some() || status != Status::Incomplete) {
                return Err(MISMATCH);
            }
            let state = match status {
                Status::Incomplete if before => "canceled",
                Status::Incomplete => "outcome_unknown",
                Status::Completed => "completed",
                Status::Failed if kind == Kind::Bsl => return Err(MISMATCH),
                Status::Failed => "failed",
            };
            Ok(json!({"recovery":{
                "schema":1,"state":state,"cancel_requested":stop.as_ref().map(|s|s.cancel_requested),
                "dispatch_attempted":if request.is_some() || status!=Status::Incomplete {Some(true)} else {stop.as_ref().map(|s|s.dispatched)},
                "automatic_retry":false,"evidence":"local_unattested"
            }}))
        }
    }
}
