//! Lexical procedure/function boundaries for a conservative read-only update.
//! All offsets refer to original UTF-8 (BOM and terminators included).
use super::{declaration_prefix, end_of_body, key, tokenize, Token};
use crate::{edt::identifier, Error};
use std::collections::HashSet;

pub(crate) const LAYOUT: &str = "BSL_UPDATE_LAYOUT";
pub(crate) const LIMIT: &str = "BSL_UPDATE_LIMIT";
const FORMAT: &str = "BSL_UPDATE_FORMAT";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Debug)]
pub(crate) struct Body<'a> {
    pub name: &'a str,
    pub bytes: [usize; 2],
    pub lines: [u32; 2],
}

pub(crate) struct Layout<'a> {
    pub text: &'a str,
    pub bodies: Vec<Body<'a>>,
    // Directives outside bodies already belong to the byte-exact gaps.
    directives: Vec<(usize, &'a str)>,
    crlf: bool,
}

impl Layout<'_> {
    pub fn body(&self, i: usize) -> &str {
        let [start, end] = self.bodies[i].bytes;
        &self.text[start..end]
    }

    pub fn gap(&self, i: usize) -> &str {
        let start = if i == 0 {
            0
        } else {
            self.bodies[i - 1].bytes[1]
        };
        let end = self.bodies.get(i).map_or(self.text.len(), |b| b.bytes[0]);
        &self.text[start..end]
    }

    /// Exact gaps also cover signatures, annotations, end keywords and module statements.
    pub fn same_envelope(&self, other: &Self) -> bool {
        self.crlf == other.crlf
            && self.directives == other.directives
            && self.bodies.len() == other.bodies.len()
            && self
                .bodies
                .iter()
                .zip(&other.bodies)
                .all(|(a, b)| a.name == b.name)
            && (0..=self.bodies.len()).all(|i| self.gap(i) == other.gap(i))
    }
}

