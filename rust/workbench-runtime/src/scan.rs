//! Static BSL evidence only. Coordinates are one-based Unicode scalar positions.
use super::{key, Error};
use rentgen_workbench_index::{Call, Declaration, Module, Target};

struct Token<'a> {
    text: &'a str,
    ident: bool,
    line: u32,
    column: u32,
    end: u32,
    pair: Option<usize>,
}
fn lex(source: &str) -> Result<Vec<Token<'_>>, Error> {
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
            ident: c == '_' || c.is_alphabetic(),
            line,
            column: col,
            end: line,
            pair: None,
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
                            break;
                        }
                        col += 1;
                    }
                }
            }
            _ if t.ident => {
                while chars
                    .next_if(|x| x.1 == '_' || x.1.is_alphanumeric())
                    .is_some()
                {
                    col += 1
                }
            }
            '(' | '[' => stack.push(tokens.len()),
            ')' | ']' => {
                if let Some(&open) = stack.last() {
                    if (tokens[open].text == "(") == (c == ')') {
                        t.pair = stack.pop();
                        tokens[open].pair = Some(tokens.len());
                    }
                }
            }
            _ => {}
        }
        if tokens.len() >= 1_000_000 {
            return Err(Error::Capacity);
        }
        t.end = line;
        t.text = &source[offset..chars.peek().map_or(source.len(), |x| base + x.0)];
        tokens.push(t);
    }
    Ok(tokens)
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
// Use the same lexer, parameter matching and declaration rules in both modes.
pub(crate) fn declarations(module: &mut Module, source: &str) -> Result<(), Error> {
    scan::<false>(module, source)
}

fn scan<const CALLS: bool>(module: &mut Module, source: &str) -> Result<(), Error> {
    let ts = lex(source)?;
    let mut body = None;
    // Start of each postfix expression. Never recurse on nested or chained calls.
    let len = if CALLS { ts.len() } else { 0 };
    let mut starts: Vec<usize> = (0..len).collect();
    // Preserve computed evidence through the entire chain, e.g. A().B.C().
    let mut computed = vec![false; len];
    let mut i = 0;
    while i < ts.len() {
        let t = &ts[i];
        let next = |n: usize| ts.get(i + n).map_or("", |x| x.text);
        let at_start = i == 0 || ts[i - 1].end < t.line;
        let after_async = !at_start
            && t.ident
            && next(2) == "("
            && i > 0
            && (i == 1 || ts[i - 2].end < ts[i - 1].line)
            && matches!(ts[i - 1].text.to_lowercase().as_str(), "async" | "асинх");
        if t.ident
            && (at_start || after_async)
            && next(2) == "("
            && ts[i + 1].ident
            && matches!(
                t.text.to_lowercase().as_str(),
                "процедура" | "функция" | "procedure" | "function"
            )
        {
            body = None;
            if let Some(close) = ts[i + 2].pair {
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
            if t.ident
                && matches!(
                    t.text.to_lowercase().as_str(),
                    "конецпроцедуры" | "конецфункции" | "endprocedure" | "endfunction"
                )
            {
                body = None;
            } else if matches!(t.text, ")" | "]") {
                computed[i] = true;
                if let Some(open) = t.pair.filter(|&x| x >= first) {
                    starts[i] = if open > first
                        && (ts[open - 1].ident && !keyword(&ts[open - 1].text.to_lowercase())
                            || matches!(ts[open - 1].text, ")" | "]"))
                    {
                        starts[open - 1]
                    } else {
                        open
                    };
                }
            } else if t.ident {
                if i >= first + 2 && ts[i - 1].text == "." {
                    starts[i] = starts[i - 2];
                    computed[i] = computed[i - 2];
                }
                if next(1) == "(" && !keyword(&t.text.to_lowercase()) {
                    let start = starts[i];
                    let prior = if start > first {
                        ts[start - 1].text.to_lowercase()
                    } else {
                        String::new()
                    };
                    let target = if prior == "." || !ts[start].ident || computed[i] {
                        Target::Computed
                    } else if matches!(prior.as_str(), "новый" | "new") {
                        i += 1;
                        continue;
                    } else if start == i {
                        Target::Direct(key(t.text))
                    } else if i == start + 2 {
                        Target::Qualified {
                            receiver: key(ts[start].text),
                            name: key(t.text),
                        }
                    } else {
                        Target::Unsupported
                    };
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
    Ok(())
}
