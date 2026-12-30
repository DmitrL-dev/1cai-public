//! Lexical procedure/function boundaries for a conservative read-only update.
//! All offsets refer to original UTF-8 (BOM and terminators included).
use super::{declaration_prefix, end_of_body, key, tokenize, Token};
use crate::{edt::identifier, Error};
use std::collections::HashSet;

pub(crate) const LAYOUT: &str = "BSL_UPDATE_LAYOUT";
pub(crate) const LIMIT: &str = "BSL_UPDATE_LIMIT";
const FORMAT: &str = "BSL_UPDATE_FORMAT";

// A closed set of constants prevents source text from reaching corpus reports.
// On wasm32 each constant contains only the existing public error code.
pub(crate) struct Rejection {
    pub code: &'static str,
    #[cfg(not(target_arch = "wasm32"))]
    pub reason: &'static str,
}
type Result<T> = std::result::Result<T, Rejection>;

const fn rejection(code: &'static str, _reason: &'static str) -> Rejection {
    Rejection {
        code,
        #[cfg(not(target_arch = "wasm32"))]
        reason: _reason,
    }
}

const EMPTY_OR_COMMENTS: Rejection = rejection(LAYOUT, "empty_or_comments");
const NO_BODIES: Rejection = rejection(LAYOUT, "no_bodies");
#[cfg(target_arch = "wasm32")]
const DECLARATION: Rejection = rejection(LAYOUT, "declaration");
const BODY_END: Rejection = rejection(LAYOUT, "body_end");
const DUPLICATE_NAME: Rejection = rejection(LAYOUT, "duplicate_name");
const UNMATCHED_DELIMITER: Rejection = rejection(LAYOUT, "unmatched_delimiter");
const ANNOTATION_IN_BODY: Rejection = rejection(LAYOUT, "annotation_in_body");
const PLACEMENT: Rejection = rejection(LAYOUT, "preprocessor_placement");
const CONDITION: Rejection = rejection(LAYOUT, "preprocessor_condition");
const SECTION: Rejection = rejection(LAYOUT, "preprocessor_section");
const UNTERMINATED_LITERAL: Rejection = rejection(LAYOUT, "unterminated_literal");
const MULTILINE_LITERAL: Rejection = rejection(LAYOUT, "multiline_literal");
const INVALID_UTF8: Rejection = rejection(FORMAT, "invalid_utf8");
const NUL_OR_BOM: Rejection = rejection(FORMAT, "nul_or_bom");
const LINE_ENDINGS: Rejection = rejection(FORMAT, "line_endings");
const SOURCE_BYTES: Rejection = rejection(LIMIT, "source_bytes");
const LINES: Rejection = rejection(LIMIT, "lines");
const TOKENS: Rejection = rejection(LIMIT, "tokens");
const BODIES: Rejection = rejection(LIMIT, "bodies");
const PREPROCESSOR_DEPTH: Rejection = rejection(LIMIT, "preprocessor_depth");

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

// Evaluate the native diagnostics only at an existing failed check.
// Keep both the extra source inspection and its labels out of the WASM parser.
macro_rules! declaration_error {
    ($reason:expr) => {{
        #[cfg(target_arch = "wasm32")]
        let error = DECLARATION;
        #[cfg(not(target_arch = "wasm32"))]
        let error = rejection(LAYOUT, $reason);
        error
    }};
}

#[cfg(not(target_arch = "wasm32"))]
enum Expected {
    Name,
    OpenParen,
}

