//! Bounded editor descriptors, with no buffer contents or executable paths.
//! The checksum detects damaged records. Only Core can authorize a reopen.
use crate::revision::{hash, uuid, Snapshot, Source};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const INVALID: &str = "WORKBENCH_STATE_INVALID";
const CONFLICT: &str = "WORKBENCH_STATE_CONFLICT";
const MAX_STATE: usize = 16 * 1024;
const MAX_RECORD: usize = MAX_STATE + 512;
type Result<T> = std::result::Result<T, &'static str>;

fn valid_filter(query: &str) -> bool {
    query.len() <= 1024 && query.chars().count() <= 256 && !query.chars().any(char::is_control)
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct SourceChoice {
    snapshot: Snapshot,
    query: String,
    source: Source,
}

impl SourceChoice {
    fn valid(&self) -> bool {
        valid_filter(&self.query) && self.source.belongs_to(&self.snapshot)
    }
}

/// A restored descriptor may address the source even when it is outside
/// the first catalog page. Only Core can verify access and return the text.
/// No source bytes or tokens are retained by the decision.
pub fn initial_source(bytes: &[u8]) -> Result<bool> {
    if bytes.len() > MAX_STATE {
        return Err(INVALID);
    }
    let choice: SourceChoice = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    Ok(choice.valid())
}

/// An explicit reload of the same choice can use an exact source read
/// instead of first requesting a throwaway catalog page. This never
/// authorizes disclosure or reuse of an unverified editor model.
pub fn repeat_source(bytes: &[u8]) -> Result<bool> {
    if bytes.len() > MAX_STATE * 2 {
        return Err(INVALID);
    }
    let [open, saved]: [SourceChoice; 2] = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    Ok(open == saved && open.valid())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DisplayedSource {
    snapshot: Snapshot,
    requested: Source,
    displayed: Source,
    opened_version: u64,
    current_version: u64,
}

/// Only decides if a live read-only view can stand in for a new one.
/// The host must re-read the exact source from Core and recheck the live
/// document's identity after the asynchronous authorization boundary.
pub fn reuse_source(bytes: &[u8]) -> Result<bool> {
    if bytes.len() > MAX_STATE * 2 {
        return Err(INVALID);
    }
    let view: DisplayedSource = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    // An older host may support a wider set of paths. Keep the regular
    // authorized opening path for anything outside this narrower subset.
    Ok(view.requested.belongs_to(&view.snapshot)
        && view.displayed == view.requested
        && (1..=9_007_199_254_740_991).contains(&view.opened_version)
        && view.opened_version == view.current_version)
}

const FIRST_LAYOUT_MS: u16 = 1100;
const QUIET_MS: u16 = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InitialRead {
    initial: bool,
    theia: bool,
    read_us: u64,
    focused_before: bool,
    focused_after: bool,
    // A quiet interval before the first editor exists is not evidence
    // that the shell has restored its tabs. Older hosts get no credit.
    #[serde(default)]
    visible_editor: bool,
    changed: bool,
    interrupted: bool,
}

/// Credit only the observed portion of the first authorized read. Never
/// consume the last quiet interval, even if Core took longer than the layout.
/// This does not grant permission to display or activate an editor.
pub fn layout_overlap(bytes: &[u8]) -> Result<u16> {
    if bytes.len() > 256 {
        return Err(INVALID);
    }
    let read: InitialRead = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if !read.initial || !read.theia || !(1..=9_007_199_254_740_991).contains(&read.read_us) {
        return Err(INVALID);
    }
    if !read.visible_editor
        || !read.focused_before
        || !read.focused_after
        || read.changed
        || read.interrupted
    {
        return Ok(0);
    }
    let cap = u64::from(FIRST_LAYOUT_MS - QUIET_MS);
    Ok((read.read_us / 1000).min(cap) as u16)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    initial: bool,
    theia: bool,
    round: u8,
    changed: bool,
    focused: bool,
    interrupted: bool,
    #[serde(default)]
    empty: bool,
}

/// In Theia 1.78.1 the plugin host may run before layout restoration.
/// Allow its first widget notification (bounded in Theia by a 1000 ms
/// timer), then require a quiet interval. This only gates the first show.
/// Any observed user input cancels it. A timeout never establishes focus.
pub fn before_show(bytes: &[u8]) -> Result<u16> {
    let mut frame = layout(bytes)?;
    // Theia can publish its first editor just after the startup delay.
    // Observe one more interval when nothing has surfaced yet. Any real
    // layout change during that interval still resets the quiet period.
    if frame.round == 1 && frame.empty {
        frame.changed = true;
    }
    next_frame(frame)
}

fn layout(bytes: &[u8]) -> Result<Layout> {
    if bytes.len() > 256 {
        return Err(INVALID);
    }
    let frame: Layout = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if !frame.initial || !frame.theia || frame.round > 8 {
        return Err(INVALID);
    }
    Ok(frame)
}

/// The saved revision was reauthorized independently. A background window,
/// user interaction or an unsettled layout must not open a late comparison
/// over a new editor. None leaves the selection available for explicit open.
/// Some(0) permits one passive diff and never a request for focus.
pub fn before_draft(bytes: &[u8]) -> Result<Option<u16>> {
    let frame = layout(bytes)?;
    if !frame.focused || frame.interrupted || (frame.round == 8 && frame.changed) {
        return Ok(None);
    }
    next_frame(frame).map(Some)
}

fn next_frame(frame: Layout) -> Result<u16> {
    match frame.round {
        _ if frame.interrupted => Err("WORKBENCH_FOCUS_ELSEWHERE"),
        0 => Ok(FIRST_LAYOUT_MS),
        _ if !frame.changed && frame.focused => Ok(0),
        8 => Err("WORKBENCH_FOCUS_UNAVAILABLE"),
        _ => Ok(QUIET_MS),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Editor {
    None,
    Other,
    Replaced,
    Target,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Focus {
    initial: bool,
    focused: bool,
    selected: bool,
    interrupted: bool,
    requested: bool,
    active: Editor,
    visible: Editor,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingActivation {
    focus: Focus,
    acknowledged: bool,
    prior_unchanged: bool,
    activity: bool,
}

/// The shell returned the selected model, yet the API still reports the
/// previous clean editor. Permit one more passive observation only. This
/// can neither request focus nor confirm that the editor was restored.
pub fn wait_for_focus(bytes: &[u8]) -> Result<bool> {
    if bytes.len() > 512 {
        return Err(INVALID);
    }
    let observation: PendingActivation = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let f = observation.focus;
    Ok(f.initial
        && !f.requested
        && f.focused
        && f.selected
        && f.interrupted
        && matches!(f.active, Editor::Other)
        && matches!(f.visible, Editor::Target)
        && observation.acknowledged
        && observation.prior_unchanged
        && !observation.activity)
}

/// Called after waiting for the active editor event and rereading the model.
/// The adapter must retain the original live handle and verify trust, a clean
/// editor and unchanged context both before and after any focus request.
/// This decision cannot confirm a restore. Only the actual active model can.
pub fn restore_focus(bytes: &[u8]) -> Result<&'static str> {
    if bytes.len() > 512 {
        return Err(INVALID);
    }
    let f: Focus = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    Ok(match (f.active, f.visible) {
        (Editor::Replaced, _) | (_, Editor::Replaced) => "WORKBENCH_MODEL_CHANGED",
        (Editor::Other, _) => "WORKBENCH_FOCUS_ELSEWHERE",
        (Editor::Target, _) => return Err(INVALID),
        (_, Editor::None | Editor::Other) => "WORKBENCH_NOT_VISIBLE",
        _ if f.requested => "WORKBENCH_FOCUS_UNCONFIRMED",
        _ if !f.initial || !f.focused || !f.selected || f.interrupted => {
            "WORKBENCH_FOCUS_UNAVAILABLE"
        }
        (Editor::None, Editor::Target) => "activate",
    })
}

/// A refusal for a stronger permission (editing, analysis or administration)
/// alone does not establish that a reader lost access. Reopening still
/// requires a new request to Core, including after permissions are restored.
pub fn read_refused(command: &str, code: &str) -> bool {
    matches!(code, "PROJECT_FORBIDDEN" | "PROJECT_ACCESS_UNAVAILABLE")
        && matches!(
            command,
            "project-head"
                | "source-list"
                | "source-read"
                | "source-batch"
                | "module-source"
                | "semantic-query"
                | "metadata-summary"
                | "metadata-object"
                | "metadata-search"
                | "draft-list"
                | "draft-history"
                | "draft-get"
                | "draft-receipt"
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    workspace: String,
    expected: Option<String>,
    // Decimal strings preserve the host's entire file ID and nanoseconds.
    stat: Option<[String; 4]>,
}

/// Bind a window to the last record it actually observed, including absence.
/// A replacement with identical bytes is still a new generation. Rename on
/// the same volume preserves the file ID and mtime, but can change ctime.
/// Capture a damaged record too, so an explicit reset can compare it again.
pub fn version(header: &[u8], payload: &[u8]) -> Result<Value> {
    if header.len() > 512 || payload.len() > MAX_RECORD {
        return Err(INVALID);
    }
    let observation: Observation = serde_json::from_slice(header).map_err(|_| INVALID)?;
    if !hash(&observation.workspace) || observation.expected.as_deref().is_some_and(|v| !hash(v)) {
        return Err(INVALID);
    }
    let mut h = Sha256::new();
    h.update(b"rentgen-navigation-generation-v1\0");
    h.update(observation.workspace.as_bytes());
    if let Some([dev, ino, modified, size]) = observation.stat {
        let size = size.parse::<u64>().map_err(|_| INVALID)?;
        if size <= MAX_RECORD as u64 && size != payload.len() as u64
            || size > MAX_RECORD as u64 && !payload.is_empty()
        {
            return Err(INVALID);
        }
        for id in [dev, ino] {
            h.update(id.parse::<u64>().map_err(|_| INVALID)?.to_le_bytes());
        }
        h.update(modified.parse::<i128>().map_err(|_| INVALID)?.to_le_bytes());
        h.update(size.to_le_bytes());
        h.update(payload);
    } else if !payload.is_empty() {
        return Err(INVALID);
    }
    let version = format!("{:x}", h.finalize());
    if observation.expected.is_some_and(|v| v != version) {
        return Err(CONFLICT);
    }
    Ok(json!({"version":version}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    op: Action,
    workspace: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Save,
    Clear,
    Load,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema: u8,
    profile_hash: String,
    snapshot: Option<Snapshot>,
    query: String,
    selection: Option<Selection>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Selection {
    Source {
        #[serde(rename = "ref")]
        source: Source,
    },
    Draft {
        draft_id: String,
        revision: u64,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u8,
    workspace: String,
    state: Option<State>,
    checksum: String,
}

impl State {
    fn valid(&self) -> bool {
        self.schema == 1
            && hash(&self.profile_hash)
            && valid_filter(&self.query)
            && self.snapshot.as_ref().is_none_or(Snapshot::valid)
            && match (&self.snapshot, &self.selection) {
                (_, None) => true,
                (None, Some(_)) => false,
                (Some(s), Some(Selection::Source { source })) => source.belongs_to(s),
                (Some(_), Some(Selection::Draft { draft_id, revision })) => {
                    uuid(draft_id) && (1..=9_007_199_254_740_991).contains(revision)
                }
            }
    }
}

impl Record {
    fn encode(workspace: String, state: Option<State>) -> Result<String> {
        let bytes = serde_json::to_vec(&state).map_err(|_| INVALID)?;
        if bytes.len() > MAX_STATE || state.as_ref().is_some_and(|s| !s.valid()) {
            return Err(INVALID);
        }
        let mut h = Sha256::new();
        h.update(b"rentgen-workbench-v1\0");
        h.update(workspace.as_bytes());
        h.update(bytes);
        serde_json::to_string(&Self {
            schema: 1,
            workspace,
            state,
            checksum: format!("{:x}", h.finalize()),
        })
        .map_err(|_| INVALID)
    }
}

/// A durable clear writes a tombstone, so an old host memento cannot
/// silently reintroduce a selection after an explicit reset.
pub fn process(command: &[u8], payload: &[u8]) -> Result<Value> {
    if command.len() > 128 || payload.len() > MAX_RECORD {
        return Err(INVALID);
    }
    let c: Command = serde_json::from_slice(command).map_err(|_| INVALID)?;
    if !hash(&c.workspace) {
        return Err(INVALID);
    }
    match c.op {
        Action::Load => {
            let r: Record = serde_json::from_slice(payload).map_err(|_| INVALID)?;
            if r.schema != 1 || c.workspace != r.workspace {
                return Err(INVALID);
            }
            let state = json!(r.state);
            // Compare the complete wire format. Whitespace, missing nulls,
            // duplicate or extra fields and a different digest cannot pass.
            if Record::encode(c.workspace, r.state)?.as_bytes() != payload {
                return Err(INVALID);
            }
            Ok(json!({"state":state}))
        }
        Action::Save if payload.len() <= MAX_STATE => {
            let s: State = serde_json::from_slice(payload).map_err(|_| INVALID)?;
            Ok(json!({"record": Record::encode(c.workspace, Some(s))?}))
        }
        Action::Clear if payload.is_empty() => {
            Ok(json!({"record":Record::encode(c.workspace,None)?}))
        }
        _ => Err(INVALID),
    }
}
