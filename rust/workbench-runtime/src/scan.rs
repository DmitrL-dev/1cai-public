//! BSL evidence. Coordinates are one-based Unicode scalar positions.
use super::{key, Error};
use rentgen_workbench_index::{
    Call, Declaration, Dispatch, DispatchKind, Key, Module, Receiver, Target,
};
use std::collections::HashMap;
pub(crate) mod blocks;
pub(crate) mod constructor;
mod dynamic;

struct Token<'a> {
    text: &'a str,
    line: u32,
    column: u32,
    end: u32,
    pair: u32,
}

impl Token<'_> {
    // A module has at most one million tokens. Only delimiters have a
    // partner, so two out-of-range values also encode the token class.
    const IDENT: u32 = u32::MAX;
    const UNPAIRED: u32 = u32::MAX - 1;
    fn ident(&self) -> bool {
        self.pair == Self::IDENT
    }
    fn mate(&self) -> Option<usize> {
        (self.pair < Self::UNPAIRED).then_some(self.pair as usize)
    }
}

// Avoid repeated Unicode table lookups for each byte pair in Russian BSL.
// Keep the same Unicode rules in the graph and the local name projection.
#[inline]
fn ident_start(c: char) -> bool {
    matches!(c, '_' | 'А'..='я' | 'Ё' | 'ё') || c.is_alphabetic()
}

#[inline]
pub(crate) fn ident_part(c: char) -> bool {
    matches!(c, '_' | 'А'..='я' | 'Ё' | 'ё') || c.is_alphanumeric()
}

fn lex(source: &str) -> Result<Vec<Token<'_>>, Error> {
    tokenize::<false>(source)
}

fn tokenize<const STRICT: bool>(source: &str) -> Result<Vec<Token<'_>>, Error> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut base = 0;
    let mut chars = source.char_indices().peekable();
    let (mut line, mut col) = (1, 1);
    let mut tokens: Vec<Token> = vec![];
    let mut stack = vec![];
    while let Some((offset, c)) = chars.next() {
        let offset = base + offset;
        let mut t = Token {
            text: "",
            line,
            column: col,
            end: line,
            pair: if ident_start(c) {
                Token::IDENT
            } else {
                Token::UNPAIRED
            },
        };
        col += 1;
        match c {
            '\r' | '\n' => {
                if c == '\r' {
                    chars.next_if(|x| x.1 == '\n');
                }
                line += 1;
                col = 1;
                continue;
            }
            c if c.is_whitespace() => continue,
            '/' if chars.peek().is_some_and(|x| x.1 == '/') => {
                // No token can begin inside a comment. Resume at the original
                // byte offset so a lone CR and CRLF also count as one row.
                let tail = &source.as_bytes()[offset + 2..];
                let Some(n) = memchr::memchr2(b'\n', b'\r', tail) else {
                    break;
                };
                base = offset + 2 + n;
                chars = source[base..].char_indices().peekable();
                continue;
            }
            '"' | '\'' => {
                let mut closed = false;
                while let Some((_, ch)) = chars.next() {
                    col += 1;
                    if ch == '\r' || ch == '\n' {
                        if ch == '\r' {
                            chars.next_if(|x| x.1 == '\n');
                        }
                        line += 1;
                        col = 1;
                    }
                    if ch == c {
                        if chars.next_if(|x| x.1 == c).is_none() {
                            closed = true;
                            break;
                        }
                        col += 1;
                    }
                }
                if STRICT && !closed {
                    return Err(Error::BadDelta);
                }
            }
            _ if t.ident() => {
                while chars.next_if(|x| ident_part(x.1)).is_some() {
                    col += 1
                }
            }
            '(' | '[' => stack.push(tokens.len()),
            ')' | ']' => {
                if let Some(&open) = stack.last() {
                    if (tokens[open].text == "(") == (c == ')') {
                        stack.pop();
                        t.pair = open as u32;
                        tokens[open].pair = tokens.len() as u32;
                    }
                }
            }
            _ => {}
        }
        if tokens.len() >= if STRICT { 100_000 } else { 1_000_000 } {
            return Err(Error::Capacity);
        }
        t.end = line;
        t.text = &source[offset..chars.peek().map_or(source.len(), |x| base + x.0)];
        tokens.push(t);
    }
    Ok(tokens)
}