#[cfg(not(target_arch = "wasm32"))]
fn declaration_gap(
    text: &str,
    offsets: &[usize],
    keyword: &Token<'_>,
    next: Option<&Token<'_>>,
    expected: Expected,
) -> &'static str {
    if next.is_some_and(|token| token.text == "#") {
        return "declaration_directive";
    }
    let (token, split) = match (expected, next) {
        (Expected::Name, None) => return "declaration_name_missing",
        (Expected::Name, Some(t)) if t.text == "(" || end_of_body(t.text) => {
            return "declaration_name_missing"
        }
        (Expected::Name, Some(t)) if !t.ident() || !identifier(t.text) => {
            return "declaration_name_invalid"
        }
        (Expected::Name, Some(t)) => (t, "declaration_name_line"),
        (Expected::OpenParen, Some(t)) if t.text == "(" => (t, "declaration_open_line"),
        (Expected::OpenParen, _) => return "declaration_open_missing",
    };
    // The lexer omits comments. The prefix on the first line has already
    // passed placement and can contain only Async, the keyword and a name.
    // Exclude the next token's line so a quoted "//" cannot match here.
    let gap = &text[offsets[keyword.line as usize - 1]..offsets[token.line as usize - 1]];
    if gap.contains("//") {
        "declaration_comment"
    } else {
        split
    }
}

enum Section {
    Region,
    Conditional { seen_else: bool },
}

// Validate the shape of a guard only. Never choose a compilation target.
fn condition(tokens: &[Token<'_>]) -> Result<()> {
    let (last, expr) = tokens.split_last().ok_or(CONDITION)?;
    if !matches!(last.text.to_lowercase().as_str(), "then" | "тогда") {
        return Err(CONDITION);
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
                return Err(CONDITION)
            }
            _ if operand && token.ident() && identifier(token.text) => operand = false,
            _ => return Err(CONDITION),
        }
    }
    if operand || level != 0 {
        return Err(CONDITION);
    }
    Ok(())
}

// A branch may contain whole procedures, or stay within a body. It may
// never enter or leave a body mid-branch. Duplicate names fail in all arms.
fn section(tokens: &[Token<'_>], stack: &mut Vec<(bool, Section)>, in_body: bool) -> Result<()> {
    let (kind, args) = tokens.split_first().ok_or(SECTION)?;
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
                return Err(SECTION);
            };
            if *inside != in_body || *seen_else {
                return Err(SECTION);
            }
            if matches!(kind.text.to_lowercase().as_str(), "else" | "иначе") {
                if !args.is_empty() {
                    return Err(SECTION);
                }
                *seen_else = true;
            } else {
                condition(args)?;
            }
        }
        "endregion" | "конецобласти" | "endif" | "конецесли" if args.is_empty() =>
        {
            let (inside, open) = stack.pop().ok_or(SECTION)?;
            let region = matches!(
                kind.text.to_lowercase().as_str(),
                "endregion" | "конецобласти"
            );
            if inside != in_body || region != matches!(open, Section::Region) {
                return Err(SECTION);
            }
        }
        _ => return Err(SECTION),
    }
    if stack.len() > 64 {
        return Err(PREPROCESSOR_DEPTH);
    }
    Ok(())
}

pub(crate) fn inspect(bytes: &[u8], max_source: usize) -> Result<usize> {
    if bytes.len() > max_source {
        return Err(SOURCE_BYTES);
    }
    let text = simdutf8::basic::from_utf8(bytes).map_err(|_| INVALID_UTF8)?;
    Ok(parse(text)?.bodies.len())
}

pub(crate) fn layout(text: &str) -> std::result::Result<Layout<'_>, &'static str> {
    parse(text).map_err(|e| e.code)
}

