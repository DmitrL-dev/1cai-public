//! The draft is reloaded from authorized Core storage. Only its exact
//! historical source reference may replace one verified regular Git blob.
use super::{failure, oid, reference, same_snapshot, INVALID, MISMATCH};
use pyo3::{
    prelude::*,
    types::{PyBool, PyBytes},
};
use rentgen_workbench_runtime::semantic::hash;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub(super) struct Selection<'py> {
    read: Bound<'py, PyAny>,
    pub commit: String,
    id: String,
    revision: u64,
}

pub(super) struct Saved<'py> {
    pub source: Bound<'py, PyAny>,
    pub bytes: Bound<'py, PyBytes>,
    pub pin: Value,
}

impl<'py> Selection<'py> {
    pub fn parse(args: &Bound<'py, PyAny>, base: &str, tip: &str) -> PyResult<Self> {
        let bad = || failure(args.py(), INVALID);
        let (read, commit, id, rev): (Bound<'py, PyAny>, String, String, Bound<'py, PyAny>) =
            args.extract().map_err(|_| bad())?;
        let revision = rev.extract::<u64>().map_err(|_| bad())?;
        if !oid(commit.as_bytes(), base.len())
            || commit == base
            || commit == tip
            || !read.is_callable()
            || rev.is_instance_of::<PyBool>()
            || !(1..=9_007_199_254_740_991).contains(&revision)
        {
            return Err(bad());
        }
        Ok(Self {
            read,
            commit,
            id,
            revision,
        })
    }

    pub fn load(&self, project: &str, base: &str) -> PyResult<Saved<'py>> {
        let py = self.read.py();
        let stored = self.read.call1((&self.id, self.revision))?;
        let receipt = stored.get_item(0)?.get_item("receipt")?;
        let proposal = stored.get_item(1)?;
        let source = proposal.getattr("source_ref")?;
        let bytes = proposal
            .getattr("replacement_bytes")?
            .cast_into::<PyBytes>()?;
        let read = |key: &str| receipt.get_item(key)?.extract::<String>();
        let proposal_id = read("proposal_content_id")?;
        let operation = read("operation_id")?;
        let original = source.getattr("raw_sha256")?.extract::<String>()?;
        if !same_snapshot(&source.getattr("snapshot")?, project, base)?
            || read("project_id")? != project
            || read("draft_id")? != self.id
            || receipt.get_item("revision")?.extract::<u64>()? != self.revision
            || read("action")? != "draft.saved"
            || read("outcome")? != "committed"
            || read("status")? != "active"
            || !proposal.getattr("content_id")?.eq(&proposal_id)?
            || hash(&proposal_id).is_err()
            || hash(&original).is_err()
            || bytes.as_bytes().len() > 1024 * 1024
        {
            return Err(failure(py, MISMATCH));
        }
        let reference = json!({"snapshot":reference(project, base),
            "layer_id":source.getattr("layer_id")?.extract::<String>()?,
            "relative_path":source.getattr("relative_path")?.extract::<String>()?,
            "raw_sha256":original});
        let pin = json!({"draft":{"draft_id":self.id,"revision":self.revision,
            "operation_id":operation,"sha256":format!("{:x}",Sha256::digest(bytes.as_bytes()))},
            "source_ref_sha256":format!("{:x}",Sha256::digest(reference.to_string().as_bytes())),
            "proposal_content_id":proposal_id});
        Ok(Saved { source, bytes, pin })
    }
}
