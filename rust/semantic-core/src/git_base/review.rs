//! Verify one selected BSL module against a retained layer, inside the
//! same read which binds the plan to Git. No path is opened from the worktree.
use super::{failure, hash, plan, tree, Probe, Roots, INVALID, MISMATCH};
use pyo3::{prelude::*, types::PyBytes};
use rentgen_workbench_runtime::{
    git_binding::files::module::{self, Choice, Side},
    module_identity::MAX_LINKED_MODULES,
    semantic::{self, Capture, Entry, Failure, Result},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Instant,
};

pub(super) const LAYER: &str = "GIT_LAYER_TARGET_UNAVAILABLE";
pub(super) const IDENTITY: &str = "GIT_MODULE_IDENTITY_UNAVAILABLE";
pub(super) const DESCRIPTOR_LIMIT: &str = "GIT_DESCRIPTOR_LIMIT";
pub(super) const STALE: &str = "GIT_PLAN_SELECTION_MISMATCH";

#[derive(Default)]
pub(super) struct Selected {
    module: Option<Side>,
    described: Vec<Side>,
}

pub(super) struct Review {
    choice: Choice,
    origin: std::cell::OnceCell<(
        rentgen_workbench_runtime::module_identity::Binding,
        String,
        String,
    )>,
    // Catalog order (base, upstream, current), bound by every Probe::check.
    layers: [Vec<(String, String, String)>; 3],
}

impl Review {
    pub(super) fn parse(initial: &Bound<'_, PyAny>, args: &Bound<'_, PyAny>) -> PyResult<Self> {
        let bad = || failure(initial.py(), INVALID);
        let choice = if let Ok((path, plan_id)) = args.extract::<(String, String)>() {
            Choice {
                path,
                plan_id,
                follow_moves: None,
                descriptor: None,
                current_layer: None,
                upstream_layer: None,
            }
        } else if let Ok((path, plan_id, current_layer, upstream_layer)) =
            args.extract::<(String, String, Option<String>, Option<String>)>()
        {
            if current_layer.is_none() && upstream_layer.is_none() {
                return Err(bad());
            }
            Choice {
                path,
                plan_id,
                current_layer,
                upstream_layer,
                follow_moves: Some(true),
                descriptor: None,
            }
        } else {
            let (path, plan_id, mode): (String, String, String) =
                args.extract().map_err(|_| bad())?;
            if !matches!(mode.as_str(), "follow" | "descriptor") {
                return Err(bad());
            }
            Choice {
                path,
                plan_id,
                follow_moves: (mode == "follow").then_some(true),
                descriptor: (mode == "descriptor").then_some(true),
                current_layer: None,
                upstream_layer: None,
            }
        };
        if !choice.valid() {
            return Err(bad());
        }
        let layers: [Vec<(String, String, String)>; 3] = initial
            .get_item(4)
            .and_then(|rows| rows.extract())
            .map_err(|_| bad())?;
        for layer in choice.destinations() {
            let row = layers[0]
                .iter()
                .find(|(key, _, _)| key == layer)
                .ok_or_else(|| failure(initial.py(), LAYER))?;
            if !layers[1..].iter().all(|entries| entries.contains(row)) {
                return Err(failure(initial.py(), LAYER));
            }
        }
        Ok(Self {
            choice,
            layers,
            origin: std::cell::OnceCell::new(),
        })
    }

