//! Additional changed pages are authenticated by the original plan hashes.
//! A delete/add pair remains two separate file decisions.
use super::{
    super::{Item, PAGE},
    *,
};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Witness {
    offset: usize,
    items: Vec<Item>,
}

pub(super) fn verify(
    report: &Report,
    choice: &Choice,
    sides: &[Option<Side>; 3],
    raw: &[Value],
) -> Result<[Option<String>; 3], &'static str> {
    let plan = &report.plan;
    if raw.len() > 2 {
        return Err(INVALID);
    }
    let pages = raw
        .iter()
        .map(|value| Witness::deserialize(value).map_err(|_| INVALID))
        .collect::<Result<Vec<_>, _>>()?;
    let base = sides[0].as_ref().ok_or(INVALID)?;
    let selected = plan
        .items
        .iter()
        .find(|r| r.path == choice.path)
        .ok_or(INVALID)?;
    if selected.base.is_none() || pages.windows(2).any(|p| p[0].offset >= p[1].offset) {
        return Err(INVALID);
    }
    let mut segments = vec![(plan.offset, &plan.items)];
    for page in &pages {
        if !page.offset.is_multiple_of(PAGE)
            || page.offset == plan.offset
            || page.offset >= plan.changed_paths
            || page.items.len() != (plan.changed_paths - page.offset).min(PAGE)
            || !page.items.iter().all(Item::valid)
            || plan.page_hashes.get(page.offset / PAGE) != Some(&digest(&json!(page.items)))
        {
            return Err(INVALID);
        }
        segments.push((page.offset, &page.items));
    }
    segments.sort_by_key(|(n, _)| *n);
    let items = segments
        .iter()
        .flat_map(|(offset, rows)| rows.iter().map(move |row| (*offset, row)))
        .collect::<Vec<_>>();
    if items.windows(2).any(|p| p[0].1.path >= p[1].1.path)
        || check_paths(items.iter().map(|(_, r)| r.path.as_str())).is_err()
    {
        return Err(INVALID);
    }
    let mut used = BTreeSet::new();
    let mut paths = [None, None, None];
    for (i, tree) in [&report.base, &report.current, &report.upstream]
        .into_iter()
        .enumerate()
    {
        let Some(side) = sides[i].as_ref() else {
            if selected.sides()[i].is_some() {
                return Err(INVALID);
            }
            continue;
        };
        let path = side.repository_path().ok_or(INVALID)?;
        let (offset, row) = items
            .iter()
            .copied()
            .find(|(_, item)| item.path == path)
            .ok_or(INVALID)?;
        let stamp = row.sides()[i].as_ref().ok_or(INVALID)?;
        if !side.matches(&report.project_id, &path, tree, stamp) {
            return Err(INVALID);
        }
        if path != choice.path {
            if i == 0
                || selected.sides()[i].is_some()
                || row.base.is_some()
                || !side.same_module(base)
            {
                return Err(INVALID);
            }
            if offset != plan.offset {
                used.insert(offset);
            }
        }
        paths[i] = Some(path);
    }
    if used.len() != pages.len() {
        return Err(INVALID);
    }
    // No copy or replacement on a second branch can masquerade as an
    // exclusive move. Check stamps in the whole row, not only one slot.
    for path in paths.iter().flatten().filter(|p| *p != &choice.path) {
        let (_, row) = items
            .iter()
            .find(|(_, row)| row.path == *path)
            .ok_or(INVALID)?;
        if row
            .sides()
            .into_iter()
            .zip(&paths)
            .any(|(stamp, chosen)| stamp.is_some() != (chosen.as_ref() == Some(path)))
        {
            return Err(INVALID);
        }
    }
    Ok(paths)
}

impl Side {
    fn same_module(&self, base: &Self) -> bool {
        fn id(obj: &crate::module_identity::Object) -> (&str, &str) {
            (&obj.kind, &obj.uuid)
        }
        self.layer() == base.layer()
            && self.format() == base.format()
            && self.identity.path.rsplit('/').next() == base.identity.path.rsplit('/').next()
            && id(&self.identity.object) == id(&base.identity.object)
            && self.identity.owner.as_ref().map(id) == base.identity.owner.as_ref().map(id)
    }
}
