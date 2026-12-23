//! Evidence for two or three explicit local commit IDs, two retained catalogs
//! and the currently selected Core/Git heads. No checkout, write or fetch.
//! Matching bytes do not prove that a capture was made at a particular time.
mod draft;
mod plan;
mod review;
mod tree;
use draft::{Saved, Selection};

use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict},
};
use rentgen_workbench_runtime::semantic::hash;
use review::Selected;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use tree::{oid, Inventory, Roots, MISMATCH};

const INVALID: &str = "GIT_BASE_INVALID";
const HISTORY: &str = "GIT_BASE_HISTORY_UNAVAILABLE";
const PROBE: &str = "GIT_TREE_PROBE_FAILED";
const MERGE: &str = "GIT_MERGE_BASE_MISMATCH";

fn failure(py: Python<'_>, code: &str) -> PyErr {
    let message = match code {
        INVALID => {
            "Expected full commit IDs of one format and one complete selection of snapshots or saved draft"
        }
        MERGE => "Expected exactly one best common ancestor matching the selected base",
        plan::CURSOR => "Expected a continuation of the same verified plan",
        plan::COLLISION => "The three snapshots contain ambiguous file or directory names",
        plan::LIMIT => "The union of the three snapshots exceeds the supported limits",
        review::STALE => "Expected the selected file on this page of the same verified plan",
        review::DESCRIPTOR_LIMIT => "The descriptor review exceeds the linked module or source limits",
        review::LAYER => "Cannot confirm a unique module in the selected layer of this plan",
        review::IDENTITY => "A selected module cannot be bound to unambiguous retained metadata",
        HISTORY => "Expected complete local history without grafts or alternate object directories",
        MISMATCH => "A retained source or layer does not match the specified Git tree",
        "GIT_HEAD_CHANGED" => "The selected commit is not the current local Git head",
        "HEAD_CONFLICT" => "The selected snapshot or catalog changed",
        "GIT_SNAPSHOT_CONTEXT" => "Expected the registered Git root",
        "OPERATION_INTERRUPTED" => "Git verification deadline exceeded",
        _ => "Git tree verification unavailable",
    };
    py.import("rentgen_core.errors")
        .and_then(|m| m.getattr("CoreError"))
        .and_then(|c| c.call1((code, message)))
        .map(PyErr::from_value)
        .unwrap_or_else(|e| e)
}

struct Probe<'py> {
    root: Bound<'py, PyAny>,
    trust: Bound<'py, PyAny>,
    git: Bound<'py, PyAny>,
    initial: Bound<'py, PyAny>,
    authorize: Bound<'py, PyAny>,
    opened: Bound<'py, PyAny>,
    deadline: Instant,
    saved: Option<Saved<'py>>,
    review: Option<review::Review>,
}

struct Verified {
    row: Value,
    roots: Roots,
    substituted: Option<[u8; 32]>,
    side: Selected,
}

impl<'py> Probe<'py> {
    fn check(&self) -> PyResult<()> {
        let py = self.root.py();
        if Instant::now() >= self.deadline {
            return Err(failure(py, "OPERATION_INTERRUPTED"));
        }
        if !self.initial.eq(self.authorize.call0()?)? {
            return Err(failure(py, "HEAD_CONFLICT"));
        }
        Ok(())
    }

