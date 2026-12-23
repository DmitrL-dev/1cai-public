//! Module inputs that refer directly to a selected object or form descriptor.
//! Keep only the selected family. A path convention alone is not a binding.
use super::*;
use std::collections::BTreeMap;

use crate::module_identity::MAX_LINKED_MODULES;

impl Request<'_> {
    pub fn described_modules(&self, source: &mut impl Capture) -> Result<Vec<(Binding, String)>> {
        let (layer, relative) = self.path.split_once('/').ok_or(Failure::InvalidQuery)?;
        let (_, _, mdo) = candidate(relative)?.ok_or(Failure::InvalidQuery)?;
        let format = self
            .layers
            .iter()
            .find(|(id, _)| id == layer)
            .map(|(_, format)| format.as_str())
            .ok_or(Failure::InvalidQuery)?;
        let encoding = if mdo { "mdo" } else { "xml" };
        let owner_path = self
            .path
            .rsplit_once("/Forms/")
            .map(|(owner, _)| format!("{owner}.xml"));
        let forms = self
            .path
            .strip_suffix(".xml")
            .map(|parent| format!("{parent}/Forms/"));
        let mut descriptors = BTreeMap::new();
        let mut count = 0;
        let mut modules = self.checked_layer(
            source,
            format,
            mdo,
            None,
            |entry| {
                if !entry.path.ends_with(".bsl") {
                    return Ok(false);
                }
                let Some(t) = target(&entry.path, format, encoding) else {
                    return Ok(false);
                };
                if t.root != self.path
                    && !t.form.as_ref().is_some_and(|(_, form)| form == self.path)
                {
                    return Ok(false);
                }
                count += 1;
                if count > MAX_LINKED_MODULES
                    || entry.size > 16 * 1024 * 1024
                    || entry.path.len() > 4353
                {
                    return Err(Failure::Limit);
                }
                Ok(true)
            },
            |object, doc| {
                if object.path == self.path
                    || owner_path.as_ref() == Some(&object.path)
                    || forms
                        .as_ref()
                        .is_some_and(|prefix| object.path.starts_with(prefix))
                {
                    descriptors.insert(object.path.clone(), (object, doc.forms));
                }
            },
        )?;
        if !descriptors.contains_key(self.path) {
            return Err(Failure::InvalidSource);
        }
        modules.sort_unstable_by(|a, b| a.0.path.cmp(&b.0.path));
        let mut links = Vec::with_capacity(modules.len());
        for (module, utf8) in modules {
            check(source)?;
            if !utf8 {
                return Err(Failure::InvalidSource);
            }
            let selected = target(&module.path, format, encoding).ok_or(Failure::InvalidSource)?;
            let (parent, forms) = descriptors
                .get(&selected.root)
                .ok_or(Failure::InvalidSource)?;
            let (object, owner) = if let Some((name, child)) = selected.form {
                let form = match (mdo, forms.get(name)) {
                    (true, Some(Some(id))) => Object {
                        kind: "Form".into(),
                        name: name.into(),
                        uuid: id.clone(),
                        path: parent.path.clone(),
                        sha256: parent.sha256.clone(),
                    },
                    (false, Some(None)) => descriptors
                        .get(&child)
                        .ok_or(Failure::InvalidSource)?
                        .0
                        .clone(),
                    _ => return Err(Failure::InvalidSource),
                };
                (form, Some(parent.clone()))
            } else {
                (parent.clone(), None)
            };
            let binding = Binding {
                project_id: self.project.into(),
                snapshot: hex(self.snapshot),
                path: module.path,
                sha256: hex(module.sha),
                source_format: format.into(),
                encoding: encoding.into(),
                object,
                owner,
            };
            if !binding.valid() {
                return Err(Failure::InvalidSource);
            }
            let id =
                crate::revision::snapshot_input_id(&binding).map_err(|_| Failure::InvalidSource)?;
            links.push((binding, id));
        }
        Ok(links)
    }
}