fn end_of_body(s: &str) -> bool {
    s.eq_ignore_ascii_case("endprocedure")
        || s.eq_ignore_ascii_case("endfunction")
        || (s.len() == "конецпроцедуры".len() || s.len() == "конецфункции".len())
            && matches!(s.to_lowercase().as_str(), "конецпроцедуры" | "конецфункции")
}
fn keyword(s: &str) -> bool {
    matches!(
        s,
        "если"
            | "тогда"
            | "иначе"
            | "иначеесли"
            | "конецесли"
            | "для"
            | "каждого"
            | "из"
            | "по"
            | "цикл"
            | "конеццикла"
            | "пока"
            | "попытка"
            | "исключение"
            | "конецпопытки"
            | "возврат"
            | "продолжить"
            | "прервать"
            | "перейти"
            | "новый"
            | "не"
            | "и"
            | "или"
            | "истина"
            | "ложь"
            | "неопределено"
            | "null"
            | "процедура"
            | "функция"
            | "конецпроцедуры"
            | "конецфункции"
            | "экспорт"
            | "знач"
            | "вызватьисключение"
            | "выполнить"
            | "перем"
            | "асинх"
            | "ждать"
            | "if"
            | "then"
            | "else"
            | "elsif"
            | "endif"
            | "for"
            | "each"
            | "in"
            | "to"
            | "do"
            | "enddo"
            | "while"
            | "try"
            | "except"
            | "endtry"
            | "return"
            | "continue"
            | "break"
            | "goto"
            | "new"
            | "not"
            | "and"
            | "or"
            | "true"
            | "false"
            | "undefined"
            | "procedure"
            | "function"
            | "endprocedure"
            | "endfunction"
            | "export"
            | "val"
            | "raise"
            | "execute"
            | "var"
            | "async"
            | "await"
    )
}

pub fn populate(module: &mut Module, source: &str) -> Result<(), Error> {
    scan::<true>(module, source)
}

// Navigation has no consumers for call sites or postfix expression stacks.
// The fast projection is local only. Never use its export flags for binding.
pub(crate) fn declarations(module: &mut Module, source: &str) -> Result<(), Error> {
    if source.len() < 1_000_000 {
        if outline(module, source).is_some() {
            return Ok(());
        }
        module.definitions.clear();
    }
    scan::<false>(module, source)
}