    fn call(&self, args: &[&str], limit: usize) -> PyResult<Bound<'py, PyBytes>> {
        self.check()?;
        let data = self
            .git
            .call1((&self.root, args.to_vec(), limit, &self.trust))?;
        data.cast_into::<PyBytes>()
            .map_err(|_| failure(self.root.py(), PROBE))
    }

    // Keep the control in the same source tree, with the same checks and
    // response parser. No profile, environment flag or CLI option selects it.
    #[cfg(feature = "benchmark-separate-git-probes")]
    fn revisions(&self, args: &[&str]) -> PyResult<Bound<'py, PyBytes>> {
        let mut all = Vec::new();
        for field in &args[1..] {
            let raw = self.call(&["rev-parse", field], 8192)?;
            let bytes = raw.as_bytes();
            if !bytes.ends_with(b"\n")
                || bytes[..bytes.len() - 1].contains(&b'\n')
                || all.len() + bytes.len() > 8192
            {
                return Err(failure(self.root.py(), PROBE));
            }
            all.extend_from_slice(bytes);
        }
        Ok(PyBytes::new(self.root.py(), &all))
    }

    #[cfg(not(feature = "benchmark-separate-git-probes"))]
    fn revisions(&self, args: &[&str]) -> PyResult<Bound<'py, PyBytes>> {
        self.call(args, 8192)
    }

    fn history(&self, base: &str, tip: &str, current: Option<&str>) -> PyResult<[String; 3]> {
        let py = self.root.py();
        self.check()?;
        let root: PathBuf = self.root.extract()?;
        let git = root.join(".git");
        // Restrict this proof to ordinary non-shallow worktrees. The pinned
        // Core launcher also disables replacement objects and lazy fetching.
        let markers = [
            "commondir",
            "shallow",
            "info/grafts",
            "objects/info/alternates",
            "objects/info/http-alternates",
        ];
        let absent = |path: &&str| {
            fs::symlink_metadata(git.join(path))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        };
        if !fs::symlink_metadata(&git).is_ok_and(|meta| meta.is_dir())
            || !markers.iter().all(absent)
        {
            return Err(failure(py, HISTORY));
        }
        // Repeat the complete observation after closing both sessions.
        let old_commit = format!("{base}^{{commit}}");
        let old_tree = format!("{base}^{{tree}}");
        let mut args = vec![
            "rev-parse",
            "--show-toplevel",
            "--is-shallow-repository",
            "HEAD^{commit}",
            &old_commit,
            &old_tree,
            "HEAD^{tree}",
        ];
        let (commit, tree);
        if let Some(selected) = current {
            commit = format!("{selected}^{{commit}}");
            tree = format!("{selected}^{{tree}}");
            args.extend([commit.as_str(), tree.as_str()]);
        }
        let raw = self.revisions(&args)?;
        let rows = std::str::from_utf8(raw.as_bytes()).map_err(|_| failure(py, PROBE))?;
        let rows = rows.lines().collect::<Vec<_>>();
        let [top, shallow, head, first, left, right, extra @ ..] = rows.as_slice() else {
            return Err(failure(py, PROBE));
        };
        let (shallow, head, first, left, right) = (*shallow, *head, *first, *left, *right);
        let top = PathBuf::from(top);
        if !top.is_absolute()
            || top
                .canonicalize()
                .ok()
                .is_none_or(|path| Some(path) != root.canonicalize().ok())
        {
            return Err(failure(py, "GIT_SNAPSHOT_CONTEXT"));
        }
        if shallow != "false" {
            return Err(failure(py, HISTORY));
        }
        if head != tip {
            return Err(failure(py, "GIT_HEAD_CHANGED"));
        }
        if first != base || !oid(left.as_bytes(), base.len()) || !oid(right.as_bytes(), tip.len()) {
            return Err(failure(py, INVALID));
        }
        let selected = match (current, extra) {
            (Some(s), [id, tree]) => {
                if *id != s || !oid(tree.as_bytes(), base.len()) {
                    return Err(failure(py, INVALID));
                }
                // A parent common to both tips is insufficient in a criss-cross
                // history. Accept exactly one best ancestor, with no extras.
                let ancestors = self.call(&["merge-base", "--all", s, tip], 8192)?;
                if ancestors.as_bytes() != format!("{base}\n").as_bytes() {
                    return Err(failure(py, MERGE));
                }
                (*tree).to_owned()
            }
            (None, []) => {
                let kwargs = PyDict::new(py);
                kwargs.set_item("trust", &self.trust)?;
                py.import("rentgen_core.git_observer")?
                    .getattr("require_ancestor")?
                    .call((&self.root, base, tip), Some(&kwargs))?;
                String::new()
            }
            _ => return Err(failure(py, PROBE)),
        };
        self.check()?;
        Ok([left.to_owned(), right.to_owned(), selected])
    }

    fn listing(&self, tree: &str) -> PyResult<Bound<'py, PyBytes>> {
        self.call(
            &["ls-tree", "-r", "-z", "--full-tree", tree],
            64 * 1024 * 1024,
        )
    }

    fn observe(
        &self,
        project: &str,
        pin: &str,
        commit: &str,
        tree: &str,
        slot: usize,
        plan: Option<&mut plan::Inventory>,
    ) -> PyResult<Verified> {
        let py = self.root.py();
        let catalog = self.initial.get_item(slot)?;
        let snapshot = catalog.getattr("snapshot")?;
        if !same_snapshot(&snapshot, project, pin)? {
            return Err(failure(py, "HEAD_CONFLICT"));
        }
        let listing = self.listing(tree)?;
        self.check()?;
        // Only one retained image at a time, including on the POSIX copy path.
        let context = self.opened.call1((&catalog,))?;
        let session = context.call_method0("__enter__")?;
        let strict = plan.is_some() || self.saved.is_some();
        let bound = verify_files(
            &session,
            &snapshot,
            listing.as_bytes(),
            commit.len(),
            self,
            self.saved.as_ref().filter(|_| slot == 1),
            plan.map(|p| (p, slot)),
        );
        context.call_method1("__exit__", (py.None(), py.None(), py.None()))?;
        let mut verified = bound?;
        let row = &mut verified.row;
        if strict
            && (row["tree_entries_outside_snapshot"] != 0
                || row["tree_entries_outside_layers"] != 0)
        {
            return Err(failure(py, MISMATCH));
        }
        self.check()?;
        row["snapshot"] = reference(project, pin);
        row["commit"] = json!(commit);
        row["tree"] = json!(tree);
        row["object_format"] = json!(if commit.len() == 40 { "sha1" } else { "sha256" });
        row["source_digest"] = json!(catalog.getattr("source_digest")?.extract::<String>()?);
        Ok(verified)
    }
}