    pub(super) fn related(&self, sides: [&Selected; 2]) -> Vec<String> {
        if self.choice.follow_moves != Some(true) {
            return vec![];
        }
        sides
            .into_iter()
            .filter_map(|s| s.module.as_ref())
            .filter_map(Side::repository_path)
            .filter(|path| path != &self.choice.path)
            .collect()
    }
    pub(super) fn complete(
        &self,
        py: Python<'_>,
        body: &Value,
        sides: [Selected; 3],
        pages: &[Value],
    ) -> PyResult<Value> {
        if self.choice.descriptor.is_some() {
            let links = sides.map(|s| s.described);
            if links.iter().all(Vec::is_empty) {
                return Err(failure(py, IDENTITY));
            }
            // A rename can leave fewer than 32 inputs in each snapshot but
            // more than 32 distinct Git paths in the combined projection.
            if links.iter().map(Vec::len).sum::<usize>() > MAX_LINKED_MODULES
                && links
                    .iter()
                    .flatten()
                    .filter_map(Side::repository_path)
                    .collect::<HashSet<_>>()
                    .len()
                    > MAX_LINKED_MODULES
            {
                return Err(failure(py, DESCRIPTOR_LIMIT));
            }
            return module::observe_described(body, &self.choice, links)
                .map_err(|_| failure(py, STALE));
        }
        let selected = self.choice.cross_layer()
            && body["plan"]["plan_id"] == self.choice.plan_id
            && body["plan"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|x| x["path"] == self.choice.path));
        module::observe_pages(body, &self.choice, sides.map(|s| s.module), pages)
            .map_err(|_| failure(py, if selected { LAYER } else { STALE }))
    }

    pub(super) fn roots(&self, session: &Bound<'_, PyAny>, slot: usize) -> PyResult<Roots> {
        let rows: Vec<(String, String, String, String)> =
            session.call_method0("retained_layers")?.extract()?;
        let layers = &self.layers[slot - 1];
        let mut roots = Roots::new();
        if rows.len() != layers.len() {
            return Err(failure(session.py(), MISMATCH));
        }
        for (i, ((id, kind, format, root), expected)) in rows.into_iter().zip(layers).enumerate() {
            if id != expected.0
                || kind != expected.1
                || format != expected.2
                || kind != if i == 0 { "base" } else { "extension" }
                || roots.insert(id, root).is_some()
            {
                return Err(failure(session.py(), MISMATCH));
            }
        }
        Ok(roots)
    }

    pub(super) fn read<'a, 'py>(
        &self,
        mut input: Read<'a, 'py>,
        pin: &Bound<'py, PyAny>,
        roots: &'a Roots,
        blobs: Vec<(Bound<'py, PyAny>, usize)>,
    ) -> PyResult<Selected> {
        let py = input.session.py();
        let bad = || failure(py, IDENTITY);
        let layers = &self.layers[input.slot - 1];
        let mut target = None;
        let mut entries = Vec::with_capacity(blobs.len());
        let mut refs = HashMap::with_capacity(blobs.len());
        for (row, offset) in blobs {
            let (path, _) = tree::matched_path(input.listing, offset, input.width)
                .map_err(|e| failure(py, e))?;
            let source = row.getattr("ref")?;
            let layer: String = source.getattr("layer_id")?.extract()?;
            let name = format!(
                "{layer}/{}",
                source.getattr("relative_path")?.extract::<String>()?
            );
            if path == self.choice.path {
                let (_, kind, _) = layers
                    .iter()
                    .find(|(id, _, _)| id == &layer)
                    .ok_or_else(bad)?;
                target = Some((name.clone(), roots[&layer].clone(), kind.clone()));
            }
            let sha =
                hash(&source.getattr("raw_sha256")?.extract::<String>()?).map_err(|_| bad())?;
            let size = row.getattr("size_bytes")?.extract()?;
            // Borrow the checked ls-tree path instead of allocating another
            // layer-qualified name for every source in the session.
            if refs.insert(path, (source, offset)).is_some() {
                return Err(bad());
            }
            entries.push(Entry {
                path: name,
                sha,
                size,
            });
        }
        let base = input.slot == 1;
        let follow = self.choice.follow_moves == Some(true);
        let moved = follow && target.is_none();
        if moved {
            if base {
                return Err(failure(py, STALE));
            }
            let (origin, root, kind) = self.origin.get().ok_or_else(bad)?;
            let layer = origin.path.split_once('/').ok_or_else(bad)?.0;
            if roots.get(layer) == Some(root)
                && layers
                    .iter()
                    .any(|(id, k, f)| id == layer && k == kind && f == &origin.source_format)
            {
                target = Some((origin.path.clone(), root.clone(), kind.clone()));
            }
        }
        let destination = match input.slot {
            1 => None,
            2 => self.choice.upstream_layer.as_deref(),
            3 => self.choice.current_layer.as_deref(),
            _ => return Err(bad()),
        };
        if self.choice.cross_layer() && (target.is_none() || (destination.is_some() && !moved)) {
            return Err(failure(py, LAYER));
        }
        let Some((path, mut layer_root, mut layer_kind)) = target else {
            // No input to identify on this side. All remaining Git blobs must
            // still participate in the proof, including the mode of each file.
            for (source, offset) in refs.into_values() {
                input.check(source, offset)?;
            }
            return Ok(Selected::default());
        };
        if let Some(id) = destination {
            layer_root = roots.get(id).ok_or_else(bad)?.clone();
            layer_kind = layers
                .iter()
                .find(|(key, _, _)| key == id)
                .ok_or_else(bad)?
                .1
                .clone();
        }
        let project: String = pin.getattr("project_id")?.extract()?;
        let snapshot =
            hash(&pin.getattr("snapshot_id")?.extract::<String>()?).map_err(|_| bad())?;
        let formats: Vec<_> = layers
            .iter()
            .map(|(id, _, format)| (id.clone(), format.clone()))
            .collect();
        let mut capture = BoundRead {
            input,
            roots,
            refs,
            entries,
            error: None,
        };
        // verify_inputs bypasses the on-disk semantic cache. No source-set
        // certificate is exported for a Git listing excluding .git metadata.
        let request = semantic::identity::Request {
            project: &project,
            scope: [0; 32],
            snapshot,
            cache: Path::new(""),
            layers: &formats,
            path: &path,
        };
        let read_error = |e: Failure, capture: &mut BoundRead<'_, '_>| {
            capture.error.take().unwrap_or_else(|| match e {
                Failure::Cancelled => failure(py, "OPERATION_INTERRUPTED"),
                _ if self.choice.cross_layer() => failure(py, LAYER),
                Failure::Limit if self.choice.descriptor.is_some() => failure(py, DESCRIPTOR_LIMIT),
                _ => bad(),
            })
        };
        if self.choice.descriptor.is_some() {
            let entries = request
                .described_modules(&mut capture)
                .map_err(|e| read_error(e, &mut capture))?;
            let described = entries
                .into_iter()
                .map(|(identity, module_input_id)| Side {
                    identity,
                    module_input_id,
                    layer_root: layer_root.clone(),
                    layer_kind: layer_kind.clone(),
                })
                .collect();
            return Ok(Selected {
                module: None,
                described,
            });
        }
        let result = if self.choice.cross_layer() {
            let origin = self.origin.get().map(|prior| &prior.0);
            if !base && origin.is_none() {
                return Err(bad());
            }
            request.verify_layer_transfer(
                &mut capture,
                origin,
                moved,
                destination,
                &self.choice.destinations().collect::<Vec<_>>(),
            )
        } else if moved {
            request.locate_moved(&self.origin.get().ok_or_else(bad)?.0, &mut capture)
        } else {
            request
                .verify_inputs(&mut capture)
                .map(|reply| Some((reply.identity, reply.module_input_id)))
        };
        let Some((identity, module_input_id)) = result.map_err(|e| read_error(e, &mut capture))?
        else {
            return Ok(Selected::default());
        };
        if follow && base {
            self.origin
                .set((identity.clone(), layer_root.clone(), layer_kind.clone()))
                .map_err(|_| bad())?;
        }
        Ok(Selected {
            module: Some(Side {
                identity,
                module_input_id,
                layer_root,
                layer_kind,
            }),
            described: vec![],
        })
    }
}

