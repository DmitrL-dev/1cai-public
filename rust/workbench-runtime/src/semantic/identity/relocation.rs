//! Look up the ancestor's UUIDs only when its exact Git path is absent.
//! A candidate must occupy the same module slot in the same layer. Parsing
//! consumes the verified source once; no search of the user's checkout.
use super::*;

impl Request<'_> {
    pub fn locate_moved(
        &self,
        origin: &Binding,
        source: &mut impl Capture,
    ) -> Result<Option<(Binding, String)>> {
        check(source)?;
        source.authorize()?;
        if !origin.valid()
            || origin.project_id != self.project
            || self.path != origin.path
            || self.layers.is_empty()
            || self.layers.len() > 64
        {
            return Err(Failure::InvalidQuery);
        }
        let (layer, _) = self.path.split_once('/').ok_or(Failure::InvalidQuery)?;
        let slot = self.path.rsplit('/').next().ok_or(Failure::InvalidQuery)?;
        let known = self
            .layers
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<HashSet<_>>();
        if known.len() != self.layers.len()
            || !self
                .layers
                .iter()
                .any(|(id, format)| id == layer && format == &origin.source_format)
        {
            return Err(Failure::InvalidSource);
        }
        let entries = source.inventory()?;
        if entries.len() > 20_000 {
            return Err(Failure::Limit);
        }
        let mut unique = HashSet::with_capacity(entries.len());
        let mut modules = vec![];
        let mut ids = HashSet::new();
        let mut bytes = 0usize;
        let mut count = 0;
        let mut root = None;
        let mut form = None;
        let owner = origin.owner.as_ref().unwrap_or(&origin.object);
        let mdo = origin.encoding == "mdo";
        for entry in entries {
            check(source)?;
            let (id, relative) = entry.path.split_once('/').ok_or(Failure::InvalidSource)?;
            if !known.contains(id)
                || entry.path == self.path
                || !unique.insert(folded_path(&entry.path)?)
            {
                return Err(Failure::InvalidSource);
            }
            if entry.size > 64 * 1024 * 1024 {
                return Err(Failure::Limit);
            }
            let descriptor = if id == layer {
                candidate(relative)?
            } else {
                None
            };
            let Some((kind, name, actual_mdo)) = descriptor else {
                with_verified(source, &entry, |_| Ok(()))?;
                if id == layer && relative.rsplit('/').next() == Some(slot) {
                    modules.push(entry);
                }
                continue;
            };
            if mdo != actual_mdo {
                return Err(Failure::InvalidSource);
            }
            bytes = bytes.checked_add(entry.size).ok_or(Failure::Limit)?;
            count += 1;
            if bytes > TOTAL_LIMIT
                || entry.size > XML_LIMIT
                || count > MAX_DESCRIPTORS
                || (origin.source_format == "edt" && count > 2048)
            {
                return Err(Failure::Limit);
            }
            let end = entry.path.len() - 4;
            let descriptor = Descriptor {
                kind,
                name: end - name.len()..end,
                entry,
            };
            let doc = descriptor.parse(source, mdo)?;
            for uuid in pack(&doc.ids)?.as_chunks::<16>().0 {
                if ids.len() >= MAX_IDS {
                    return Err(Failure::Limit);
                }
                if *uuid == [0; 16] || !ids.insert(*uuid) {
                    return Err(Failure::InvalidSource);
                }
            }
            let uuid = doc.ids.first().ok_or(Failure::InvalidSource)?;
            if kind == owner.kind && uuid == &owner.uuid {
                root = Some((descriptor.object(uuid), doc.forms));
            } else if !mdo && kind == "Form" && uuid == &origin.object.uuid {
                form = Some(descriptor.object(uuid));
            }
        }
        check(source)?;
        source.finish()?;
        source.authorize()?;
        let Some((root, forms)) = root else {
            return Ok(None);
        };
        let (object, owner) = if origin.owner.is_some() {
            let leaf = if mdo {
                let Some((name, _)) = forms
                    .into_iter()
                    .find(|(_, id)| id.as_ref() == Some(&origin.object.uuid))
                else {
                    return Ok(None);
                };
                Object {
                    kind: "Form".into(),
                    name,
                    uuid: origin.object.uuid.clone(),
                    path: root.path.clone(),
                    sha256: root.sha256.clone(),
                }
            } else {
                let Some(form) = form else { return Ok(None) };
                if forms.get(&form.name) != Some(&None) {
                    return Ok(None);
                }
                form
            };
            (leaf, Some(root))
        } else {
            (root, None)
        };
        let mut found = None;
        for module in modules {
            check(source)?;
            let Some(selected) = target(&module.path, &origin.source_format, &origin.encoding)
            else {
                continue;
            };
            let parent = owner.as_ref().unwrap_or(&object);
            if selected.root != parent.path
                || selected.kind != parent.kind
                || selected.name != parent.name
                || selected.form.as_ref().map(|(name, _)| *name)
                    != owner.as_ref().map(|_| object.name.as_str())
            {
                continue;
            }
            if module.size > 16 * 1024 * 1024 || module.path.len() > 4353 {
                return Err(Failure::Limit);
            }
            let identity = Binding {
                project_id: self.project.into(),
                snapshot: hex(self.snapshot),
                path: module.path,
                sha256: hex(module.sha),
                source_format: origin.source_format.clone(),
                encoding: origin.encoding.clone(),
                object: object.clone(),
                owner: owner.clone(),
            };
            if !identity.valid() || found.replace(identity).is_some() {
                return Err(Failure::InvalidSource);
            }
        }
        found
            .map(|binding| {
                let id = crate::revision::snapshot_input_id(&binding)
                    .map_err(|_| Failure::InvalidSource)?;
                Ok((binding, id))
            })
            .transpose()
    }
}