fn reference(project: &str, pin: &str) -> Value {
    json!({"project_id":project,"snapshot_id":pin,"manifest_hash":pin})
}

fn same_snapshot(value: &Bound<'_, PyAny>, project: &str, pin: &str) -> PyResult<bool> {
    Ok(!value.is_none()
        && value.getattr("project_id")?.eq(project)?
        && value.getattr("snapshot_id")?.eq(pin)?
        && value.getattr("manifest_hash")?.eq(pin)?)
}

fn verify_files<'py>(
    session: &Bound<'py, PyAny>,
    pin: &Bound<'py, PyAny>,
    listing: &[u8],
    width: usize,
    probe: &Probe<'py>,
    draft: Option<&Saved>,
    mut planning: Option<(&mut plan::Inventory, usize)>,
) -> PyResult<Verified> {
    let py = session.py();
    let err = |code| failure(py, code);
    let roots: Roots = match (&probe.review, &planning) {
        (Some(review), Some((_, slot))) => review.roots(session, *slot)?,
        (None, _) => session.call_method0("layer_roots")?.extract()?,
        _ => return Err(err(INVALID)),
    };
    let mut expected = Inventory::new(&roots).map_err(err)?;
    let rows = session.call_method0("entries")?;
    if rows.len()? > 100_000 {
        return Err(err(MISMATCH));
    }
    for item in rows.try_iter()? {
        let row = item?;
        let source = row.getattr("ref")?;
        if !source.getattr("snapshot")?.eq(pin)? {
            return Err(err(MISMATCH));
        }
        let layer: String = source.getattr("layer_id")?.extract()?;
        let relative: String = source.getattr("relative_path")?.extract()?;
        expected
            .add(
                &layer,
                &relative,
                if probe.review.is_some() { row } else { source },
            )
            .map_err(err)?;
    }
    let matched = expected.bind(listing, width).map_err(err)?;
    let files = matched.blobs.len();
    let mut blobs = matched.blobs;
    let mut side = Selected::default();
    if let Some(review) = &probe.review {
        let (plan, slot) = planning.take().ok_or_else(|| err(INVALID))?;
        side = review.read(
            review::Read {
                probe,
                session,
                listing,
                width,
                plan,
                slot,
            },
            pin,
            &roots,
            std::mem::take(&mut blobs),
        )?;
    }
    let mut substituted = None;
    for (reference, offset) in blobs {
        let oid = &listing[offset..offset + width];
        if Instant::now() >= probe.deadline {
            return Err(err("OPERATION_INTERRUPTED"));
        }
        if let Some(saved) = draft {
            if reference.eq(&saved.source)? {
                if substituted.is_some() {
                    return Err(err(MISMATCH));
                }
                substituted = Some(
                    tree::substituted(listing, offset, width, saved.bytes.as_bytes())
                        .map_err(err)?,
                );
            }
        }
        let raw = session.call_method1("read_source", (reference,))?;
        let bytes = raw.cast::<PyBytes>().map_err(|_| err(MISMATCH))?;
        if !tree::matches_blob(bytes.as_bytes(), oid) {
            return Err(err(MISMATCH));
        }
        if let Some((plan, slot)) = planning.as_mut() {
            let (path, executable) = tree::matched_path(listing, offset, width).map_err(err)?;
            plan.record(*slot, path, executable, bytes.as_bytes())
                .map_err(err)?;
        }
    }
    Ok(Verified {
        row: json!({"files":files,"git_metadata_files":matched.metadata,
        "tree_entries_outside_snapshot":matched.outside,"tree_entries_outside_layers":matched.other_roots}),
        roots,
        substituted,
        side,
    })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (project, inputs, policy, initial, authorize, opened, draft=None, *, retained=None, inspection=None))]
