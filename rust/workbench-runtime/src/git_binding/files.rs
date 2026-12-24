//! Shared per-file classification and verification for Core and the editor.
use super::{digest, hash, uuid, Head, Request, Tree, INVALID};
use crate::path_key;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
pub mod module;

pub const COLLISION: &str = "GIT_PLAN_PATH_COLLISION";
pub const PAGE: usize = 128;
pub const PATHS: usize = 100_000;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Unchanged,
    SameChange,
    KeepCurrent,
    TakeUpstream,
    Conflict,
}

impl Action {
    pub const ALL: [Self; 5] = [
        Self::Unchanged,
        Self::SameChange,
        Self::KeepCurrent,
        Self::TakeUpstream,
        Self::Conflict,
    ];

    pub fn decide<T: PartialEq>([base, current, upstream]: &[T; 3]) -> Self {
        if current == upstream {
            if current == base {
                Self::Unchanged
            } else {
                Self::SameChange
            }
        } else if upstream == base {
            Self::KeepCurrent
        } else if current == base {
            Self::TakeUpstream
        } else {
            Self::Conflict
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::SameChange => "same_change",
            Self::KeepCurrent => "keep_current",
            Self::TakeUpstream => "take_upstream",
            Self::Conflict => "conflict",
        }
    }
}

// Sort folded paths with a trailing slash. Every directory subtree is
// contiguous, even next to names like "A.txt". A file/directory clash or
// alternate spelling at any depth must appear at a boundary of neighbors.
pub fn check_paths<'a>(paths: impl Iterator<Item = &'a str>) -> Result<(), &'static str> {
    let mut keys = Vec::new();
    for path in paths {
        if path.chars().any(char::is_control)
            || path.contains(['<', '>', '"', '|', '?', '*'])
            || path.split('/').any(|s| s.ends_with(['.', ' ']))
        {
            return Err(COLLISION);
        }
        let k = path_key(&format!("root/{path}")).map_err(|_| COLLISION)?;
        if k.as_ref() == "root/.git" || k.starts_with("root/.git/") {
            return Err(COLLISION);
        }
        keys.push((format!("{k}/"), path));
    }
    keys.sort_unstable();
    for pair in keys.windows(2) {
        let (a, left) = &pair[0];
        let (b, right) = &pair[1];
        if b.starts_with(a) {
            return Err(COLLISION);
        }
        let shared = a
            .split('/')
            .skip(1)
            .zip(b.split('/').skip(1))
            .take_while(|(x, y)| x == y)
            .count();
        if !left
            .split('/')
            .take(shared)
            .eq(right.split('/').take(shared))
        {
            return Err(COLLISION);
        }
    }
    Ok(())
}

/// Bind the whole inventory and every changed page to the same pinned context.
/// This checksum detects mixed pages. It does not authenticate a Git vendor.
pub fn identifier(evidence: &Value, inventory: &str, totals: &Value, hashes: &[String]) -> String {
    digest(&json!({"context":evidence,"inventory_id":inventory,"counts":totals,"pages":hashes}))
}