pub(super) struct Read<'a, 'py> {
    pub probe: &'a Probe<'py>,
    pub session: &'a Bound<'py, PyAny>,
    pub listing: &'a [u8],
    pub width: usize,
    pub plan: &'a mut plan::Inventory,
    pub slot: usize,
}

impl<'py> Read<'_, 'py> {
    fn check(&mut self, source: Bound<'py, PyAny>, offset: usize) -> PyResult<Bound<'py, PyBytes>> {
        let err = |code| failure(self.session.py(), code);
        if Instant::now() >= self.probe.deadline {
            return Err(err("OPERATION_INTERRUPTED"));
        }
        let raw = self
            .session
            .call_method1("read_source", (source,))?
            .cast_into::<PyBytes>()
            .map_err(|_| err(MISMATCH))?;
        if !tree::matches_blob(raw.as_bytes(), &self.listing[offset..offset + self.width]) {
            return Err(err(MISMATCH));
        }
        let (path, executable) =
            tree::matched_path(self.listing, offset, self.width).map_err(err)?;
        self.plan
            .record(self.slot, path, executable, raw.as_bytes())
            .map_err(err)?;
        Ok(raw)
    }
}

struct BoundRead<'a, 'py> {
    input: Read<'a, 'py>,
    entries: Vec<Entry>,
    roots: &'a Roots,
    refs: HashMap<&'a str, (Bound<'py, PyAny>, usize)>,
    error: Option<PyErr>,
}

impl Capture for BoundRead<'_, '_> {
    fn active(&self) -> bool {
        Instant::now() < self.input.probe.deadline
    }
    fn authorize(&mut self) -> Result<()> {
        self.input.probe.check().map_err(|e| {
            self.error = Some(e);
            Failure::Access
        })
    }
    fn inventory(&mut self) -> Result<Vec<Entry>> {
        Ok(std::mem::take(&mut self.entries))
    }
    fn read(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        self.with_bytes(entry, |bytes| Ok(bytes.to_vec()))
    }
    fn with_bytes<T: Send>(
        &mut self,
        entry: &Entry,
        inspect: impl FnOnce(&[u8]) -> Result<T> + Send,
    ) -> Result<T> {
        let (id, relative) = entry.path.split_once('/').ok_or(Failure::RefMismatch)?;
        let root = self.roots.get(id).ok_or(Failure::RefMismatch)?;
        let prefixed;
        let key = if root == "." {
            relative
        } else if root == id {
            &entry.path
        } else {
            prefixed = format!("{root}/{relative}");
            &prefixed
        };
        let (source, offset) = self.refs.remove(key).ok_or(Failure::RefMismatch)?;
        let raw = self.input.check(source, offset).map_err(|e| {
            self.error = Some(e);
            Failure::Access
        })?;
        let bytes = raw.as_bytes();
        raw.py().detach(|| inspect(bytes))
    }
    fn finish(&mut self) -> Result<()> {
        if !self.refs.is_empty() {
            return Err(Failure::RefMismatch);
        }
        // The outer reader closes the session and reauthorizes the complete
        // catalog before any result can be returned.
        self.input
            .session
            .call_method0("checkpoint")
            .map(drop)
            .map_err(|e| {
                self.error = Some(e);
                Failure::Access
            })
    }
}
