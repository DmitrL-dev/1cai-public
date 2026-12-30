//! Closed grammar for reading the two views of the expense register.
const MAX_BYTES: usize = 4096;
const MAX_TOKENS: usize = 128;
const SYNTAX: &str = "INVALID_QUERY_SYNTAX";
const TOO_LARGE: &str = "QUERY_TOO_LARGE";
const DUPLICATE: &str = "DUPLICATE_QUERY_FIELD";
const PARAMETER: &str = "INVALID_QUERY_PARAMETER";
const OPERATOR: &str = "INVALID_QUERY_OPERATOR";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Table {
    Turnovers,
    Movements,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum Field {
    Sku,
    Opening,
    Issued,
    Returned,
    Closing,
    Step,
    Document,
    Revision,
    Action,
    Delta,
    Origin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Plan {
    pub(super) table: Table,
    pub(super) columns: Vec<Field>,
    pub(super) filters: Vec<(Field, Op)>,
    /// True means descending order.
    pub(super) order: Vec<(Field, bool)>,
}

impl Field {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Sku => "Товар",
            Self::Opening => "НачальныйОстаток",
            Self::Issued => "Расход",
            Self::Returned => "Возврат",
            Self::Closing => "КонечныйОстаток",
            Self::Step => "Шаг",
            Self::Document => "Документ",
            Self::Revision => "Ревизия",
            Self::Action => "Действие",
            Self::Delta => "Количество",
            Self::Origin => "ОтменяетШаг",
        }
    }

    fn comparison(self, token: &str) -> Result<Op, &'static str> {
        let op = match token {
            "=" => Op::Eq,
            "<>" => Op::Ne,
            "<" => Op::Lt,
            "<=" => Op::Le,
            ">" => Op::Gt,
            ">=" => Op::Ge,
            _ => return Err(OPERATOR),
        };
        match self {
            Self::Origin => Err(OPERATOR),
            Self::Sku | Self::Document | Self::Action if !matches!(op, Op::Eq | Op::Ne) => {
                Err(OPERATOR)
            }
            _ => Ok(op),
        }
    }
}

fn letter(c: char) -> bool {
    matches!(c, 'а'..='я' | 'ё')
}

// Borrow tokens from the folded text. Keeping '&' on the name makes a space
// between the two significant, even when the rest of the query is multiline.
fn lex(mut text: &str) -> Result<Vec<&str>, &'static str> {
    let mut tokens = Vec::new();
    loop {
        text = text.trim_start_matches([' ', '\t', '\r', '\n']);
        if text.is_empty() {
            return Ok(tokens);
        }
        if tokens.len() == MAX_TOKENS {
            return Err(TOO_LARGE);
        }
        let tail = if let Some(rest) = text.strip_prefix(',') {
            rest
        } else if let Some(rest) = text.strip_prefix('&') {
            rest.trim_start_matches(letter)
        } else if text.starts_with(letter) {
            text.trim_start_matches(letter)
        } else if text.starts_with(['<', '>', '=', '!']) {
            text.trim_start_matches(['<', '>', '=', '!'])
        } else {
            return Err(SYNTAX);
        };
        tokens.push(&text[..text.len() - tail.len()]);
        text = tail;
    }
}

fn identifier(token: Option<&str>) -> Result<&str, &'static str> {
    let word = token.ok_or(SYNTAX)?;
    if !word.starts_with(letter)
        || matches!(
            word,
            "выбрать" | "из" | "где" | "и" | "упорядочить" | "по" | "возр" | "убыв"
        )
    {
        return Err(SYNTAX);
    }
    Ok(word)
}