fn scan<const CALLS: bool>(module: &mut Module, source: &str) -> Result<(), Error> {
    let ts = lex(source)?;
    let mut body = None;
    // Start of each postfix expression. Never recurse on nested or chained calls.
    let len = if CALLS { ts.len() } else { 0 };
    let mut starts: Vec<u32> = (0..len as u32).collect();
    let mut names = HashMap::<&str, Key>::new();
    let mut intern = |s| names.entry(s).or_insert_with(|| key(s)).clone();
    // Preserve computed evidence through the entire chain, e.g. A().B.C().
    let mut computed = vec![false; len];
    let mut i = 0;
    while i < ts.len() {
        let t = &ts[i];
        let next = |n: usize| ts.get(i + n).map_or("", |x| x.text);
        let at_start = i == 0 || ts[i - 1].end < t.line;
        let after_async = !at_start
            && t.ident()
            && next(2) == "("
            && i > 0
            && (i == 1 || ts[i - 2].end < ts[i - 1].line)
            && matches!(ts[i - 1].text.to_lowercase().as_str(), "async" | "асинх");
        if t.ident()
            && (at_start || after_async)
            && next(2) == "("
            && ts[i + 1].ident()
            && matches!(
                t.text.to_lowercase().as_str(),
                "процедура" | "функция" | "procedure" | "function"
            )
        {
            body = None;
            if let Some(close) = ts[i + 2].mate() {
                let exported = ts.get(close + 1).is_some_and(|x| {
                    matches!(x.text.to_lowercase().as_str(), "экспорт" | "export")
                });
                module.declare(
                    key(next(1)),
                    Declaration {
                        line: t.line,
                        exported,
                    },
                );
                i = close + 1 + usize::from(exported);
                body = Some(i);
                continue;
            }
        }
        if let Some(first) = body.filter(|_| CALLS) {
            if t.ident() && end_of_body(t.text) {
                body = None;
            } else if matches!(t.text, ")" | "]") {
                computed[i] = true;
                if let Some(open) = t.mate().filter(|&x| x >= first) {
                    starts[i] = if open > first
                        && (ts[open - 1].ident() && !keyword(&ts[open - 1].text.to_lowercase())
                            || matches!(ts[open - 1].text, ")" | "]"))
                    {
                        starts[open - 1]
                    } else {
                        open as u32
                    };
                }
            } else if t.ident() {
                if i >= first + 2 && ts[i - 1].text == "." {
                    starts[i] = starts[i - 2];
                    computed[i] = computed[i - 2];
                }
                if next(1) == "(" {
                    let start = starts[i] as usize;
                    let method = intern(t.text);
                    if dynamic::observe(&ts, i, first, start, &method, &mut module.dynamic)
                        || keyword(&method)
                    {
                        i += 1;
                        continue;
                    }
                    let prior = if start > first {
                        ts[start - 1].text.to_lowercase()
                    } else {
                        String::new()
                    };
                    let target = if prior == "." || !ts[start].ident() || computed[i] {
                        Target::Computed
                    } else if matches!(prior.as_str(), "новый" | "new") {
                        i += 1;
                        continue;
                    } else if start == i {
                        Target::Direct(method.clone())
                    } else if i == start + 2 {
                        Target::Qualified {
                            receiver: intern(ts[start].text),
                            name: method.clone(),
                        }
                    } else {
                        Target::Unsupported
                    };
                    if matches!(target, Target::Computed | Target::Unsupported) {
                        module.dynamic.push(Dispatch {
                            line: t.line,
                            column: t.column,
                            kind: if target == Target::Computed {
                                DispatchKind::Computed
                            } else {
                                DispatchKind::Chained
                            },
                            receiver: Receiver::Unknown,
                            name: Some(method),
                        });
                    }
                    module.sites.push(Call {
                        line: ts[start].line,
                        column: ts[start].column,
                        target,
                    });
                }
            }
        }
        i += 1;
    }
    module.sites.shrink_to_fit();
    module.dynamic.shrink_to_fit();
    Ok(())
}

// The editor needs local names and rows only. Walk statement lines without
// allocating tokens. A signature is published only after the matching ')'
// outside strings and comments. Defer split names and unusual syntax to the
// full lexer, including malformed input that could hide another declaration.
fn outline(module: &mut Module, source: &str) -> Option<()> {
    let mut quote = None;
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut signature = None;
    let mut row = 0;
    rows(source, |line, special| {
        row += 1;
        let mut bytes = line.as_bytes();
        if quote.is_none() && signature.is_none() {
            let mut trimmed = line;
            while matches!(trimmed.as_bytes().first(), Some(b' ' | b'\t')) {
                trimmed = &trimmed[1..];
            }
            // Look at the leading bytes first. Non-ASCII whitespace and
            // unusual indentation must still follow the full lexer's rules.
            let after = match trimmed.as_bytes() {
                [] | [b'/', b'/', ..] => return Some(()),
                [b'a' | b'A' | b'p' | b'P' | b'f' | b'F', ..]
                // UTF-8 first letters of Асинх, Процедура, Функция in both cases.
                | [0xd0, 0x90 | 0xb0 | 0x9f | 0xbf | 0xa4, ..]
                | [0xd1, 0x84, ..] => declaration_prefix(trimmed),
                [0xd0 | 0xd1 | 0x21..=0x7e, ..] => None,
                _ => declaration_prefix(trimmed.trim_start()),
            };
            if let Some(after) = after {
                let (name, params) = after.split_once('(')?;
                let name = name.trim();
                let mut chars = name.chars();
                let first = chars.next()?;
                if !ident_start(first) || !chars.all(ident_part) {
                    return None;
                }
                signature = Some((name, row));
                bytes = params.as_bytes();
            }
        }
        if !special && signature.is_none() {
            return Some(());
        }
        // Opening and closing on adjacent doubled quotes leaves the state
        // unchanged across the line boundary.
        while !bytes.is_empty() {
            if let Some(q) = quote {
                let Some(i) = memchr::memchr(q, bytes) else {
                    break;
                };
                bytes = &bytes[i + 1..];
                quote = None;
                continue;
            }
            let i = memchr::memchr3(b'/', b'\'', b'"', bytes).unwrap_or(bytes.len());
            if let Some((name, line)) = signature {
                for ch in &bytes[..i] {
                    match ch {
                        b')' => {
                            module.declare(
                                key(name),
                                Declaration {
                                    line,
                                    exported: false,
                                },
                            );
                            signature = None;
                            break;
                        }
                        b'(' | b'[' | b']' => return None,
                        _ => (),
                    }
                }
            }
            if i == bytes.len() {
                break;
            }
            match bytes[i] {
                b'/' if bytes.get(i + 1) == Some(&b'/') => break,
                b'/' => (),
                q => quote = Some(q),
            }
            bytes = &bytes[i + 1..];
        }
        Some(())
    })?;
    signature.is_none().then_some(())
}

