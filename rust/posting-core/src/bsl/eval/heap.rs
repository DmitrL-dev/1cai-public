use super::{limit, runtime, Json, Outcome, MAX_DEPTH, MAX_ITEMS};

// Count objects and stored elements, including the imported input. Text values
// borrow from the parsed source or input for the duration of this execution.
const MAX_SLOTS: usize = 65_536;
const MAX_TEXT_BYTES: usize = 4096;
const MAX_FIELD_BYTES: usize = 128;
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Val<'a> {
    Undefined,
    Bool(bool),
    Number(i64),
    Text(&'a str),
    Object(usize),
}

impl<'a> Val<'a> {
    pub(super) fn text(text: &'a str, line: usize) -> Outcome<Self> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(limit(line));
        }
        Ok(Self::Text(text))
    }

    pub(super) fn boolean(self, line: usize) -> Outcome<bool> {
        match self {
            Self::Bool(b) => Ok(b),
            _ => Err(runtime(line)),
        }
    }

    fn id(self, line: usize) -> Outcome<usize> {
        match self {
            Self::Object(id) => Ok(id),
            _ => Err(runtime(line)),
        }
    }
}

struct Field<'a> {
    spelling: &'a str,
    folded: String,
    value: Val<'a>,
}

enum Object<'a> {
    Array(Vec<Val<'a>>),
    Map(Vec<(&'a str, Val<'a>)>),
    Record(Vec<Field<'a>>),
}

// Only indices are stored in objects. Dropping an execution releases even
// mutually referencing objects, without recursive destructors.
pub(super) struct Heap<'a> {
    objects: Vec<Object<'a>>,
    remaining: usize,
}

impl<'a> Heap<'a> {
    pub(super) fn new() -> Self {
        Self {
            objects: Vec::new(),
            remaining: MAX_SLOTS,
        }
    }

    fn reserve(&mut self, count: usize, line: usize) -> Outcome<()> {
        self.remaining = self
            .remaining
            .checked_sub(count)
            .ok_or_else(|| limit(line))?;
        Ok(())
    }

    fn allocate(&mut self, object: Object<'a>, line: usize) -> Outcome<Val<'a>> {
        self.reserve(1, line)?;
        let id = self.objects.len();
        self.objects.push(object);
        Ok(Val::Object(id))
    }

    fn record(
        &mut self,
        pairs: impl IntoIterator<Item = (&'a str, Val<'a>)>,
        line: usize,
    ) -> Outcome<Val<'a>> {
        let mut fields = Vec::<Field>::new();
        for (spelling, value) in pairs {
            if fields.len() == MAX_ITEMS || spelling.len() > MAX_FIELD_BYTES {
                return Err(limit(line));
            }
            self.reserve(1, line)?;
            let folded = spelling.to_lowercase();
            if spelling.is_empty() || fields.iter().any(|f| f.folded == folded) {
                return Err(runtime(line));
            }
            fields.push(Field {
                spelling,
                folded,
                value,
            });
        }
        self.allocate(Object::Record(fields), line)
    }

