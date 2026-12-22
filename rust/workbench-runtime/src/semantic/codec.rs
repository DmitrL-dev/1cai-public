//! Private, disposable format. All integers little endian. Intern identifiers
//! per record so a single module can be decoded without reading its peers.
use super::{Failure::Corrupt, Result};
use crate::empty_module;
use rentgen_workbench_index::{
    Call, Declaration, Digest, Dispatch, DispatchKind, Key, Module, Receiver, Target,
};
use std::collections::HashMap;

const KINDS: &[DispatchKind] = &[
    DispatchKind::Execute,
    DispatchKind::Eval,
    DispatchKind::Notification,
    DispatchKind::ErrorHandler,
    DispatchKind::IdleHandler,
    DispatchKind::Computed,
    DispatchKind::Chained,
    DispatchKind::BackgroundJob,
];

pub(super) fn number(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes());
}
pub(super) fn blob(out: &mut Vec<u8>, data: &[u8]) {
    number(out, data.len() as u32);
    out.extend_from_slice(data);
}
pub(super) fn encode(m: &Module, out: &mut Vec<u8>) {
    let mut names = HashMap::new();
    let mut name = |out: &mut Vec<u8>, s: &Key| {
        if let Some(&index) = names.get(s) {
            number(out, index);
        } else {
            number(out, names.len() as u32);
            names.insert(s.clone(), names.len() as u32);
            blob(out, s.as_bytes());
        }
    };
    number(out, m.definitions.len() as u32);
    for (key, d) in &m.definitions {
        name(out, key);
        if let Some(d) = d {
            number(out, d.line);
            out.push(d.exported as u8);
        } else {
            number(out, 0);
        }
    }
    number(out, m.sites.len() as u32);
    for site in &m.sites {
        number(out, site.line);
        number(out, site.column);
        match &site.target {
            Target::Computed => out.push(0),
            Target::Unsupported => out.push(1),
            Target::Direct(n) => {
                out.push(2);
                name(out, n);
            }
            Target::Qualified { receiver, name: n } => {
                out.push(3);
                name(out, receiver);
                name(out, n);
            }
        }
    }
    number(out, m.dynamic.len() as u32);
    for d in &m.dynamic {
        number(out, d.line);
        number(out, d.column);
        out.push(KINDS.iter().position(|k| *k == d.kind).unwrap() as u8);
        match &d.receiver {
            Receiver::Local => out.push(0),
            Receiver::ThisObject => out.push(1),
            Receiver::Unknown => out.push(2),
            Receiver::Named(s) => {
                out.push(3);
                name(out, s);
            }
        }
        out.push(d.name.is_some() as u8);
        if let Some(n) = &d.name {
            name(out, n);
        }
    }
}

pub(super) struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(n).ok_or(Corrupt)?;
        self.0 = rest;
        Ok(bytes)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn flag(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Corrupt),
        }
    }
    pub fn number(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn coordinate(&mut self) -> Result<u32> {
        let n = self.number()?;
        if n == 0 {
            return Err(Corrupt);
        }
        Ok(n)
    }
    pub fn blob(&mut self) -> Result<&'a [u8]> {
        let len = self.number()? as usize;
        self.take(len)
    }
    pub fn text(&mut self) -> Result<&'a str> {
        std::str::from_utf8(self.blob()?).map_err(|_| Corrupt)
    }
    fn name(&mut self, names: &mut Vec<Key>) -> Result<Key> {
        let id = self.number()? as usize;
        if id == names.len() {
            let s = self.text()?;
            if s.is_empty() || s.len() > 16 * 1024 * 1024 {
                return Err(Corrupt);
            }
            names.push(s.into());
        }
        names.get(id).cloned().ok_or(Corrupt)
    }
    fn count(&mut self, budget: &mut usize, min_size: usize) -> Result<usize> {
        let n = self.number()? as usize;
        *budget = budget.checked_sub(n).ok_or(Corrupt)?;
        if n > self.0.len() / min_size {
            return Err(Corrupt);
        }
        Ok(n)
    }
    pub fn module(mut self, path: &str, digest: Digest, mut budget: usize) -> Result<Module> {
        let mut names = Vec::new();
        let mut m = empty_module(path, digest);
        for _ in 0..self.count(&mut budget, 8)? {
            let name = self.name(&mut names)?;
            let line = self.number()?;
            let decl = if line == 0 {
                None
            } else {
                Some(Declaration {
                    line,
                    exported: self.flag()?,
                })
            };
            if m.definitions.insert(name, decl).is_some() {
                return Err(Corrupt);
            }
        }
        let n = self.count(&mut budget, 9)?;
        m.sites.reserve_exact(n);
        for _ in 0..n {
            let line = self.coordinate()?;
            let column = self.coordinate()?;
            let target = match self.byte()? {
                0 => Target::Computed,
                1 => Target::Unsupported,
                2 => Target::Direct(self.name(&mut names)?),
                3 => Target::Qualified {
                    receiver: self.name(&mut names)?,
                    name: self.name(&mut names)?,
                },
                _ => return Err(Corrupt),
            };
            m.sites.push(Call {
                line,
                column,
                target,
            });
        }
        let n = self.count(&mut budget, 11)?;
        m.dynamic.reserve_exact(n);
        for _ in 0..n {
            let line = self.coordinate()?;
            let column = self.coordinate()?;
            let kind = *KINDS.get(self.byte()? as usize).ok_or(Corrupt)?;
            let receiver = match self.byte()? {
                0 => Receiver::Local,
                1 => Receiver::ThisObject,
                2 => Receiver::Unknown,
                3 => Receiver::Named(self.name(&mut names)?),
                _ => return Err(Corrupt),
            };
            let name = self.flag()?.then(|| self.name(&mut names)).transpose()?;
            m.dynamic.push(Dispatch {
                line,
                column,
                kind,
                receiver,
                name,
            });
        }
        if !self.0.is_empty() {
            return Err(Corrupt);
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_reject_truncation_oversized_counts_and_invalid_name_ids() {
        let path = "base/a.bsl";
        let src = "Procedure X() Export\nX(); M.X(); M[0].X(); Execute(\"M.X()\");\nEndProcedure";
        let m = crate::module(path, crate::digest(src.as_bytes()), src).unwrap();
        let mut bytes = Vec::new();
        encode(&m, &mut bytes);
        let decode = |s: &[u8]| Reader(s).module(path, m.digest, m.cost());
        assert_eq!(decode(&bytes).unwrap(), m);
        for i in 0..bytes.len() {
            assert_eq!(decode(&bytes[..i]), Err(Corrupt));
        }
        assert!(Reader(&bytes).module(path, m.digest, m.cost() - 1).is_err());
        for i in [0, 4] {
            let mut copy = bytes.clone();
            copy[i..i + 4].fill(255);
            assert_eq!(decode(&copy), Err(Corrupt));
        }
        bytes.push(0);
        assert_eq!(decode(&bytes), Err(Corrupt));
    }
}
