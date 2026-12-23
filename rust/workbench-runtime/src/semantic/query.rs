use super::{hex, Counts, Failure, Form, Inventory, Request, Result};
use crate::{key, navigation, path_key};
use rentgen_workbench_index::{Binding, Index, Key, Receiver, Target};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub enum Query<'a> {
    Summary,
    Definitions(&'a str),
    Module(&'a str),
    References(&'a str, &'a str),
    Dynamic,
    Handlers,
    Unlinked,
}
#[derive(Debug, Serialize)]
pub struct Reply {
    pub scope: String,
    pub snapshot: String,
    pub profile: &'static str,
    pub counts: Counts,
    pub scanned: usize,
    pub reused: usize,
    pub rows: Vec<Value>,
    pub next_offset: Option<usize>,
}

pub(super) struct Page {
    skip: usize,
    bytes: usize,
    limit: usize,
    rows: Vec<Value>,
    more: bool,
}
impl Page {
    pub(super) fn new(skip: usize, limit: usize) -> Self {
        Self {
            skip,
            bytes: 0,
            limit: limit.min(1024 * 1024),
            rows: vec![],
            more: false,
        }
    }
    pub(super) fn overflowed(&self) -> bool {
        self.more
    }
    pub(super) fn finish(self, offset: usize) -> Result<(Vec<Value>, Option<usize>)> {
        if self.skip > 0 {
            return Err(Failure::InvalidQuery);
        }
        let next = self.more.then_some(offset + self.rows.len());
        Ok((self.rows, next))
    }
    // Skip a complete group only when none of its rows can enter this
    // page. The first omitted match must still establish a next page.
    pub(super) fn skip_group(&mut self, rows: usize) -> bool {
        if rows <= self.skip {
            self.skip -= rows;
            true
        } else if self.more || self.rows.len() == 200 {
            self.more = true;
            true
        } else {
            false
        }
    }
    pub(super) fn push(&mut self, row: impl FnOnce() -> Value) -> Result<()> {
        if self.skip > 0 {
            self.skip -= 1;
            return Ok(());
        }
        if self.more || self.rows.len() == 200 {
            self.more = true;
            return Ok(());
        }
        let v = row();
        let n = serde_json::to_vec(&v).map_err(|_| Failure::Limit)?.len();
        if n > self.limit {
            return Err(Failure::Limit);
        }
        if self.bytes + n > self.limit {
            self.more = true;
            return Ok(());
        }
        self.bytes += n;
        self.rows.push(v);
        Ok(())
    }
}

fn target(binding: &Binding, files: &Inventory) -> Value {
    match binding {
        Ok(s) => json!({"path":files[&s.module].path,"sha256":hex(s.digest),"line":s.line}),
        Err(reason) => json!({"unresolved":format!("{reason:?}")}),
    }
}

pub(super) fn collect(
    request: &Request<'_>,
    files: &Inventory,
    index: &Index,
    forms: &BTreeMap<Key, Form>,
    mut counts: Counts,
    source: &impl super::Capture,
) -> Result<Reply> {
    let active = || source.active();
    let rev = index.revision();
    let mut page = Page::new(request.offset, source.page_bytes());
    let mut selected = None;
    let mut definition = None;
    let mut references = None;
    match request.query {
        Query::Summary | Query::Dynamic | Query::Handlers | Query::Unlinked => {}
        Query::Definitions(s) => definition = Some(key(s)),
        Query::Module(path) | Query::References(path, _) => {
            let id = path_key(path)?;
            let (m, _) = index.lookup(rev, &id)?.ok_or(Failure::InvalidQuery)?;
            if let Query::References(_, s) = request.query {
                let d = m
                    .definitions
                    .get(&key(s))
                    .and_then(Option::as_ref)
                    .ok_or(Failure::InvalidQuery)?;
                references = Some((id, d.line));
            } else {
                selected = Some(id);
            }
        }
    }
    let hit = |binding: &Binding| {
        references
            .as_ref()
            .is_some_and(|(id, line)| matches!(binding, Ok(s) if s.module==*id && s.line==*line))
    };
    for (path, entry) in files {
        if !active() {
            return Err(Failure::Cancelled);
        }
        let Some((m, bindings)) = index.lookup(rev, path)? else {
            continue;
        };
        let show = selected.as_ref() == Some(path);
        counts.modules += 1;
        counts.definitions += m.definitions.len();
        counts.sites += bindings.len();
        counts.dynamic += m.dynamic.len();
        if show || definition.is_some() {
            for (name, d) in &m.definitions {
                if show || definition.as_ref() == Some(name) {
                    page.push(||json!({"kind":"definition","path":entry.path,"sha256":hex(m.digest),
                        "name":&**name,"line":d.as_ref().map(|v|v.line),"exported":d.as_ref().map(|v|v.exported),"ambiguous":d.is_none()}))?;
                }
            }
        }
        for (i, (site, b)) in m.sites.iter().zip(bindings).enumerate() {
            if i % 256 == 0 && !active() {
                return Err(Failure::Cancelled);
            }
            counts.resolved += usize::from(b.is_ok());
            if show || hit(b) {
                page.push(|| {
                    let name=match &site.target {
                        Target::Qualified{receiver,name}=>Some(format!("{receiver}.{name}")),
                        Target::Direct(n)=>Some(n.to_string()),_=>None,
                    };
                    json!({"kind":"site","path":entry.path,"sha256":hex(m.digest),"line":site.line,"column":site.column,"name":name,"binding":target(b,files)})
                })?;
            }
        }
        for (i, d) in m.dynamic.iter().enumerate() {
            if i % 256 == 0 && !active() {
                return Err(Failure::Cancelled);
            }
            let b = index.candidate(rev, path, i)?;
            *counts
                .dispatch_kinds
                .entry(format!("{:?}", d.kind))
                .or_default() += 1;
            counts.named += usize::from(d.name.is_some());
            counts.candidates += usize::from(b.is_ok());
            if show || hit(&b) || matches!(request.query, Query::Dynamic) {
                page.push(|| {
                    let receiver = match &d.receiver {
                        Receiver::Named(s) => json!({"named":&**s}),
                        other => json!(format!("{other:?}")),
                    };
                    json!({"kind":"hypothesis","dispatch":format!("{:?}",d.kind),"path":entry.path,
                        "sha256":hex(m.digest),"line":d.line,"column":d.column,"receiver":receiver,
                        "name":d.name.as_deref(),"candidate":target(&b,files)})
                })?;
            }
        }
    }
    for (path, form) in forms {
        if !active() {
            return Err(Failure::Cancelled);
        }
        counts.forms += 1;
        counts.truncated_forms += usize::from(form.events.truncated);
        let owner = files.get(&form.owner);
        let module = index.lookup(rev, &form.module)?;
        for (ordinal, name) in form.events.names.iter().enumerate() {
            counts.handlers += 1;
            let result = match (owner, module) {
                (None, _) => Err("OWNER_NOT_FOUND"),
                (_, None) => Err("MODULE_NOT_FOUND"),
                (Some(_), Some((m, _))) => navigation::line(m, name).map(|row| row + 1),
            };
            counts.linked += usize::from(result.is_ok());
            if matches!(request.query, Query::Handlers)
                || (matches!(request.query, Query::Unlinked) && result.is_err())
                || selected.as_ref() == Some(&form.module)
                || references
                    .as_ref()
                    .is_some_and(|(id, line)| *id == form.module && result == Ok(*line))
            {
                page.push(|| {
                    let mut row=json!({"kind":"handler","path":files[path].path,"sha256":hex(files[path].sha),
                    "owner":owner.map(|e|&e.path),"owner_sha256":owner.map(|e|hex(e.sha)),
                    "module":files.get(&form.module).map(|e|&e.path),"module_sha256":module.map(|(m,_)|hex(m.digest)),
                    "name":name,"line":result.ok(),"unresolved":result.err()});
                    if matches!(request.query, Query::Unlinked) {
                        row["event_ordinal"] = json!(ordinal + 1);
                    }
                    row
                })?;
            }
        }
    }
    let (rows, next_offset) = page.finish(request.offset)?;
    Ok(Reply {
        scope: hex(request.scope),
        snapshot: hex(request.snapshot),
        profile: "bsl-lexical-forms-v1",
        counts,
        scanned: 0,
        reused: 0,
        next_offset,
        rows,
    })
}