pub(super) fn parse(text: &str) -> Result<Plan, &'static str> {
    if text.len() > MAX_BYTES {
        return Err(TOO_LARGE);
    }
    let folded = text.to_lowercase();
    let mut tokens = lex(&folded)?.into_iter().peekable();
    if tokens.next() != Some("выбрать") {
        return Err(SYNTAX);
    }
    let mut names = Vec::new();
    loop {
        names.push(identifier(tokens.next())?);
        if tokens.next_if_eq(&",").is_none() {
            break;
        }
    }
    if tokens.next() != Some("из") {
        return Err(SYNTAX);
    }
    let table = match identifier(tokens.next())? {
        "обороты" => Table::Turnovers,
        "движения" => Table::Movements,
        _ => return Err("UNKNOWN_QUERY_TABLE"),
    };
    let mut columns = Vec::new();
    for name in names {
        let field = table.field(name)?;
        if columns.contains(&field) {
            return Err(DUPLICATE);
        }
        columns.push(field);
    }

    let mut filters = Vec::new();
    if tokens.next_if_eq(&"где").is_some() {
        loop {
            let name = identifier(tokens.next())?;
            let field = table.field(name)?;
            if filters.iter().any(|&(other, _)| field == other) {
                return Err(DUPLICATE);
            }
            let op = field.comparison(tokens.next().ok_or(SYNTAX)?)?;
            if tokens.next().and_then(|s| s.strip_prefix('&')) != Some(name) {
                return Err(PARAMETER);
            }
            filters.push((field, op));
            if tokens.next_if_eq(&"и").is_none() {
                break;
            }
        }
    }
    let mut order = Vec::new();
    if tokens.next_if_eq(&"упорядочить").is_some() {
        if tokens.next() != Some("по") {
            return Err(SYNTAX);
        }
        loop {
            let field = table.field(identifier(tokens.next())?)?;
            if order.iter().any(|&(other, _)| field == other) {
                return Err(DUPLICATE);
            }
            let descending = tokens.next_if_eq(&"убыв").is_some();
            if !descending {
                let _ = tokens.next_if_eq(&"возр");
            }
            order.push((field, descending));
            if tokens.next_if_eq(&",").is_none() {
                break;
            }
        }
    }
    if tokens.next().is_some() {
        return Err(SYNTAX);
    }
    Ok(Plan {
        table,
        columns,
        filters,
        order,
    })
}

#[cfg(test)]
mod tests {
    use super::Field::*;
    use super::*;

    #[test]
    fn preserves_projection_predicates_and_sort_priority() {
        let plan = parse(
            "  ВыБрАтЬ Товар, НачальныйОстаток, Расход, Возврат, КонечныйОстаток\r\n\
             ИЗ обороты\tгде Товар<>&товар И Расход >= &РАСХОД и Возврат < &Возврат\n\
             УПОРЯДОЧИТЬ ПО Расход уБыВ, товар ВОЗР, возврат  ",
        )
        .unwrap();
        assert_eq!(plan.table, Table::Turnovers);
        assert_eq!(plan.columns, [Sku, Opening, Issued, Returned, Closing]);
        assert_eq!(
            plan.filters,
            [(Sku, Op::Ne), (Issued, Op::Ge), (Returned, Op::Lt)]
        );
        assert_eq!(
            plan.order,
            [(Issued, true), (Sku, false), (Returned, false)]
        );
    }

    #[test]
    fn movement_fields_do_not_have_to_be_projected_to_filter_or_sort() {
        let plan = parse(
            "ВЫБРАТЬ Документ,Количество ИЗ Движения ГДЕ Шаг<=&шаг И Ревизия>&Ревизия \
             И Действие=&действие И Товар<>&товар УПОРЯДОЧИТЬ ПО ОтменяетШаг, Шаг УБЫВ",
        )
        .unwrap();
        assert_eq!(plan.table, Table::Movements);
        assert_eq!(plan.columns, [Document, Delta]);
        assert_eq!(
            plan.filters,
            [
                (Step, Op::Le),
                (Revision, Op::Gt),
                (Action, Op::Eq),
                (Sku, Op::Ne)
            ]
        );
        assert_eq!(plan.order, [(Origin, false), (Step, true)]);
        assert_eq!(Origin.name(), "ОтменяетШаг");
    }