fn line_start(t: &[Token<'_>], i: usize) -> bool {
    i == 0 || t[i - 1].end < t[i].line
}
fn line_end(t: &[Token<'_>], i: usize) -> bool {
    t.get(i + 1).is_none_or(|v| v.line > t[i].end)
}

enum Section {
    Region,
    Conditional { seen_else: bool },
}

// Validate the shape of a guard only. Never choose a compilation target.
fn condition(tokens: &[Token<'_>]) -> Result<()> {
    let (last, expr) = tokens.split_last().ok_or(LAYOUT)?;
    if !matches!(last.text.to_lowercase().as_str(), "then" | "тогда") {
        return Err(LAYOUT);
    }
    let mut operand = true;
    let mut level = 0usize;
    for token in expr {
        let folded = token.text.to_lowercase();
        match folded.as_str() {
            "(" if operand => level += 1,
            ")" if !operand && level > 0 => level -= 1,
            "and" | "и" | "or" | "или" if !operand => operand = true,
            "not" | "не" if operand => {}
            "and" | "и" | "or" | "или" | "then" | "тогда" | "else" | "иначе" | "if" | "если"
            | "endif" | "конецесли" | "elsif" | "elseif" | "иначеесли" => {
                return Err(LAYOUT)
            }
            _ if operand && token.ident() && identifier(token.text) => operand = false,
            _ => return Err(LAYOUT),
        }
    }
    if operand || level != 0 {
        return Err(LAYOUT);
    }
    Ok(())
}

// A branch may contain whole procedures, or stay within a body. It may
// never enter or leave a body mid-branch. Duplicate names fail in all arms.
fn section(tokens: &[Token<'_>], stack: &mut Vec<(bool, Section)>, in_body: bool) -> Result<()> {
    let (kind, args) = tokens.split_first().ok_or(LAYOUT)?;
    match kind.text.to_lowercase().as_str() {
        "region" | "область" if args.len() == 1 && identifier(args[0].text) => {
            stack.push((in_body, Section::Region))
        }
        "if" | "если" => {
            condition(args)?;
            stack.push((in_body, Section::Conditional { seen_else: false }));
        }
        "else" | "иначе" | "elsif" | "elseif" | "иначеесли" => {
            let Some((inside, Section::Conditional { seen_else })) = stack.last_mut() else {
                return Err(LAYOUT);
            };
            if *inside != in_body || *seen_else {
                return Err(LAYOUT);
            }
            if matches!(kind.text.to_lowercase().as_str(), "else" | "иначе") {
                if !args.is_empty() {
                    return Err(LAYOUT);
                }
                *seen_else = true;
            } else {
                condition(args)?;
            }
        }
        "endregion" | "конецобласти" | "endif" | "конецесли" if args.is_empty() =>
        {
            let (inside, open) = stack.pop().ok_or(LAYOUT)?;
            let region = matches!(
                kind.text.to_lowercase().as_str(),
                "endregion" | "конецобласти"
            );
            if inside != in_body || region != matches!(open, Section::Region) {
                return Err(LAYOUT);
            }
        }
        _ => return Err(LAYOUT),
    }
    if stack.len() > 64 {
        return Err(LIMIT);
    }
    Ok(())
}

pub(crate) fn layout(text: &str) -> Result<Layout<'_>> {
    let raw = text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes();
    if memchr::memchr(0, raw).is_some() || memchr::memmem::find(raw, b"\xef\xbb\xbf").is_some() {
        return Err(FORMAT);
    }
    let mut offsets = vec![0];
    let mut crlf = 0;
    for i in memchr::memchr_iter(b'\n', text.as_bytes()) {
        if offsets.len() > 200_000 {
            return Err(LIMIT);
        }
        if i > 0 && text.as_bytes()[i - 1] == b'\r' {
            crlf += 1;
        }
        offsets.push(i + 1);
    }
    if offsets.len() - usize::from(text.ends_with('\n')) > 200_000 {
        return Err(LIMIT);
    }
    if crlf != memchr::memchr_iter(b'\r', text.as_bytes()).count()
        || (crlf > 0 && crlf + 1 != offsets.len())
    {
        return Err(FORMAT);
    }
    let t =
        tokenize::<true>(text).map_err(|e| if e == Error::Capacity { LIMIT } else { LAYOUT })?;
    let mut names = HashSet::new();
    let mut bodies = Vec::new();
    let mut open = None;
    let mut sections = Vec::new();
    let mut directives = Vec::new();
    let mut skip_until = 0;
    let mut depth = 0usize;
    for (i, v) in t.iter().enumerate() {
        if i < skip_until {
            continue;
        }
        if v.end > v.line
            && (!v.text.starts_with('"')
                || !v
                    .text
                    .split('\n')
                    .skip(1)
                    .all(|line| line.trim_start_matches([' ', '\t']).starts_with('|')))
        {
            return Err(LAYOUT);
        }
        if matches!(v.text, "(" | ")" | "[" | "]") && v.mate().is_none() {
            return Err(LAYOUT);
        }
        match v.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.checked_sub(1).ok_or(LAYOUT)?,
            _ => {}
        }
        if v.text == "#" {
            if depth != 0 || !line_start(&t, i) {
                return Err(LAYOUT);
            }
            skip_until = i + 1;
            while t.get(skip_until).is_some_and(|n| n.line == v.line) {
                if t[skip_until].end != v.line {
                    return Err(LAYOUT);
                }
                skip_until += 1;
            }
            section(&t[i + 1..skip_until], &mut sections, open.is_some())?;
            if open.is_some() {
                let start = offsets[v.line as usize - 1];
                let end = offsets.get(v.line as usize).copied().unwrap_or(text.len());
                directives.push((bodies.len(), &text[start..end]));
            }
            continue;
        }
        if v.text == "&" && open.is_some() {
            return Err(LAYOUT);
        }
        if !v.ident() {
            continue;
        }
        if end_of_body(v.text) {
            let (name, function, start) = open.take().ok_or(LAYOUT)?;
            if depth != 0
                || sections.last().is_some_and(|(inside, _)| *inside)
                || !line_start(&t, i)
                || !line_end(&t, i)
                || v.line < start
                || function
                    != matches!(
                        v.text.to_lowercase().as_str(),
                        "endfunction" | "конецфункции"
                    )
            {
                return Err(LAYOUT);
            }
            let pos = |row: u32| offsets.get((row - 1) as usize).copied().ok_or(LAYOUT);
            bodies.push(Body {
                name,
                bytes: [pos(start)?, pos(v.line)?],
                lines: [start, v.line],
            });
        } else if declaration_prefix(v.text) == Some("") {
            if depth != 0
                || open.is_some()
                || (!line_start(&t, i)
                    && !(line_start(&t, i - 1)
                        && matches!(t[i - 1].text.to_lowercase().as_str(), "async" | "асинх")))
            {
                return Err(LAYOUT);
            }
            let id = t
                .get(i + 1)
                .filter(|n| n.line == v.line && n.ident() && identifier(n.text))
                .ok_or(LAYOUT)?;
            if bodies.len() >= 2048 {
                return Err(LIMIT);
            }
            if !names.insert(key(id.text)) {
                return Err(LAYOUT);
            }
            let paren = t
                .get(i + 2)
                .filter(|n| n.line == v.line && n.text == "(")
                .ok_or(LAYOUT)?;
            let mut last = paren.mate().ok_or(LAYOUT)?;
            if !line_end(&t, last) {
                last += 1;
                if !matches!(t[last].text.to_lowercase().as_str(), "export" | "экспорт")
                    || !line_end(&t, last)
                {
                    return Err(LAYOUT);
                }
            }
            let function = matches!(v.text.to_lowercase().as_str(), "function" | "функция");
            open = Some((id.text, function, t[last].end + 1));
        }
    }
    if open.is_some() || bodies.is_empty() || !sections.is_empty() {
        return Err(LAYOUT);
    }
    Ok(Layout {
        text,
        bodies,
        directives,
        crlf: crlf != 0,
    })
}
