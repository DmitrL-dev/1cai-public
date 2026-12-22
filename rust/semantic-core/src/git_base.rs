//! Evidence for an explicit pair of local commit IDs, two retained catalogs
//! and the currently selected Core/Git heads. No checkout, write or fetch.
//! Matching bytes do not prove that a capture was made at a particular time.
mod tree;

use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict},
};
use rentgen_workbench_runtime::semantic::hash;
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

fn failure(py: Python<'_>, code: &str) -> PyErr {
    let message = match code {
        INVALID => {
            "Expected two different snapshots and full commit identities of the same object format"
        }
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

    fn history(&self, base: &str, tip: &str) -> PyResult<[String; 2]> {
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
        // Resolve the repository, both commits and trees in a single Git
        // process. Repeat the complete observation after closing both sessions.
        let raw = self.revisions(&[
            "rev-parse",
            "--show-toplevel",
            "--is-shallow-repository",
            "HEAD^{commit}",
            &format!("{base}^{{commit}}"),
            &format!("{base}^{{tree}}"),
            "HEAD^{tree}",
        ])?;
        let rows = std::str::from_utf8(raw.as_bytes()).map_err(|_| failure(py, PROBE))?;
        let [top, shallow, head, first, left, right]: [&str; 6] = rows
            .lines()
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| failure(py, PROBE))?;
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
        // When base is an ancestor of tip it is their unique best common
        // ancestor, including when tip itself is a merge commit.
        let kwargs = PyDict::new(py);
        kwargs.set_item("trust", &self.trust)?;
        py.import("rentgen_core.git_observer")?
            .getattr("require_ancestor")?
            .call((&self.root, base, tip), Some(&kwargs))?;
        self.check()?;
        Ok([left.to_owned(), right.to_owned()])
    }

    fn observe(
        &self,
        project: &str,
        pin: &str,
        commit: &str,
        tree: &str,
        slot: usize,
    ) -> PyResult<(Value, Roots)> {
        let py = self.root.py();
        let catalog = self.initial.get_item(slot)?;
        let snapshot = catalog.getattr("snapshot")?;
        if !same_snapshot(&snapshot, project, pin)? {
            return Err(failure(py, "HEAD_CONFLICT"));
        }
        let listing = self.call(
            &["ls-tree", "-r", "-z", "--full-tree", tree],
            64 * 1024 * 1024,
        )?;
        self.check()?;
        // Only one retained image at a time, including on the POSIX copy path.
        let context = self.opened.call1((&catalog,))?;
        let session = context.call_method0("__enter__")?;
        let bound = verify_files(
            &session,
            &snapshot,
            listing.as_bytes(),
            commit.len(),
            self.deadline,
        );
        context.call_method1("__exit__", (py.None(), py.None(), py.None()))?;
        let (mut row, roots) = bound?;
        self.check()?;
        row["snapshot"] = reference(project, pin);
        row["commit"] = json!(commit);
        row["tree"] = json!(tree);
        row["object_format"] = json!(if commit.len() == 40 { "sha1" } else { "sha256" });
        row["source_digest"] = json!(catalog.getattr("source_digest")?.extract::<String>()?);
        Ok((row, roots))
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

fn verify_files(
    session: &Bound<'_, PyAny>,
    pin: &Bound<'_, PyAny>,
    listing: &[u8],
    width: usize,
    deadline: Instant,
) -> PyResult<(Value, Roots)> {
    let py = session.py();
    let err = |code| failure(py, code);
    let roots: Roots = session.call_method0("layer_roots")?.extract()?;
    let mut expected = Inventory::new(&roots).map_err(err)?;
    let rows = session.call_method0("entries")?;
    if rows.len()? > 100_000 {
        return Err(err(MISMATCH));
    }
    for item in rows.try_iter()? {
        let source = item?.getattr("ref")?;
        if !source.getattr("snapshot")?.eq(pin)? {
            return Err(err(MISMATCH));
        }
        let layer: String = source.getattr("layer_id")?.extract()?;
        let relative: String = source.getattr("relative_path")?.extract()?;
        expected.add(&layer, &relative, source).map_err(err)?;
    }
    let matched = expected.bind(listing, width).map_err(err)?;
    let files = matched.blobs.len();
    for (reference, oid) in matched.blobs {
        if Instant::now() >= deadline {
            return Err(err("OPERATION_INTERRUPTED"));
        }
        let raw = session.call_method1("read_source", (reference,))?;
        let bytes = raw.cast::<PyBytes>().map_err(|_| err(MISMATCH))?;
        if !tree::matches_blob(bytes.as_bytes(), oid) {
            return Err(err(MISMATCH));
        }
    }
    Ok((
        json!({"files":files,"git_metadata_files":matched.metadata,
        "tree_entries_outside_snapshot":matched.outside,"tree_entries_outside_layers":matched.other_roots}),
        roots,
    ))
}

#[pyfunction]
pub(super) fn git_base<'py>(
    py: Python<'py>,
    project: String,
    inputs: (String, String, String, String),
    policy: (Bound<'py, PyAny>, Bound<'py, PyAny>, String),
    initial: Bound<'py, PyAny>,
    authorize: Bound<'py, PyAny>,
    opened: Bound<'py, PyAny>,
) -> PyResult<String> {
    let (old, new, base, tip) = inputs;
    let (root, executable, digest) = policy;
    if old == new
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
    let probe = Probe {
        root,
        trust,
        git,
        initial,
        authorize,
        opened,
        deadline: Instant::now() + Duration::from_secs(150),
    };
    let trees = probe.history(&base, &tip)?;
    let (left, roots) = probe.observe(&project, &old, &base, &trees[0], 1)?;
    let (right, latest) = probe.observe(&project, &new, &tip, &trees[1], 2)?;
    if roots != latest {
        return Err(failure(py, MISMATCH));
    }
    if probe.history(&base, &tip)? != trees {
        return Err(failure(py, "GIT_HEAD_CHANGED"));
    }
    let mut body = json!({"schema":1,"scope":"retained-git-base-v1","project_id":project,
        "git_sha256":digest,"merge_base":base,"base":left,"upstream":right,
        "head":{"project_id":project,"revision":head.getattr("revision")?.extract::<u64>()?,
            "source_revision":head.getattr("source_revision")?.extract::<u64>()?,"snapshot":reference(&project,&new)},
        "git_ancestry_verified":true,"capture_origin_verified":false,"vendor_verified":false,
        "full_tree_verified":false,"write_allowed":false,"live_verified":false});
    body["evidence_id"] = json!(format!("{:x}", Sha256::digest(body.to_string().as_bytes())));
    probe.check()?;
    Ok(json!({"git_base":body}).to_string())
}
