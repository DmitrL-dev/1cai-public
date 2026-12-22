//! Incremental binding of admitted scanner facts. The caller supplies canonical
//! source-path-v1 keys and a scope binding project, workspace and analyzer versions.
//! This derived in-memory view cannot authorize access or publish a snapshot.
#![forbid(unsafe_code)]
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub type Key = Arc<str>;
pub type Digest = [u8; 32];
pub type Changes = BTreeMap<Key, Option<Module>>;
type Reverse = BTreeMap<Key, Paths>;

// Most common-module names have just one provider. A full B-tree node
// per singleton also dominates memory in sparse reverse call graphs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Paths {
    #[default]
    Empty,
    One(Key),
    Many(BTreeSet<Key>),
}

impl Paths {
    fn insert(&mut self, path: Key) {
        match self {
            Self::Empty => *self = Self::One(path),
            Self::One(old) if old != &path => {
                *self = Self::Many(BTreeSet::from([old.clone(), path]));
            }
            Self::One(_) => {}
            Self::Many(paths) => {
                paths.insert(path);
            }
        }
    }
    fn remove(&mut self, path: &Key) {
        match self {
            Self::One(old) if old == path => *self = Self::Empty,
            Self::Many(paths) => {
                if paths.remove(path) && paths.len() == 1 {
                    *self = Self::One(paths.pop_first().unwrap());
                }
            }
            _ => {}
        }
    }
    fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
    fn unique(&self) -> Result<&Key, Unresolved> {
        match self {
            Self::Empty => Err(Unresolved::UnknownReceiver),
            Self::One(path) => Ok(path),
            Self::Many(_) => Err(Unresolved::AmbiguousReceiver),
        }
    }
    fn iter(&self) -> impl Iterator<Item = &Key> {
        let single = if let Self::One(path) = self {
            Some(path)
        } else {
            None
        };
        let many = if let Self::Many(paths) = self {
            Some(paths)
        } else {
            None
        };
        single.into_iter().chain(many.into_iter().flatten())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    pub scope: Digest,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub line: u32,
    pub exported: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Direct(Key),
    Qualified { receiver: Key, name: Key },
    Computed,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub line: u32,
    pub column: u32,
    pub target: Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchKind {
    Execute,
    Eval,
    Notification,
    ErrorHandler,
    IdleHandler,
    BackgroundJob,
    Computed,
    Chained,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Receiver {
    Local,
    ThisObject,
    Named(Key),
    Unknown,
}

/// An observation, never a static edge. The coordinates identify the
/// dispatch expression, even for a method embedded in a string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dispatch {
    pub line: u32,
    pub column: u32,
    pub kind: DispatchKind,
    pub receiver: Receiver,
    pub name: Option<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub digest: Digest,
    pub common: Option<Key>,
    // None means there were multiple declarations for this normalized name.
    pub definitions: BTreeMap<Key, Option<Declaration>>,
    pub sites: Vec<Call>,
    pub dynamic: Vec<Dispatch>,
}
impl Module {
    pub fn declare(&mut self, name: Key, declaration: Declaration) {
        self.definitions
            .entry(name)
            .and_modify(|x| *x = None)
            .or_insert(Some(declaration));
    }
    fn receivers(&self) -> impl Iterator<Item = &Key> {
        self.sites.iter().filter_map(|c| match &c.target {
            Target::Qualified { receiver, .. } => Some(receiver),
            _ => None,
        })
    }
    pub fn cost(&self) -> usize {
        self.sites.len() + self.definitions.len() + self.dynamic.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub module: Key,
    pub digest: Digest,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub origin: Arc<Origin>,
    pub line: u32,
}
impl std::ops::Deref for Symbol {
    type Target = Origin;
    fn deref(&self) -> &Origin {
        &self.origin
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Indexed {
    facts: Module,
    origin: Arc<Origin>,
    bindings: Box<[Binding]>,
}
type Overlay = BTreeMap<Key, Option<Indexed>>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresolved {
    ComputedReceiver,
    UnsupportedReceiver,
    UnknownReceiver,
    AmbiguousReceiver,
    UnknownTarget,
    AmbiguousTarget,
    NotExported,
}
pub type Binding = Result<Symbol, Unresolved>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Stale,
    Cancelled,
    Capacity,
    BadDelta,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub modules: usize,
    pub facts: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub revision: Revision,
    pub rebound: usize,
    /// Sites visited in affected modules, including reused bindings.
    pub sites: usize,
    pub reused_bindings: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Index {
    revision: Revision,
    limits: Limits,
    cost: usize,
    modules: BTreeMap<Key, Indexed>,
    common: Reverse,
    // Includes all qualified calls, even for missing and ambiguous receivers.
    readers: Reverse,
}

fn check(active: &mut impl FnMut() -> bool) -> Result<(), Error> {
    if active() {
        Ok(())
    } else {
        Err(Error::Cancelled)
    }
}
fn remove_reverse(map: &mut Reverse, name: &Key, path: &Key) {
    if let Some(readers) = map.get_mut(name) {
        readers.remove(path);
        if readers.is_empty() {
            map.remove(name);
        }
    }
}

impl Index {
    pub fn new(scope: Digest, limits: Limits) -> Self {
        Self {
            revision: Revision {
                scope,
                generation: 0,
            },
            limits,
            cost: 0,
            modules: BTreeMap::new(),
            common: Reverse::new(),
            readers: Reverse::new(),
        }
    }
    pub fn revision(&self) -> Revision {
        self.revision
    }
    fn guard(&self, rev: Revision) -> Result<(), Error> {
        if rev == self.revision {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }
    pub fn lookup(
        &self,
        rev: Revision,
        path: &str,
    ) -> Result<Option<(&Module, &[Binding])>, Error> {
        self.guard(rev)?;
        Ok(self
            .modules
            .get(path)
            .map(|m| (&m.facts, m.bindings.as_ref())))
    }
    /// Resolve only a candidate in this revision. Keep it out of the static
    /// bindings, including when there is a single exported match.
    pub fn candidate(&self, rev: Revision, path: &str, ordinal: usize) -> Result<Binding, Error> {
        self.guard(rev)?;
        let source = self.modules.get(path).ok_or(Error::BadDelta)?;
        let call = source.facts.dynamic.get(ordinal).ok_or(Error::BadDelta)?;
        let Some(name) = &call.name else {
            return Ok(Err(Unresolved::UnknownTarget));
        };
        let target = match &call.receiver {
            Receiver::Unknown => return Ok(Err(Unresolved::ComputedReceiver)),
            Receiver::Named(receiver) => Target::Qualified {
                receiver: receiver.clone(),
                name: name.clone(),
            },
            Receiver::Local | Receiver::ThisObject => Target::Direct(name.clone()),
        };
        Ok(self.bind(
            source,
            &target,
            &Overlay::new(),
            &Reverse::new(),
            matches!(call.receiver, Receiver::ThisObject),
        ))
    }

    fn bind(
        &self,
        source: &Indexed,
        target: &Target,
        edits: &Overlay,
        common: &Reverse,
        require_export: bool,
    ) -> Binding {
        use Unresolved::*;
        let (target, name, export) = match target {
            Target::Computed => return Err(ComputedReceiver),
            Target::Unsupported => return Err(UnsupportedReceiver),
            Target::Direct(name) => (source, name, require_export),
            Target::Qualified { receiver, name } => {
                let paths = common
                    .get(receiver)
                    .or_else(|| self.common.get(receiver))
                    .ok_or(UnknownReceiver)?;
                let id = paths.unique()?;
                let m = match edits.get(id) {
                    Some(next) => next.as_ref(),
                    None => self.modules.get(id),
                }
                .ok_or(UnknownReceiver)?;
                (m, name, true)
            }
        };
        let d = target
            .facts
            .definitions
            .get(name)
            .ok_or(UnknownTarget)?
            .as_ref()
            .ok_or(AmbiguousTarget)?;
        if export && !d.exported {
            return Err(NotExported);
        }
        Ok(Symbol {
            origin: target.origin.clone(),
            line: d.line,
        })
    }

    /// One writer. Resolve against an overlay before making any visible changes.
    /// A rejected batch never changes the live maps or their revision.
    pub fn apply(
        &mut self,
        expected: Revision,
        mut edits: Changes,
        mut active: impl FnMut() -> bool,
    ) -> Result<Update, Error> {
        self.guard(expected)?;
        check(&mut active)?;
        if edits.len() > self.limits.modules.saturating_mul(2) {
            return Err(Error::Capacity);
        }
        let generation = expected.generation.checked_add(1).ok_or(Error::Capacity)?;
        let mut cost = self.cost;
        let mut modules = self.modules.len();
        let mut dirty = BTreeSet::new();
        let mut common = Reverse::new();
        for (path, next) in &edits {
            check(&mut active)?;
            let old = self.modules.get(path).map(|m| &m.facts);
            if path.is_empty() || (old.is_none() && next.is_none()) {
                return Err(Error::BadDelta);
            }
            if let (Some(prior), Some(new)) = (old, next) {
                if prior.digest == new.digest && prior != new {
                    return Err(Error::BadDelta);
                }
            }
            if old == next.as_ref() {
                continue;
            }
            if let Some(prior) = old {
                cost -= prior.cost();
                modules -= 1;
            }
            if let Some(new) = next {
                if new.cost() > self.limits.facts {
                    return Err(Error::Capacity);
                }
                cost = cost.checked_add(new.cost()).ok_or(Error::Capacity)?;
                modules += 1;
                dirty.insert(path.clone());
            }
            for (module, insert) in [(old, false), (next.as_ref(), true)] {
                if let Some(name) = module.and_then(|m| m.common.as_ref()) {
                    let paths = common
                        .entry(name.clone())
                        .or_insert_with(|| self.common.get(name).cloned().unwrap_or_default());
                    if insert {
                        paths.insert(path.clone());
                    } else {
                        paths.remove(path);
                    }
                }
            }
        }
        if cost > self.limits.facts || modules > self.limits.modules {
            return Err(Error::Capacity);
        }
        edits.retain(|p, n| self.modules.get(p).map(|m| &m.facts) != n.as_ref());
        // One immutable identity per revision of a module, shared by all
        // incoming calls. No per-site digest copy or symbol hash table.
        let edits: Overlay = edits
            .into_iter()
            .map(|(path, next)| {
                let indexed = next.map(|facts| Indexed {
                    bindings: Box::default(),
                    origin: Arc::new(Origin {
                        module: path.clone(),
                        digest: facts.digest,
                    }),
                    facts,
                });
                (path, indexed)
            })
            .collect();
        for name in common.keys() {
            if let Some(paths) = self.readers.get(name) {
                for p in paths.iter() {
                    check(&mut active)?;
                    if !matches!(edits.get(p), Some(None)) {
                        dirty.insert(p.clone());
                    }
                }
            }
        }
        let mut results = Vec::with_capacity(dirty.len());
        let mut sites = 0;
        let mut reused_bindings = 0;
        for path in dirty {
            check(&mut active)?;
            let (source, unchanged) = match edits.get(&path) {
                Some(next) => (next.as_ref(), false),
                None => (self.modules.get(&path), true),
            };
            let source = source.ok_or(Error::BadDelta)?;
            let mut bindings = Vec::with_capacity(source.facts.sites.len());
            for (ordinal, site) in source.facts.sites.iter().enumerate() {
                if ordinal % 256 == 0 {
                    check(&mut active)?;
                }
                // An unchanged caller can only be affected at sites naming
                // a changed provider, including deleted and ambiguous ones.
                if unchanged
                    && !matches!(&site.target, Target::Qualified {receiver,..} if common.contains_key(receiver))
                {
                    bindings.push(source.bindings[ordinal].clone());
                    reused_bindings += 1;
                    continue;
                }
                bindings.push(self.bind(source, &site.target, &edits, &common, false));
            }
            sites += bindings.len();
            results.push((path, bindings.into_boxed_slice()));
        }
        check(&mut active)?;
        let rebound = results.len();
        // All fallible validation and cancellation checks precede this exclusive commit.
        for (path, next) in edits {
            if let Some(old) = self.modules.remove(&path) {
                for receiver in old.facts.receivers() {
                    remove_reverse(&mut self.readers, receiver, &path);
                }
            }
            if let Some(m) = next {
                for receiver in m.facts.receivers() {
                    self.readers
                        .entry(receiver.clone())
                        .or_default()
                        .insert(path.clone());
                }
                self.modules.insert(path, m);
            }
        }
        if self.common.is_empty() {
            self.common = common;
        } else {
            for (k, paths) in common {
                if paths.is_empty() {
                    self.common.remove(&k);
                } else {
                    self.common.insert(k, paths);
                }
            }
        }
        for (k, v) in results {
            self.modules
                .get_mut(&k)
                .expect("dirty module survived commit")
                .bindings = v;
        }
        self.cost = cost;
        self.revision.generation = generation;
        Ok(Update {
            revision: self.revision,
            rebound,
            sites,
            reused_bindings,
        })
    }
}
