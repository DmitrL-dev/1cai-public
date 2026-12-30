use super::*;

fn source(body: &str) -> String {
    format!("&НаКлиенте\r\nФункция Проверка(Данные)\r\n{body}\r\nКонецФункции")
}

#[test]
fn identifiers_fold_but_literals_comments_and_statement_lines_are_distinct() {
    let src = source(
        r#"// Игнорировать " и ;
        Проведение = Данные.OP = "PoSt//""А";
        Если Не Проведение И Не Данные.Проведен Тогда
            Данные.Списание = ?(Проведение, -Объем, Неопределено);
        ИначеЕсли Пара.Значение > Остатки[Пара.Ключ] Тогда
            Возврат Ложь;
        Иначе
            Для Каждого Позиция Из Данные.Lines Цикл
                Шаги.Добавить(Новый Структура("sku,milli", Позиция.sku, Сумма + Позиция.milli));
            КонецЦикла;
        КонецЕсли;
        Возврат Рассчитать(Данные);"#,
    );
    let functions = parse(&src, 40).unwrap();
    let f = &functions[0];
    assert_eq!(f.line, 41);
    assert_eq!(f.name, "проверка");
    assert_eq!(f.params, ["данные"]);
    assert_eq!(f.body[0].line, 43);
    let Kind::Assign(name, Expr::Binary(Binary::Equal, field, value)) = &f.body[0].kind else {
        panic!("expected assignment of a comparison")
    };
    assert_eq!(name, "проведение");
    assert!(matches!(&**field, Expr::Field(_, name) if name == "op"));
    assert!(matches!(&**value, Expr::Text(s) if s == "PoSt//\"А"));
    let Kind::If(branches, other) = &f.body[1].kind else {
        panic!("expected branches")
    };
    assert_eq!(branches.len(), 2);
    assert_eq!((branches[0].line, branches[1].line), (44, 46));
    assert!(matches!(
        branches[0].condition,
        Expr::Binary(Binary::And, ..)
    ));
    assert!(matches!(
        branches[0].body[0].kind,
        Kind::SetField(_, _, Expr::Choose(..))
    ));
    assert!(matches!(other[0].kind, Kind::Each(..)));
}

#[test]
fn rejects_partial_malformed_and_unsupported_input_at_its_source_line() {
    for body in [
        "А = ;",
        "А = 1 * 2;",
        "Выполнить(Данные);",
        "Execute(Данные);",
        "А = 1И Истина;",
        "А = \"обрыв",
        "А[0] = 1;",
        "А.Б.В = 1;",
        "(А) = 1;",
        "Если Истина Тогда КонецЦикла;",
        "А = ?(Б, В);",
        "Данные.Метод(1,);",
        "Для А = 1 По 5 Цикл КонецЦикла;",
        "А = 1 Или Б;",
    ] {
        assert_eq!(parse(&source(body), 40).unwrap_err(), syntax(42), "{body}");
    }
    for invalid in [
        String::new(),
        source("").replace("НаКлиенте", "НаСервере"),
        source("").replace("(Данные)", "(Данные, ДАННЫЕ)"),
        source("") + "\n" + &source("").to_lowercase(),
        source("") + "\nЛишнее",
        source("Возврат 1"),
        source("Если Истина Тогда"),
    ] {
        assert_eq!(parse(&invalid, 1).unwrap_err().code, "BSL_SYNTAX");
    }
}

#[test]
fn structural_limits_cover_recursion_and_long_flat_chains() {
    let mut full = source("") + "//";
    full.push_str(&" ".repeat(MAX_BYTES - full.len()));
    assert!(parse(&full, 7).is_ok());
    assert_eq!(parse(&(full + " "), 7).unwrap_err(), limit(7));
    assert_eq!(parse(&";".repeat(MAX_TOKENS + 1), 2).unwrap_err(), limit(2));
    let mut functions = String::new();
    for i in 0..16 {
        functions.push_str(&format!("&НаКлиенте\nФункция F{i}()\nКонецФункции\n"));
    }
    assert_eq!(parse(&functions, 1).unwrap().len(), 16);
    assert_eq!(parse(&(functions + &source("")), 1).unwrap_err(), limit(49));
    for body in [
        "Если Истина Тогда ".repeat(MAX_BLOCKS + 1),
        format!("А = {}1;", "-".repeat(MAX_EXPR)),
        format!("А = {}1;", "Ф(".repeat(MAX_EXPR)),
        format!("А = А{};", ".Б".repeat(MAX_EXPR)),
        format!("А = А{};", "+1".repeat(MAX_EXPR)),
        "А = 9223372036854775808;".into(),
    ] {
        assert_eq!(parse(&source(&body), 1).unwrap_err().code, "BSL_LIMIT");
    }
}