pub(super) fn git_base<'py>(
    project: String,
    inputs: (String, String, String, String),
    policy: (Bound<'py, PyAny>, Bound<'py, PyAny>, String),
    initial: Bound<'py, PyAny>,
    authorize: Bound<'py, PyAny>,
    opened: Bound<'py, PyAny>,
    draft: Option<Bound<'py, PyAny>>,
    retained: Option<Bound<'py, PyAny>>,
    inspection: Option<Bound<'py, PyAny>>,
) -> PyResult<String> {
    let py = initial.py();
    let (old, new, base, tip) = inputs;
    let (root, executable, digest) = policy;
    if (old == new && retained.is_none())
        || (inspection.is_some() && retained.is_none())
        || (draft.is_some() && retained.is_some())
        || base == tip
        || !oid(base.as_bytes(), base.len())
        || !oid(tip.as_bytes(), base.len())
        || hash(&old).is_err()
        || hash(&new).is_err()
        || executable.is_none()
        || hash(&digest).is_err()
    {
        return Err(failure(py, INVALID));
    }
    let head = initial.get_item(0)?;
    if !head.getattr("project_id")?.eq(&project)?
        || !same_snapshot(&head.getattr("snapshot")?, &project, &new)?
    {
        return Err(failure(py, "HEAD_CONFLICT"));
    }
    let trust = py
        .import("rentgen_core._git_policy")?
        .getattr("GitRepositoryTrust")?
        .call1((&root, executable, &digest))?;
    let git = py
        .import("rentgen_core.git_snapshot_evidence")?
        .getattr("_git")?;
    let selection = draft
        .as_ref()
        .map(|a| Selection::parse(a, &base, &tip))
        .transpose()?;
    let third = retained
        .as_ref()
        .map(|value| {
            let bad = || failure(py, INVALID);
            let (pin, commit, cursor): (String, String, Option<String>) =
                value.extract().map_err(|_| bad())?;
            if hash(&pin).is_err()
                || !oid(commit.as_bytes(), base.len())
                || commit == base
                || commit == tip
            {
                return Err(bad());
            }
            if cursor.as_ref().is_some_and(|c| c.len() > 72) {
                return Err(failure(py, plan::CURSOR));
            }
            Ok((pin, commit, cursor))
        })
        .transpose()?;
    let current = selection
        .as_ref()
        .map(|s| s.commit.as_str())
        .or_else(|| third.as_ref().map(|s| s.1.as_str()));
    let mut inventory = third.as_ref().map(|_| plan::Inventory::default());
    let deadline = Instant::now() + Duration::from_secs(150);
    let saved = selection
        .as_ref()
        .map(|s| s.load(&project, &old))
        .transpose()?;
    let review = inspection
        .as_ref()
        .map(|args| review::Review::parse(&initial, args))
        .transpose()?;
    let probe = Probe {
        root,
        trust,
        git,
        initial,
        authorize,
        opened,
        deadline,
        saved,
        review,
    };
    let trees = probe.history(&base, &tip, current)?;
    let left = probe.observe(&project, &old, &base, &trees[0], 1, inventory.as_mut())?;
    let right = probe.observe(&project, &new, &tip, &trees[1], 2, inventory.as_mut())?;
    if left.roots != right.roots {
        return Err(failure(py, MISMATCH));
    }
    let mut body = json!({"schema":1,"scope":"retained-git-base-v1","project_id":project,
        "git_sha256":digest,"merge_base":base,"base":left.row,"upstream":right.row,
        "head":{"project_id":project,"revision":head.getattr("revision")?.extract::<u64>()?,
            "source_revision":head.getattr("source_revision")?.extract::<u64>()?,"snapshot":reference(&project,&new)},
        "git_ancestry_verified":true,"capture_origin_verified":false,"vendor_verified":false,
        "full_tree_verified":false,"write_allowed":false,"live_verified":false});
    if let Some(selected) = &selection {
        let expected = left.substituted.ok_or_else(|| failure(py, MISMATCH))?;
        let actual: [u8; 32] = Sha256::digest(probe.listing(&trees[2])?.as_bytes()).into();
        if expected != actual {
            return Err(failure(py, MISMATCH));
        }
        probe.check()?;
        let mut current = selected.load(&project, &old)?.pin;
        if probe
            .saved
            .as_ref()
            .is_none_or(|saved| saved.pin != current)
        {
            return Err(failure(py, MISMATCH));
        }
        current["commit"] = json!(selected.commit);
        current["tree"] = json!(trees[2]);
        current["files"] = left.row["files"].clone();
        current["object_format"] = left.row["object_format"].clone();
        body["schema"] = json!(2);
        body["scope"] = json!("retained-git-merge-base-v2");
        body["tracked_files_verified"] = json!(true);
        body["current"] = current;
    }
    let mut selected_side = Selected::default();
    let mut pages = vec![];
    if let (Some((pin, commit, cursor)), Some(mut plan)) = (&third, inventory) {
        let local = probe.observe(&project, pin, commit, &trees[2], 3, Some(&mut plan))?;
        if local.roots != left.roots {
            return Err(failure(py, MISMATCH));
        }
        body["schema"] = json!(3);
        body["scope"] = json!("retained-git-plan-v3");
        body["tracked_files_verified"] = json!(true);
        body["current"] = local.row;
        selected_side = local.side;
        let related = probe
            .review
            .as_ref()
            .map(|r| r.related([&selected_side, &right.side]))
            .unwrap_or_default();
        let (primary, extra) = plan
            .page_with_moves(&body, cursor.as_deref(), &related)
            .map_err(|code| failure(py, code))?;
        body["plan"] = primary;
        pages = extra;
    }
    if probe.history(&base, &tip, current)? != trees {
        return Err(failure(py, "GIT_HEAD_CHANGED"));
    }
    body["evidence_id"] = json!(format!("{:x}", Sha256::digest(body.to_string().as_bytes())));
    let mut result = json!({});
    if let Some(review) = &probe.review {
        result["module_review"] =
            review.complete(py, &body, [left.side, selected_side, right.side], &pages)?;
    }
    result["git_base"] = body;
    probe.check()?;
    Ok(result.to_string())
}