#[inline]
pub(crate) fn declaration_prefix(line: &str) -> Option<&str> {
    let first = line.chars().next()?;
    let word = match first {
        'p' | 'P' => "procedure",
        'f' | 'F' => "function",
        'a' | 'A' => "async",
        'п' | 'П' => "процедура",
        'ф' | 'Ф' => "функция",
        'а' | 'А' => "асинх",
        _ => return None,
    };
    let (prefix, tail) = line.split_at_checked(word.len())?;
    if !prefix
        .chars()
        .map(|c| match c {
            'А'..='Я' => char::from_u32(c as u32 + 32).unwrap(),
            _ => c.to_ascii_lowercase(),
        })
        .eq(word.chars())
    {
        return None;
    }
    if tail.starts_with(ident_part) {
        return None;
    }
    if matches!(word, "async" | "асинх") {
        let rest = tail.trim_start();
        // Do not recurse into a chain of invalid async prefixes.
        if rest.starts_with(['a', 'A', 'а', 'А']) {
            return None;
        }
        return declaration_prefix(rest);
    }
    Some(tail)
}

// Return each original line and whether it may contain a comment or a
// string delimiter. The scalar build conservatively examines every line.
#[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
pub(crate) fn rows<'a>(
    text: &'a str,
    mut row: impl FnMut(&'a str, bool) -> Option<()>,
) -> Option<()> {
    let mut rest = text;
    while !rest.is_empty() {
        let end = memchr::memchr2(b'\r', b'\n', rest.as_bytes()).unwrap_or(rest.len());
        row(&rest[..end], true)?;
        rest = &rest[end..];
        rest = rest.strip_prefix('\r').unwrap_or(rest);
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    Some(())
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
fn rows<'a>(text: &'a str, mut row: impl FnMut(&'a str, bool) -> Option<()>) -> Option<()> {
    use std::arch::wasm32::*;
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut special = false;
    let (chunks, tail) = bytes.as_chunks::<16>();
    let mut last_cr = 0;
    for (n, b) in chunks.iter().enumerate() {
        let v = i64x2(
            i64::from_le_bytes(b[..8].try_into().unwrap()),
            i64::from_le_bytes(b[8..].try_into().unwrap()),
        );
        let eq = |x| u8x16_eq(v, u8x16_splat(x));
        // Collapse CRLF in the mask, including a pair split across vectors.
        let cr = u8x16_bitmask(eq(b'\r'));
        let lf = u8x16_bitmask(eq(b'\n'));
        let mut ends = cr | (lf & !((cr << 1) | last_cr));
        last_cr = cr >> 15;
        let mut quotes = u8x16_bitmask(v128_or(eq(b'/'), v128_or(eq(b'\''), eq(b'"'))));
        while ends != 0 {
            let bit = ends.trailing_zeros() as usize;
            let end = n * 16 + bit;
            let before = (1 << bit) - 1;
            row(&text[start..end], special || quotes & before != 0)?;
            start =
                end + 1 + usize::from(bytes[end] == b'\r' && bytes.get(end + 1) == Some(&b'\n'));
            special = false;
            quotes &= !before;
            ends &= ends - 1;
        }
        special |= quotes != 0;
    }
    let base = bytes.len() - tail.len();
    for (offset, b) in tail.iter().enumerate() {
        if matches!(b, b'\r' | b'\n') {
            let end = base + offset;
            if *b != b'\n' || end == 0 || bytes[end - 1] != b'\r' {
                row(&text[start..end], true)?;
            }
            start = end + 1;
        }
    }
    if start < bytes.len() {
        row(&text[start..], true)?;
    }
    Some(())
}