    #[test]
    fn numeric_comparisons_and_optional_clauses() {
        let base = "выбрать шаг из движения";
        let plan = parse(base).unwrap();
        assert!(plan.filters.is_empty() && plan.order.is_empty());
        for (op, expected) in [
            ("=", Op::Eq),
            ("<>", Op::Ne),
            ("<", Op::Lt),
            ("<=", Op::Le),
            (">", Op::Gt),
            (">=", Op::Ge),
        ] {
            let plan = parse(&format!("{base} где шаг{op}&шаг")).unwrap();
            assert_eq!(plan.filters, [(Step, expected)]);
        }
    }

    #[test]
    fn rejects_unknown_or_repeated_fields_in_each_clause() {
        assert_eq!(parse("выбрать товар из склад"), Err("UNKNOWN_QUERY_TABLE"));
        for text in [
            "выбрать цена из обороты",
            "выбрать шаг из обороты",
            "выбрать товар из движения где расход=&расход",
            "выбрать товар из обороты упорядочить по документ",
        ] {
            assert_eq!(parse(text), Err("UNKNOWN_QUERY_FIELD"));
        }
        for text in [
            "выбрать товар,ТОВАР из обороты",
            "выбрать товар из движения где шаг>&шаг и Шаг<=&ШАГ",
            "выбрать шаг из движения упорядочить по товар возр, ТОвар убыв",
        ] {
            assert_eq!(parse(text), Err(DUPLICATE));
        }
    }

    #[test]
    fn rejects_unsupported_comparisons_and_mismatched_or_detached_parameters() {
        let base = "выбрать шаг из движения где";
        for predicate in [
            "Товар>&товар",
            "документ<=&документ",
            "действие<&действие",
            "ОтменяетШаг=&отменяетшаг",
            "шаг!=&шаг",
            "шаг==&шаг",
            "шаг=>&шаг",
        ] {
            assert_eq!(parse(&format!("{base} {predicate}")), Err(OPERATOR));
        }
        for parameter in ["", "&", "шаг", "& Шаг", "&\nшаг", "&товар", "&другой"]
        {
            assert_eq!(parse(&format!("{base} шаг={parameter}")), Err(PARAMETER));
        }
    }

    #[test]
    fn rejects_incomplete_clauses_trailing_input_literals_and_foreign_characters() {
        for text in [
            "",
            " \t\r\n",
            "выбрать",
            "выбрать из обороты",
            "выбрать товар, из обороты",
            "выбрать товар обороты",
            "выбрать товар из",
            "выбрать * из обороты",
            "выбрать тoвар из обороты",
            "выбрать\u{a0}товар из обороты",
            "выбрать то\u{200b}вар из обороты",
            "\u{feff}выбрать товар из обороты",
        ] {
            assert_eq!(parse(text), Err(SYNTAX));
        }
        for tail in [
            ";",
            "\0",
            "\u{202e}",
            "лишнее",
            "// текст",
            "/* текст */",
            "-- текст",
            "где",
            "где шаг",
            "где шаг=1",
            "где товар=\"кабель\"",
            "где шаг=&шаг и",
            "где шаг=&шаг или шаг=&шаг",
            "упорядочить шаг",
            "упорядочить по",
            "упорядочить по шаг,",
            "упорядочить по шаг возр убыв",
            "упорядочить по шаг где шаг=&шаг",
        ] {
            assert_eq!(
                parse(&format!("выбрать шаг из движения {tail}")),
                Err(SYNTAX)
            );
        }
    }

    #[test]
    fn byte_and_token_limits_are_independent() {
        let base = "выбрать товар из обороты";
        let exact = format!("{base}{}", " ".repeat(4096 - base.len()));
        assert_eq!(parse(&exact), parse(base));
        assert_eq!(parse(&(exact + " ")), Err(TOO_LARGE));
        assert_eq!(parse(&",".repeat(MAX_TOKENS)), Err(SYNTAX));
        assert_eq!(parse(&",".repeat(MAX_TOKENS + 1)), Err(TOO_LARGE));
    }
}
