//! One authenticated walk for UUID lookup and descriptor projections.
use super::*;

impl Request<'_> {
    pub(super) fn checked_layer(
        &self,
        source: &mut impl Capture,
        expected: &str,
        mdo: bool,
        destination: Option<&str>,
        mut select: impl FnMut(&Entry) -> Result<bool>,
        mut visit: impl FnMut(Object, Document),
    ) -> Result<Vec<(Entry, bool)>> {
        check(source)?;
        source.authorize()?;
        if self.layers.is_empty()
            || self.layers.len() > 64
            || !matches!(expected, "edt" | "designer_xml")
            || (mdo && expected != "edt")
        {
            return Err(Failure::InvalidQuery);
        }
        let (original, _) = self.path.split_once('/').ok_or(Failure::InvalidQuery)?;
        let layer = destination.unwrap_or(original);

        let known = self
            .layers
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<HashSet<_>>();
        if known.len() != self.layers.len()
            || !self
                .layers
                .iter()
                .any(|(id, format)| id == layer && format == expected)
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
        for entry in entries {
            check(source)?;
            let (id, relative) = entry.path.split_once('/').ok_or(Failure::InvalidSource)?;
            if !known.contains(id)
                || (entry.path == self.path && self.path.ends_with(".bsl"))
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
                let selected = id == layer && select(&entry)?;
                // Resolve the role after all descriptions have been read.
                // Keep only the text check, never a second copy of the BSL.
                let utf8 = with_verified(source, &entry, |raw| {
                    Ok(selected && std::str::from_utf8(raw).is_ok())
                })?;
                if selected {
                    modules.push((entry, utf8));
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
                || (expected == "edt" && count > 2048)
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
            visit(descriptor.object(uuid), doc);
        }
        check(source)?;
        source.finish()?;
        source.authorize()?;
        Ok(modules)
    }

    /// Match a missing path by its ancestor's identity and exact module role.
    pub fn locate_moved(
        &self,
        origin: &Binding,
        source: &mut impl Capture,
    ) -> Result<Option<(Binding, String)>> {
        self.locate_in_layer(origin, source, None)
    }

    pub(super) fn locate_in_layer(
        &self,
        origin: &Binding,
        source: &mut impl Capture,
        destination: Option<&str>,
    ) -> Result<Option<(Binding, String)>> {
        if !origin.valid() || origin.project_id != self.project || self.path != origin.path {
            return Err(Failure::InvalidQuery);
        }
        let slot = self.path.rsplit('/').next();
        let mut root = None;
        let mut form = None;
        let owner = origin.owner.as_ref().unwrap_or(&origin.object);
        let mdo = origin.encoding == "mdo";
        let modules = self.checked_layer(
            source,
            &origin.source_format,
            mdo,
            destination,
            |entry| Ok(entry.path.rsplit('/').next() == slot),
            |object, doc| {
                if object.kind == owner.kind && object.uuid == owner.uuid {
                    root = Some((object, doc.forms));
                } else if !mdo && object.kind == "Form" && object.uuid == origin.object.uuid {
                    form = Some(object);
                }
            },
        )?;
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
        for (module, utf8) in modules {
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
            if !utf8 {
                return Err(Failure::InvalidSource);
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