    pub(super) fn import(&mut self, json: &'a Json, line: usize, depth: usize) -> Outcome<Val<'a>> {
        if depth > MAX_DEPTH {
            return Err(limit(line));
        }
        match json {
            Json::Null => Ok(Val::Undefined),
            Json::Bool(b) => Ok(Val::Bool(*b)),
            Json::Number(n) => n.as_i64().map(Val::Number).ok_or_else(|| runtime(line)),
            Json::String(text) => Val::text(text, line),
            Json::Array(items) => {
                if items.len() > MAX_ITEMS {
                    return Err(limit(line));
                }
                self.reserve(items.len(), line)?;
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.import(item, line, depth + 1)?);
                }
                self.allocate(Object::Array(values), line)
            }
            Json::Object(fields) => {
                if fields.len() > MAX_ITEMS {
                    return Err(limit(line));
                }
                let mut pairs = Vec::with_capacity(fields.len());
                for (name, item) in fields {
                    pairs.push((name.as_str(), self.import(item, line, depth + 1)?));
                }
                self.record(pairs, line)
            }
        }
    }

    pub(super) fn construct(
        &mut self,
        kind: &str,
        args: &[Val<'a>],
        line: usize,
    ) -> Outcome<Val<'a>> {
        match (kind, args) {
            ("массив", []) => self.allocate(Object::Array(Vec::new()), line),
            ("соответствие", []) => self.allocate(Object::Map(Vec::new()), line),
            ("структура", [Val::Text(names), values @ ..]) => {
                let names = (*names).split(',').map(str::trim);
                if names.clone().count() != values.len() {
                    return Err(runtime(line));
                }
                self.record(names.zip(values.iter().copied()), line)
            }
            _ => Err(runtime(line)),
        }
    }

    pub(super) fn field(&self, base: Val<'a>, name: &str, line: usize) -> Outcome<Val<'a>> {
        let Object::Record(fields) = &self.objects[base.id(line)?] else {
            return Err(runtime(line));
        };
        fields
            .iter()
            .find(|f| f.folded == name)
            .map(|f| f.value)
            .ok_or_else(|| runtime(line))
    }

    pub(super) fn set_field(
        &mut self,
        base: Val<'a>,
        name: &str,
        value: Val<'a>,
        line: usize,
    ) -> Outcome<()> {
        let Object::Record(fields) = &mut self.objects[base.id(line)?] else {
            return Err(runtime(line));
        };
        let field = fields
            .iter_mut()
            .find(|f| f.folded == name)
            .ok_or_else(|| runtime(line))?;
        field.value = value;
        Ok(())
    }

    pub(super) fn lookup(&self, base: Val<'a>, key: Val<'a>, line: usize) -> Outcome<Val<'a>> {
        let (Object::Map(pairs), Val::Text(key)) = (&self.objects[base.id(line)?], key) else {
            return Err(runtime(line));
        };
        Ok(pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(Val::Undefined, |(_, v)| *v))
    }

    pub(super) fn mutate(
        &mut self,
        base: Val<'a>,
        method: &str,
        args: &[Val<'a>],
        line: usize,
    ) -> Outcome<()> {
        self.reserve(1, line)?;
        match (&mut self.objects[base.id(line)?], method, args) {
            (Object::Array(items), "добавить", [value]) => {
                if items.len() == MAX_ITEMS {
                    return Err(limit(line));
                }
                items.push(*value);
            }
            (Object::Map(items), "вставить", [Val::Text(key), value]) => {
                if let Some((_, old)) = items.iter_mut().find(|(k, _)| k == key) {
                    *old = *value;
                } else if items.len() == MAX_ITEMS {
                    return Err(limit(line));
                } else {
                    items.push((*key, *value));
                }
            }
            _ => return Err(runtime(line)),
        }
        Ok(())
    }

    pub(super) fn len(&self, base: Val<'a>, line: usize) -> Outcome<usize> {
        match &self.objects[base.id(line)?] {
            Object::Array(items) => Ok(items.len()),
            Object::Map(items) => Ok(items.len()),
            Object::Record(_) => Err(runtime(line)),
        }
    }

    pub(super) fn item(&mut self, base: Val<'a>, index: usize, line: usize) -> Outcome<Val<'a>> {
        match &self.objects[base.id(line)?] {
            Object::Array(items) => Ok(items[index]),
            Object::Map(items) => {
                let (key, value) = items[index];
                self.record([("Ключ", Val::Text(key)), ("Значение", value)], line)
            }
            Object::Record(_) => Err(runtime(line)),
        }
    }

    pub(super) fn export(&self, value: Val<'a>, line: usize) -> Outcome<Json> {
        let mut output = Output {
            line,
            path: Vec::new(),
            bytes: MAX_OUTPUT_BYTES,
            nodes: MAX_SLOTS,
        };
        output.visit(self, value)
    }
}

// Aliases may expand exponentially in JSON. Charge every occurrence before
// copying and track only the current path so non-cyclic sharing is legal.
struct Output {
    line: usize,
    path: Vec<usize>,
    bytes: usize,
    nodes: usize,
}

impl Output {
    fn charge(&mut self, bytes: usize) -> Outcome<()> {
        self.bytes = self
            .bytes
            .checked_sub(bytes)
            .ok_or_else(|| limit(self.line))?;
        Ok(())
    }

    fn string(&mut self, text: &str) -> Outcome<String> {
        let escapes = text
            .bytes()
            .filter(|&b| matches!(b, 0..=31 | b'"' | b'\\'))
            .count();
        self.charge(3 + text.len() + escapes * 5)?;
        Ok(text.to_owned())
    }

    fn visit<'a>(&mut self, heap: &Heap<'a>, value: Val<'a>) -> Outcome<Json> {
        if self.nodes == 0 || self.path.len() > MAX_DEPTH {
            return Err(limit(self.line));
        }
        self.nodes -= 1;
        // Conservative compact JSON bound including separators.
        self.charge(match value {
            Val::Number(_) => 21,
            Val::Bool(_) | Val::Undefined => 6,
            _ => 3,
        })?;
        let id = match value {
            Val::Undefined => return Ok(Json::Null),
            Val::Bool(b) => return Ok(Json::Bool(b)),
            Val::Number(n) => return Ok(Json::from(n)),
            Val::Text(s) => return self.string(s).map(Json::String),
            Val::Object(id) => id,
        };
        if self.path.contains(&id) {
            return Err(runtime(self.line));
        }
        self.path.push(id);
        let result = match &heap.objects[id] {
            Object::Array(values) => {
                let mut array = Vec::new();
                for value in values {
                    array.push(self.visit(heap, *value)?);
                }
                Json::Array(array)
            }
            Object::Record(fields) => {
                let mut result = serde_json::Map::new();
                for field in fields {
                    result.insert(self.string(field.spelling)?, self.visit(heap, field.value)?);
                }
                Json::Object(result)
            }
            Object::Map(pairs) => {
                let mut result = serde_json::Map::new();
                for (key, value) in pairs {
                    result.insert(self.string(key)?, self.visit(heap, *value)?);
                }
                Json::Object(result)
            }
        };
        self.path.pop();
        Ok(result)
    }
}
