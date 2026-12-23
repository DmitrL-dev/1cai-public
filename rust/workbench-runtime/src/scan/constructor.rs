//! Local hints for a call following a dynamic constructor. No execution or global scan.
use super::{key, keyword, tokenize, Error, Token};
use crate::{digest, edt::identifier};

/// Candidate type names are borrowed from the admitted source and never
/// persisted. A type name cannot prove a package, class or method binding.
#[derive(Debug, PartialEq, Eq)]
pub struct ConstructorHint<'a> {
    pub receiver: &'a str,
    pub method: &'a str,
    pub candidates: Vec<TypeLiteral<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TypeLiteral<'a> {
    pub name: &'a str,
    pub line: u32,
    pub column: u32,
}

fn word(t: &Token<'_>, ru: &str, en: &str) -> bool {
    t.ident() && (t.text.eq_ignore_ascii_case(en) || key(t.text).as_ref() == ru)
}

fn name(t: &Token<'_>) -> bool {
    t.ident() && identifier(t.text) && !keyword(&key(t.text))
}

fn literal<'a>(t: &Token<'a>) -> Option<TypeLiteral<'a>> {
    let value = t.text.strip_prefix('"')?.strip_suffix('"')?;
    if value.len() > 1024 || !value.split('.').all(identifier) {
        return None;
    }
    Some(TypeLiteral {
        name: value,
        line: t.line,
        column: t.column,
    })
}

fn infer<'a>(tokens: &[Token<'a>], at: usize) -> Option<ConstructorHint<'a>> {
    let method = tokens.get(at)?;
    let args = tokens.get(at + 1)?;
    if !name(method) || args.text != "(" || tokens.get(args.mate()? + 1)?.text != ";" {
        return None;
    }
    let [prefix @ .., object, eq, new, open, arg, close, semi, receiver, dot] = &tokens[..at]
    else {
        return None;
    };
    if !name(object)
        || !name(receiver)
        || key(object.text) != key(receiver.text)
        || eq.text != "="
        || !word(new, "новый", "new")
        || open.text != "("
        || close.text != ")"
        || semi.text != ";"
        || dot.text != "."
        || prefix.last().is_some_and(|t| t.text == ".")
    {
        return None;
    }
    let candidates = if let Some(direct) = literal(arg) {
        vec![direct]
    } else {
        // Both assignments must be adjacent to their branch boundaries.
        // Never merge fragments, skip statements or follow an unknown write.
        let [.., start, condition, then, left, eq1, a, end1, otherwise, right, eq2, b, end2, end, stop] =
            prefix
        else {
            return None;
        };
        if !name(arg)
            || !word(start, "если", "if")
            || !name(condition)
            || !word(then, "тогда", "then")
            || !word(otherwise, "иначе", "else")
            || !word(end, "конецесли", "endif")
            || ![left, right]
                .iter()
                .all(|t| name(t) && key(t.text) == key(arg.text))
            || eq1.text != "="
            || eq2.text != "="
            || [end1, end2, stop].iter().any(|t| t.text != ";")
        {
            return None;
        }
        vec![literal(a)?, literal(b)?]
    };
    Some(ConstructorHint {
        receiver: receiver.text,
        method: method.text,
        candidates,
    })
}

/// Inspect only a requested method at one-based Unicode scalar coordinates.
/// Unsupported syntax yields no hint. A revoked selection or stale hash fails.
pub fn constructor_hint(
    source: &str,
    expected: [u8; 32],
    line: u32,
    column: u32,
    mut active: impl FnMut() -> bool,
) -> Result<Option<ConstructorHint<'_>>, Error> {
    if !active() {
        return Err(Error::Cancelled);
    }
    if source.len() > 1 << 20 {
        return Err(Error::Capacity);
    }
    if digest(source.as_bytes()) != expected {
        return Err(Error::Stale);
    }
    if line == 0 || column == 0 {
        return Err(Error::BadDelta);
    }
    let tokens = tokenize::<true>(source)?;
    let result = tokens
        .iter()
        .position(|t| t.line == line && t.column == column)
        .and_then(|at| infer(&tokens, at));
    if !active() {
        return Err(Error::Cancelled);
    }
    Ok(result)
}