fn parse(text: &str) -> Result<Layout<'_>> {
    let raw = text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes();
    if memchr::memchr(0, raw).is_some() || memchr::memmem::find(raw, b"\xef\xbb\xbf").is_some() {
        return Err(NUL_OR_BOM);
    }
    let mut offsets = vec![0];
    let mut crlf = 0;
    for i in memchr::memchr_iter(b'\n', text.as_bytes()) {
        if offsets.len() > 200_000 {
            return Err(LINES);
        }
        if i > 0 && text.as_bytes()[i - 1] == b'\r' {
            crlf += 1;
        }
        offsets.push(i + 1);
    }
    if offsets.len() - usize::from(text.ends_with('\n')) > 200_000 {
        return Err(LINES);
    }
    if crlf != memchr::memchr_iter(b'\r', text.as_bytes()).count()
        || (crlf > 0 && crlf + 1 != offsets.len())
    {
        return Err(LINE_ENDINGS);
    }
    let t = tokenize::<true>(text).map_err(|e| {
        if e == Error::Capacity {
            TOKENS
        } else {
            UNTERMINATED_LITERAL
        }
    })?;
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
            return Err(MULTILINE_LITERAL);
        }
        if matches!(v.text, "(" | ")" | "[" | "]") && v.mate().is_none() {
            return Err(UNMATCHED_DELIMITER);
        }
        match v.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.checked_sub(1).ok_or(UNMATCHED_DELIMITER)?,
            _ => {}
        }
        if v.text == "#" {
            if depth != 0 || !line_start(&t, i) {
                return Err(PLACEMENT);
            }
            skip_until = i + 1;
            while t.get(skip_until).is_some_and(|n| n.line == v.line) {
                if t[skip_until].end != v.line {
                    return Err(PLACEMENT);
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
            return Err(ANNOTATION_IN_BODY);
        }
        if !v.ident() {
            continue;
        }
        if end_of_body(v.text) {
            let (name, function, start) = open.take().ok_or(BODY_END)?;
            if depth != 0 {
                return Err(BODY_END);
            }
            if sections.last().is_some_and(|(inside, _)| *inside) {
                return Err(SECTION);
            }
            if !line_start(&t, i)
                || !line_end(&t, i)
                || v.line < start
                || function
                    != matches!(
                        v.text.to_lowercase().as_str(),
                        "endfunction" | "конецфункции"
                    )
            {
                return Err(BODY_END);
            }
            let pos = |row: u32| offsets.get((row - 1) as usize).copied().ok_or(BODY_END);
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
                return Err(declaration_error!(if depth != 0 {
                    "declaration_depth"
                } else if open.is_some() {
                    "declaration_nested"
                } else {
                    "declaration_start"
                }));
            }
            let id = t
                .get(i + 1)
                .filter(|n| n.line == v.line && n.ident() && identifier(n.text))
                .ok_or_else(|| {
                    declaration_error!(declaration_gap(
                        text,
                        &offsets,
                        v,
                        t.get(i + 1),
                        Expected::Name,
                    ))
                })?;
            if bodies.len() >= 2048 {
                return Err(BODIES);
            }
            if !names.insert(key(id.text)) {
                return Err(DUPLICATE_NAME);
            }
            let paren = t
                .get(i + 2)
                .filter(|n| n.line == v.line && n.text == "(")
                .ok_or_else(|| {
                    declaration_error!(declaration_gap(
                        text,
                        &offsets,
                        v,
                        t.get(i + 2),
                        Expected::OpenParen,
                    ))
                })?;
            let mut last = paren.mate().ok_or(UNMATCHED_DELIMITER)?;
            if !line_end(&t, last) {
                last += 1;
                let export = matches!(t[last].text.to_lowercase().as_str(), "export" | "экспорт");
                if !export || !line_end(&t, last) {
                    return Err(declaration_error!({
                        let extra = last + usize::from(export);
                        if t[extra].text == ";" && line_end(&t, extra) {
                            "declaration_semicolon"
                        } else if export {
                            "declaration_export_tail"
                        } else {
                            "declaration_tail"
                        }
                    }));
                }
            }
            let function = matches!(v.text.to_lowercase().as_str(), "function" | "функция");
            open = Some((id.text, function, t[last].end + 1));
        }
    }
    if open.is_some() {
        return Err(BODY_END);
    }
    if !sections.is_empty() {
        return Err(SECTION);
    }
    if bodies.is_empty() {
        return Err(if t.is_empty() {
            EMPTY_OR_COMMENTS
        } else {
            NO_BODIES
        });
    }
    Ok(Layout {
        text,
        bodies,
        directives,
        crlf: crlf != 0,
    })
}
