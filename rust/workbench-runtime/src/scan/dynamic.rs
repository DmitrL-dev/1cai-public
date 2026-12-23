//! Recognize a closed set of dispatch idioms. Never evaluate source or
//! concatenate fragments. Do not retain literal text in the evidence.
use super::{
    ident_part, ident_start, key, keyword, lex, Dispatch, DispatchKind, Key, Receiver, Token,
};

fn identifier(text: &str) -> Option<Key> {
    let mut chars = text.chars();
    if text.len() > 1024 || !chars.next().is_some_and(ident_start) || !chars.all(ident_part) {
        return None;
    }
    let name = key(text);
    (!keyword(&name)).then_some(name)
}

fn literal<'a>(arg: &[Token<'a>]) -> Option<&'a str> {
    let [s] = arg else { return None };
    s.text.strip_prefix('"')?.strip_suffix('"')
}

// One complete call expression only. Parentheses in quoted arguments are
// skipped by the same lexer as the enclosing module. No recursive expansion.
fn expression(text: &str) -> Option<(Receiver, Key)> {
    if text.len() > 8192 || text.contains(['\r', '\n']) {
        return None;
    }
    let decoded = text.replace("\"\"", "\"");
    let tokens = lex(&decoded).ok()?;
    let mut ts = tokens.as_slice();
    if ts.last()?.text == ";" {
        ts = &ts[..ts.len() - 1];
    }
    let (receiver, i) = if ts.get(1)?.text == "." {
        (Receiver::Named(identifier(ts[0].text)?), 2)
    } else {
        (Receiver::Local, 0)
    };
    let open = ts.get(i + 1)?;
    if open.text != "(" || open.mate()? != ts.len() - 1 {
        return None;
    }
    Some((receiver, identifier(ts[i].text)?))
}

fn args<'a, 's>(tokens: &'s [Token<'a>], open: usize) -> Vec<&'s [Token<'a>]> {
    let Some(end) = tokens[open].mate() else {
        return vec![];
    };
    let mut result = Vec::new();
    let mut i = open + 1;
    let mut start = i;
    while i < end {
        match tokens[i].text {
            "(" | "[" => match tokens[i].mate() {
                Some(j) if j < end => i = j,
                _ => return vec![],
            },
            "," => {
                result.push(&tokens[start..i]);
                if result.len() == 5 {
                    return result;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    result.push(&tokens[start..end]);
    result
}

fn handler_receiver(arg: &[Token<'_>]) -> Receiver {
    if let [t] = arg {
        if !t.ident() || t.text.len() > 64 {
            return Receiver::Unknown;
        }
        if matches!(
            &*key(t.text),
            "этотобъект" | "thisobject" | "этаформа" | "thisform"
        ) {
            return Receiver::ThisObject;
        }
    }
    Receiver::Unknown
}

pub(super) fn observe(
    ts: &[Token<'_>],
    i: usize,
    first: usize,
    start: usize,
    method: &str,
    output: &mut Vec<Dispatch>,
) -> bool {
    use DispatchKind::*;
    let kind = if start != i {
        if i != start + 2
            || !ts[start].ident()
            || !matches!(method, "выполнить" | "execute")
            || !matches!(&*key(ts[start].text), "фоновыезадания" | "backgroundjobs")
        {
            return false;
        }
        BackgroundJob
    } else {
        match method {
            "выполнить" | "execute" => Execute,
            "вычислить" | "eval" => Eval,
            "подключитьобработчикожидания" | "attachidlehandler" => {
                IdleHandler
            }
            "описаниеоповещения" | "notifydescription" | "notificationdescription"
                if i > first && matches!(&*key(ts[i - 1].text), "новый" | "new") =>
            {
                Notification
            }
            _ => return false,
        }
    };
    if start > first && ts[start - 1].text == "." {
        return false;
    }
    let arguments = args(ts, i + 1);
    let mut record = |kind, receiver, name| {
        output.push(Dispatch {
            line: ts[i].line,
            column: ts[i].column,
            kind,
            receiver,
            name,
        })
    };
    let value = arguments.first().and_then(|a| literal(a));
    match kind {
        BackgroundJob => {
            let target = value
                .and_then(|text| text.split_once('.'))
                .and_then(|(m, n)| Some((identifier(m)?, identifier(n)?)));
            if let Some((m, n)) = target {
                record(kind, Receiver::Named(m), Some(n));
            } else {
                record(kind, Receiver::Unknown, None);
            }
        }
        Execute | Eval => {
            let candidate = value.filter(|_| arguments.len() == 1).and_then(expression);
            if let Some((receiver, name)) = candidate {
                record(kind, receiver, Some(name));
            } else {
                record(kind, Receiver::Unknown, None);
            }
        }
        Notification => {
            let receiver = |n: usize| {
                arguments
                    .get(n)
                    .map_or(Receiver::Unknown, |a| handler_receiver(a))
            };
            record(kind, receiver(1), value.and_then(identifier));
            if let Some(arg) = arguments.get(3).filter(|a| !a.is_empty()) {
                record(ErrorHandler, receiver(4), literal(arg).and_then(identifier));
            }
        }
        IdleHandler => record(kind, Receiver::Local, value.and_then(identifier)),
        _ => unreachable!(),
    }
    true
}
