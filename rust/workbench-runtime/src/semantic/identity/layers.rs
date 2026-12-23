//! Check the other explicitly selected layers during the same source read.
//! A module already present in the target, or still declared in the old
//! layer under another name, is not an exclusive transfer.
use super::*;

struct Other<'a> {
    id: &'a str,
    ids: HashSet<[u8; 16]>,
}

struct Guard<'a, C> {
    source: &'a mut C,
    others: Vec<Other<'a>>,
    budget: Budget,
}

#[derive(Default)]
struct Budget {
    count: usize,
    bytes: usize,
    ids: usize,
    mdo: Option<bool>,
    edt: bool,
}

impl Budget {
    fn inspect(&mut self, layer: &mut Other<'_>, name: &str, bytes: &[u8]) -> Result<()> {
        let Some((kind, label, mdo)) = candidate(name)? else {
            return Ok(());
        };
        if *self.mdo.get_or_insert(mdo) != mdo {
            return Err(Failure::InvalidSource);
        }
        self.count += 1;
        self.bytes = self.bytes.checked_add(bytes.len()).ok_or(Failure::Limit)?;
        if self.count > MAX_DESCRIPTORS
            || (self.edt && self.count > 2048)
            || bytes.len() > XML_LIMIT
            || self.bytes > TOTAL_LIMIT
        {
            return Err(Failure::Limit);
        }
        let doc = Document::parse(bytes, kind, label, mdo)?;
        self.ids = self.ids.checked_add(doc.ids.len()).ok_or(Failure::Limit)?;
        if self.ids > MAX_IDS {
            return Err(Failure::Limit);
        }
        for id in pack(&doc.ids)?.as_chunks::<16>().0 {
            if *id == [0; 16] || !layer.ids.insert(*id) {
                return Err(Failure::InvalidSource);
            }
        }
        Ok(())
    }
}

impl<C: Capture> Capture for Guard<'_, C> {
    fn active(&self) -> bool {
        self.source.active()
    }
    fn authorize(&mut self) -> Result<()> {
        self.source.authorize()
    }
    fn inventory(&mut self) -> Result<Vec<Entry>> {
        self.source.inventory()
    }
    fn finish(&mut self) -> Result<()> {
        self.source.finish()
    }
    fn page_bytes(&self) -> usize {
        self.source.page_bytes()
    }
    fn read(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        self.with_bytes(entry, |raw| Ok(raw.to_owned()))
    }
    fn with_bytes<T: Send>(
        &mut self,
        entry: &Entry,
        inspect: impl FnOnce(&[u8]) -> Result<T> + Send,
    ) -> Result<T> {
        let (layer, name) = entry.path.split_once('/').ok_or(Failure::InvalidSource)?;
        let Some(other) = self.others.iter_mut().find(|x| x.id == layer) else {
            return self.source.with_bytes(entry, inspect);
        };
        let budget = &mut self.budget;
        self.source.with_bytes(entry, |bytes| {
            let value = inspect(bytes)?;
            budget.inspect(other, name, bytes)?;
            Ok(value)
        })
    }
}

impl Request<'_> {
    /// Compare one side against a pinned origin. At most two additional
    /// layers participate, one requested by each branch of the file plan.
    pub fn verify_layer_transfer(
        &self,
        source: &mut impl Capture,
        origin: Option<&Binding>,
        missing: bool,
        destination: Option<&str>,
        layers: &[&str],
    ) -> Result<Option<(Binding, String)>> {
        let (from, _) = self.path.split_once('/').ok_or(Failure::InvalidQuery)?;
        let selected = destination.unwrap_or(from);
        let format = self
            .layers
            .iter()
            .find(|(id, _)| id == from)
            .ok_or(Failure::InvalidSource)?
            .1
            .as_str();
        if layers.is_empty()
            || layers.len() > 2
            || layers.contains(&from)
            || destination.is_some_and(|id| !missing || !layers.contains(&id))
            || origin.is_some_and(|b| {
                b.path != self.path || b.source_format != format || b.project_id != self.project
            })
        {
            return Err(Failure::InvalidQuery);
        }
        let mut others: Vec<Other<'_>> = vec![];
        for &id in layers.iter().chain(std::iter::once(&from)) {
            if !self.layers.iter().any(|(key, f)| key == id && f == format) {
                return Err(Failure::InvalidSource);
            }
            if id != selected && !others.iter().any(|s| s.id == id) {
                others.push(Other {
                    id,
                    ids: HashSet::new(),
                });
            }
        }
        let mut guard = Guard {
            source,
            others,
            budget: Budget {
                edt: format == "edt",
                ..Budget::default()
            },
        };
        let side = if missing {
            self.locate_in_layer(
                origin.ok_or(Failure::InvalidQuery)?,
                &mut guard,
                destination,
            )?
        } else {
            let reply = self.verify_inputs(&mut guard)?;
            Some((reply.identity, reply.module_input_id))
        };
        if destination.is_some() && side.is_none() {
            return Err(Failure::InvalidSource);
        }
        let reference = origin
            .or_else(|| side.as_ref().map(|(b, _)| b))
            .ok_or(Failure::InvalidSource)?;
        let uuid: [u8; 16] = pack(std::slice::from_ref(&reference.object.uuid))?
            .try_into()
            .map_err(|_| Failure::InvalidSource)?;
        if guard
            .budget
            .mdo
            .is_some_and(|m| m != (reference.encoding == "mdo"))
            || guard.others.iter().any(|layer| layer.ids.contains(&uuid))
        {
            return Err(Failure::InvalidSource);
        }
        Ok(side)
    }
}
