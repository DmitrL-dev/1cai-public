//! Replay recorded debugger observations against a fresh, authorized Core
//! selection. No protocol traffic and no assertion about a live process.
use super::{
    assessment, bounded, hash, id, retained::verified_module, uuid, Observations, Result,
    Selection, Verification, INVALID,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const MAX_REQUESTS: usize = 64;
const MAX_EVENTS: usize = 256;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    selection: Selection,
    verification: Verification,
    target: Target,
}

/// The process instance is unique across process restarts, unlike an OS PID.
/// A reconnect issues a new connection_id even for the same debugger session.
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Target {
    session_id: String,
    connection_id: String,
    process_instance_id: String,
}

impl Target {
    fn valid(&self) -> bool {
        let ids = [
            &self.session_id,
            &self.connection_id,
            &self.process_instance_id,
        ];
        ids.iter()
            .all(|s| uuid(s) && s.as_str() != "00000000-0000-0000-0000-000000000000")
            && ids[0] != ids[1]
            && ids[1] != ids[2]
            && ids[0] != ids[2]
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Execution {
    target: Target,
    database_id: String,
    apply_transition_id: String,
    artifact_id: String,
    build_inputs_id: String,
    module_input_id: String,
    source_sha256: String,
}

impl Execution {
    fn binding(&self) -> Result<String> {
        if !self.target.valid()
            || !bounded(&self.database_id)
            || ![
                &self.apply_transition_id,
                &self.artifact_id,
                &self.build_inputs_id,
                &self.module_input_id,
                &self.source_sha256,
            ]
            .iter()
            .all(|s| hash(s))
        {
            return Err(INVALID);
        }
        id(&json!({"schema":1,"kind":"rentgen.debug-execution","execution":self}))
    }

    fn mismatch(&self, input: &Header, obs: &Observations, status: &Value) -> Option<&'static str> {
        if self.target.session_id != input.target.session_id {
            Some("session_changed")
        } else if self.target.process_instance_id != input.target.process_instance_id {
            Some("process_changed")
        } else if self.target.connection_id != input.target.connection_id {
            Some("connection_changed")
        } else if input.selection.expected_database_id.as_ref() != Some(&self.database_id) {
            Some("database_changed")
        } else if status["module_input_id"] != self.module_input_id
            || status["saved_sha256"] != self.source_sha256
            || status["build_inputs_id"] != self.build_inputs_id
        {
            Some("revision_changed")
        } else if obs.schema != 3
            || status["receipts_match"] != true
            || status["receipt_binding"] != "matched"
            || status["build_inputs_binding"] != "matched"
        {
            Some("receipts_unconfirmed")
        } else if status["artifact_id"] != self.artifact_id
            || obs
                .applied
                .as_ref()
                .is_none_or(|a| a.transition_id != self.apply_transition_id)
        {
            Some("deployment_changed")
        } else {
            None
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    schema: u8,
    scope: String,
    execution: Execution,
    event_count: usize,
    events: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    sequence: u32,
    execution_id: String,
    event: Event,
}

/// The unique request key is its sequence number in this capture. Replies
/// may arrive out of order, but must identify an earlier request.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    Request(Position),
    Pending {
        request: u32,
    },
    Mapped {
        request: u32,
        module_input_id: String,
        source_sha256: String,
        resolved: Position,
    },
    Rejected {
        request: u32,
        reason: Rejection,
    },
    Invalidated {
        request: u32,
    },
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Rejection {
    NoExecutableCode,
    Unsupported,
    SourceUnavailable,
    AdapterRefused,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Position {
    line: u32,
    column: u32,
}

impl Position {
    fn validate(self) -> Result<()> {
        if (1..=1_048_577).contains(&self.line) && (1..=1_048_577).contains(&self.column) {
            Ok(())
        } else {
            Err(INVALID)
        }
    }
}

#[derive(Serialize)]
struct Point {
    request: u32,
    requested: Position,
    #[serde(flatten)]
    status: Status,
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Status {
    Pending,
    Bound { resolved: Position },
    Rejected { reason: Rejection },
    Stale { reason: &'static str },
}

impl Trace {
    fn replay(
        &self,
        execution_id: &str,
        mismatch: Option<&'static str>,
        text: &str,
    ) -> Result<Vec<Point>> {
        let mut rows = BTreeMap::<u32, Point>::new();
        let mut positions = Vec::new();
        for (i, entry) in self.events.iter().enumerate() {
            if entry.sequence as usize != i + 1 || !hash(&entry.execution_id) {
                return Err(INVALID);
            }
            let foreign = entry.execution_id != execution_id;
            let (request, status) = match entry.event {
                Event::Request(requested) => {
                    requested.validate()?;
                    if rows.len() >= MAX_REQUESTS || foreign {
                        return Err(INVALID);
                    }
                    if mismatch.is_none() {
                        positions.push((requested, false));
                    }
                    rows.insert(
                        entry.sequence,
                        Point {
                            request: entry.sequence,
                            requested,
                            status: Status::Pending,
                        },
                    );
                    continue;
                }
                Event::Mapped {
                    request,
                    ref module_input_id,
                    ref source_sha256,
                    resolved,
                } => {
                    resolved.validate()?;
                    if !hash(module_input_id) || !hash(source_sha256) {
                        return Err(INVALID);
                    }
                    let status = if *module_input_id != self.execution.module_input_id
                        || *source_sha256 != self.execution.source_sha256
                    {
                        Status::Stale {
                            reason: "source_mapping_changed",
                        }
                    } else {
                        if mismatch.is_none() && !foreign {
                            positions.push((resolved, true));
                        }
                        Status::Bound { resolved }
                    };
                    (request, status)
                }
                Event::Pending { request } => (request, Status::Pending),
                Event::Rejected { request, reason } => (request, Status::Rejected { reason }),
                Event::Invalidated { request } => (
                    request,
                    Status::Stale {
                        reason: "invalidated",
                    },
                ),
            };
            let row = rows.get_mut(&request).ok_or(INVALID)?;
            // A delayed response cannot revive a revoked or rejected request.
            if !matches!(row.status, Status::Stale { .. } | Status::Rejected { .. }) {
                row.status = if foreign {
                    Status::Stale {
                        reason: "execution_changed",
                    }
                } else {
                    status
                };
            }
        }
        if let Some(reason) = mismatch {
            for row in rows.values_mut() {
                row.status = Status::Stale { reason };
            }
        } else {
            check_positions(text, &mut positions)?;
        }
        Ok(rows.into_values().collect())
    }
}

/// One forward pass over displayed text, with no per-line allocation.
/// Both axes are one-based. UTF-16 columns cannot split a surrogate pair.
/// A request can name the end of a line. A mapping must name a character.
fn check_positions(text: &str, positions: &mut [(Position, bool)]) -> Result<()> {
    positions.sort_unstable();
    let mut chars = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .chars()
        .peekable();
    let mut current = Position { line: 1, column: 1 };
    for &(target, mapped) in positions.iter() {
        while current < target {
            match chars.next().ok_or(INVALID)? {
                c @ ('\r' | '\n') => {
                    if c == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    current.line += 1;
                    current.column = 1;
                }
                c => current.column += c.len_utf16() as u32,
            }
        }
        if current != target || (mapped && matches!(chars.peek(), None | Some('\r' | '\n'))) {
            return Err(INVALID);
        }
    }
    Ok(())
}

/// Raw receipt and trace frames preserve duplicate fields for strict decoding.
/// The two text frames use the same layout as verify_inputs.
pub fn compare_breakpoints(
    header: &[u8],
    observations: &[u8],
    trace: &[u8],
    payload: &[u8],
) -> Result<Value> {
    if header.len() > 32768
        || observations.len() > 65536
        || trace.len() > 65536
        || payload.len() > 2 * 1024 * 1024
    {
        return Err(INVALID);
    }
    let input: Header = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let obs: Observations = serde_json::from_slice(observations).map_err(|_| INVALID)?;
    let trace: Trace = serde_json::from_slice(trace).map_err(|_| INVALID)?;
    if !input.target.valid()
        || trace.schema != 1
        || trace.scope != "breakpoint-observations-v1"
        || trace.event_count != trace.events.len()
        || !(1..=MAX_EVENTS).contains(&trace.event_count)
    {
        return Err(INVALID);
    }
    let execution_id = trace.execution.binding()?;
    let status = assessment(&input.selection, Some(&obs))?;
    let bytes = verified_module(&input.selection, &input.verification, payload)?;
    let text = simdutf8::basic::from_utf8(bytes).map_err(|_| INVALID)?;
    let mismatch = trace.execution.mismatch(&input, &obs, &status);
    let points = trace.replay(&execution_id, mismatch, text)?;
    Ok(json!({
        "schema":1,"scope":"breakpoint-replay-v1","live_verified":false,"write_allowed":false,
        "target":input.target,"observed_target":trace.execution.target,"execution_id":execution_id,
        "saved_sha256":status["saved_sha256"],"build_inputs_id":status["build_inputs_id"],
        "module_input_id":status["module_input_id"],"artifact_id":status["artifact_id"],
        "reasons":status["reasons"],"mismatch":mismatch,"points":points
    }))
}

#[test]
fn positions_count_utf16_after_bom_without_splitting_crlf_or_surrogates() {
    let text = "\u{feff}я🤝x\r\nё\rz\n";
    let at = |line, column| Position { line, column };
    let mut valid = [
        (at(2, 1), true),
        (at(1, 4), true),
        (at(1, 2), true),
        (at(1, 5), false),
        (at(3, 1), true),
        (at(4, 1), false),
        (at(1, 1), true),
        (at(1, 2), false),
    ];
    assert!(check_positions(text, &mut valid).is_ok());
    for pos in [at(1, 3), at(1, 5), at(1, 6), at(2, 2), at(4, 1), at(5, 1)] {
        assert_eq!(check_positions(text, &mut [(pos, true)]), Err(INVALID));
    }
    assert!(check_positions("", &mut [(at(1, 1), false)]).is_ok());
    assert_eq!(check_positions("", &mut [(at(1, 1), true)]), Err(INVALID));
}