pub fn page_hash(rows: &[Value]) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(rows).expect("JSON values"))
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRequest {
    selection: Request,
    current_snapshot: String,
    current_commit: String,
    #[serde(default, deserialize_with = "super::present")]
    cursor: Option<String>,
    #[serde(default, deserialize_with = "super::present")]
    module: Option<module::Choice>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspected {
    git_base: Report,
    module_review: Value,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Report {
    schema: u8,
    scope: String,
    project_id: String,
    git_sha256: String,
    merge_base: String,
    head: Head,
    base: Tree,
    current: Tree,
    upstream: Tree,
    tracked_files_verified: bool,
    git_ancestry_verified: bool,
    capture_origin_verified: bool,
    vendor_verified: bool,
    full_tree_verified: bool,
    live_verified: bool,
    write_allowed: bool,
    plan: Page,
    evidence_id: String,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct File {
    sha256: String,
    size_bytes: u64,
    mode: String,
}

// A missing side is an explicit null. A missing field is a truncated row.
fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Item {
    path: String,
    action: Action,
    #[serde(deserialize_with = "nullable")]
    base: Option<File>,
    #[serde(deserialize_with = "nullable")]
    current: Option<File>,
    #[serde(deserialize_with = "nullable")]
    upstream: Option<File>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Counts {
    unchanged: usize,
    same_change: usize,
    keep_current: usize,
    take_upstream: usize,
    conflict: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Page {
    plan_id: String,
    inventory_id: String,
    page_hashes: Vec<String>,
    total_paths: usize,
    changed_paths: usize,
    status: String,
    counts: Counts,
    offset: usize,
    #[serde(deserialize_with = "nullable")]
    next_cursor: Option<String>,
    items: Vec<Item>,
}

impl Report {
    fn matches(&self, request: &FileRequest) -> bool {
        let r = &request.selection;
        let commits = [&r.base_commit, &request.current_commit, &r.tip_commit];
        self.schema == 3
            && self.scope == "retained-git-plan-v3"
            && r.draft_commit.is_none()
            && r.plan_id.is_none()
            && uuid(&r.project_id)
            && r.project_id == self.project_id
            && hash(&r.git_sha256)
            && r.git_sha256 == self.git_sha256
            && hash(&r.base_snapshot)
            && hash(&r.snapshot)
            && hash(&request.current_snapshot)
            && self.head == r.head
            && self.head.matches(&r.project_id, &r.snapshot)
            && self.merge_base == r.base_commit
            && commits[0] != commits[1]
            && commits[0] != commits[2]
            && commits[1] != commits[2]
            && self.git_ancestry_verified
            && self.tracked_files_verified
            && !self.vendor_verified
            && !self.capture_origin_verified
            && !self.full_tree_verified
            && !self.live_verified
            && !self.write_allowed
            && self.base.matches(r, &r.base_snapshot, &r.base_commit)
            && self
                .current
                .matches(r, &request.current_snapshot, &request.current_commit)
            && self.upstream.matches(r, &r.snapshot, &r.tip_commit)
            && self.base.covered()
            && self.upstream.covered()
            && self.current.covered()
    }
}

impl Item {
    fn sides(&self) -> [&Option<File>; 3] {
        [&self.base, &self.current, &self.upstream]
    }
    fn valid(&self) -> bool {
        self.action != Action::Unchanged
            && self.action == Action::decide(&self.sides())
            && self.sides().into_iter().flatten().all(|s| {
                hash(&s.sha256)
                    && s.size_bytes <= 9_007_199_254_740_991
                    && matches!(s.mode.as_str(), "100644" | "100755")
            })
    }
    fn display(&self) -> Value {
        let describe = |side: &Option<File>| match side {
            None => "нет файла".to_string(),
            Some(f) => format!("{} · {} Б · {}", &f.sha256[..12], f.size_bytes, f.mode),
        };
        let label = match self.action {
            Action::Conflict => "Конфликт",
            Action::SameChange => "Одинаковое изменение",
            Action::KeepCurrent => "Сохранить своё",
            Action::TakeUpstream => "Принять входящее",
            Action::Unchanged => "Без изменений",
        };
        json!({"label":self.path.replace("$(","\\$("),"description":label,
        "detail":format!("Предок {}   Своя версия {}   Входящая {}",describe(&self.base),describe(&self.current),describe(&self.upstream))})
    }
}

impl Page {
    fn valid(&self, cursor: Option<&str>, files: [usize; 3], context: &Value) -> bool {
        let n = &self.counts;
        let totals = [
            n.unchanged,
            n.same_change,
            n.keep_current,
            n.take_upstream,
            n.conflict,
        ];
        if !hash(&self.plan_id)
            || !hash(&self.inventory_id)
            || !(1..=PATHS).contains(&self.total_paths)
            || self.changed_paths > self.total_paths
            || totals.iter().any(|&v| v > self.total_paths)
            || totals.iter().sum::<usize>() != self.total_paths
            || self.changed_paths != self.total_paths - n.unchanged
            || self.status != if n.conflict > 0 { "conflict" } else { "review" }
            || self.page_hashes.len() != self.changed_paths.div_ceil(PAGE)
            || !self.page_hashes.iter().all(|s| hash(s))
            || self.offset >= self.changed_paths.max(1)
            || !self.offset.is_multiple_of(PAGE)
            || self.items.len() != (self.changed_paths - self.offset).min(PAGE)
            || self.items.windows(2).any(|p| p[0].path >= p[1].path)
            || check_paths(self.items.iter().map(|row| row.path.as_str())).is_err()
        {
            return false;
        }
        let token = |at| format!("{}:{at}", self.plan_id);
        let end = self.offset + self.items.len();
        if cursor != (self.offset > 0).then(|| token(self.offset)).as_deref()
            || self.next_cursor != (end < self.changed_paths).then(|| token(end))
            || identifier(context, &self.inventory_id, &json!(n), &self.page_hashes) != self.plan_id
            || (!self.items.is_empty()
                && digest(&json!(self.items)) != self.page_hashes[self.offset / PAGE])
        {
            return false;
        }
        let mut seen = [0_usize; 5];
        let mut present = [n.unchanged; 3];
        for item in &self.items {
            if !item.valid() {
                return false;
            }
            seen[item.action as usize] += 1;
            for (i, side) in item.sides().iter().enumerate() {
                present[i] += usize::from(side.is_some());
            }
        }
        let hidden = self.changed_paths - self.items.len();
        seen.into_iter().zip(totals).all(|(v, max)| v <= max)
            && present
                .into_iter()
                .zip(files)
                .all(|(v, count)| (v..=v + hidden).contains(&count))
    }
}

/// Accept only fresh Core output from the selected host. This is a consistency
/// check, not authentication of reports supplied by third parties.
pub fn correlate(request: &[u8], observation: &[u8]) -> Result<Value, &'static str> {
    if request.len() > 8192 || observation.len() > 2 * 1024 * 1024 {
        return Err(INVALID);
    }
    let request: FileRequest = serde_json::from_slice(request).map_err(|_| INVALID)?;
    verify(&request, observation).map(|(view, _)| view)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Navigation {
    query: FileRequest,
    #[serde(default, deserialize_with = "super::present")]
    return_to: Option<Bookmark>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bookmark {
    index: usize,
    stamp: String,
}

/// Remember one checked row without keeping its path, labels or module bytes.
/// The token has no authority. A return always verifies a fresh full page
/// against the selected snapshots and HEAD before resolving the row.
pub fn navigate(request: &[u8], observation: &[u8]) -> Result<Value, &'static str> {
    if request.len() > 8192 || observation.len() > 2 * 1024 * 1024 {
        return Err(INVALID);
    }
    let Navigation { query, return_to } = serde_json::from_slice(request).map_err(|_| INVALID)?;
    if query.module.is_some() == return_to.is_some() {
        return Err(INVALID);
    }
    let (view, report) = verify(&query, observation)?;
    let page = &report.plan;
    // The verified evidence already covers the plan, page offset, raw paths,
    // order, actions and file contents. Never look up a translated label.
    let stamp = |row: usize| digest(&json!(["git-return-v1", report.evidence_id, row]));
    let mut result = if let Some(module) = query.module {
        let row = page
            .items
            .iter()
            .position(|item| item.path == module.path)
            .ok_or(INVALID)?;
        json!({"token":{"index":row,"stamp":stamp(row)}})
    } else {
        let bookmark = return_to.ok_or(INVALID)?;
        if bookmark.index >= page.items.len() || stamp(bookmark.index) != bookmark.stamp {
            return Err("GIT_PLAN_SELECTION_MISMATCH");
        }
        json!({"index":bookmark.index})
    };
    result["correlation"] = view;
    Ok(result)
}

fn verify(request: &FileRequest, observation: &[u8]) -> Result<(Value, Report), &'static str> {
    let (report, review): (Report, Option<Value>) = if request.module.is_some() {
        let inspected: Inspected = serde_json::from_slice(observation).map_err(|_| INVALID)?;
        (inspected.git_base, Some(inspected.module_review))
    } else {
        (
            serde_json::from_slice(observation).map_err(|_| INVALID)?,
            None,
        )
    };
    if !report.matches(request) {
        return Err(INVALID);
    }
    let mut context = serde_json::to_value(&report).map_err(|_| INVALID)?;
    context
        .as_object_mut()
        .ok_or(INVALID)?
        .remove("evidence_id");
    if digest(&context) != report.evidence_id {
        return Err(INVALID);
    }
    context.as_object_mut().ok_or(INVALID)?.remove("plan");
    let page = &report.plan;
    if !page.valid(
        request.cursor.as_deref(),
        [
            report.base.files,
            report.current.files,
            report.upstream.files,
        ],
        &context,
    ) {
        return Err(INVALID);
    }
    let title = format!(
        "Рентген · Изменено {} из {} · Конфликтов {} · Страница {} из {}",
        page.changed_paths,
        page.total_paths,
        page.counts.conflict,
        page.offset / PAGE + 1,
        page.page_hashes.len().max(1)
    );
    let mut view = json!({"schema":3,"scope":"git-plan-selection-v3","evidence_id":report.evidence_id,
        "plan_id":page.plan_id,"title":title,"items":page.items.iter().map(Item::display).collect::<Vec<_>>(),
        "next_cursor":page.next_cursor,"write_allowed":false,"live_verified":false});
    if let (Some(choice), Some(raw)) = (&request.module, review) {
        let (checked, display) = module::confirm(&report, choice, raw)?;
        view["module_review"] = checked;
        view["module_display"] = display;
    }
    Ok((view, report))
}
