#![cfg(not(target_arch = "wasm32"))]

use rentgen_workbench_runtime::bsl_update::{
    inspect_layout, inspect_layout_site, inspect_member_candidate, MemberComparison, MAX_SOURCE,
};

fn compare(bytes: &[u8]) -> MemberComparison {
    let trial = inspect_member_candidate(bytes);
    assert_eq!(trial.strict, inspect_layout_site(bytes));
    assert_eq!(trial.strict.map_err(|e| e.0), inspect_layout(bytes));
    trial
}

#[test]
fn a_dotted_field_can_only_change_the_trial() {
    for (line, reason) in [
        (
            "Объект.Процедура = \"Пуск\"; // свойство",
            "declaration_nested",
        ),
        ("Owner.fUnCtIoN = 1;", "declaration_nested"),
        (
            "Если X.ФУНКЦИЯ = Истина Тогда\nКонецЕсли;",
            "declaration_nested",
        ),
        ("Y = Entry.Procedure.Value;", "declaration_nested"),
        ("Y = Load().Function;", "declaration_nested"),
        ("Значение = Ключи[0].Функция;", "declaration_nested"),
        ("Call(Options.Procedure, \"x\");", "declaration_depth"),
        ("Call(Ключи[0].пРоЦеДуРа);", "declaration_depth"),
        ("Use(Load().Функция);", "declaration_depth"),
        ("X[Item.Function] = 1;", "declaration_depth"),
    ] {
        let input = format!("Procedure Outer()\n{line}\nEndProcedure");
        let trial = compare(input.as_bytes());
        assert_eq!(trial.strict.unwrap_err().1, reason);
        assert_eq!(trial.candidate, Ok(1));
        assert_eq!(trial.skipped, 1);
    }
    let input = "\u{feff}Procedure A()\r\nX.Procedure = Y.Function;\r\nEndProcedure\r\n\
                 Function B()\r\nReturn Fields[1].Procedure;\r\nEndFunction";
    let trial = compare(input.as_bytes());
    assert_eq!(trial.strict.unwrap_err().1, "declaration_nested");
    assert_eq!(trial.candidate, Ok(2));
    assert_eq!(trial.skipped, 3);
}

#[test]
fn ambiguous_receivers_suffixes_and_real_declarations_stay_rejected() {
    for line in [
        "X.Procedure();",
        "X.Function[0];",
        "X.Function Inner();",
        "X.Function;",
        "X.Function = ;",
        "X.Function.;",
        "X.Procedure, Y;",
        "X.\nProcedure = 1;",
        "X. // comment\nFunction = 1;",
        "X\n.Procedure = 1;",
        "X.Function\n= 1;",
        "X.Function =\n\"Value\";",
        "1.Procedure = 1;",
        "\"X\".Function = 1;",
        "If.Function = 1;",
        "(X).Procedure = 1;",
        "X[].Procedure = 1;",
        "Async Procedure Inner()",
        "Процедура Вложенная()",
    ] {
        let input = format!("Procedure Outer()\n{line}\nEndProcedure");
        let trial = compare(input.as_bytes());
        assert_eq!(trial.strict.unwrap_err().1, "declaration_nested");
        assert_eq!(trial.candidate.unwrap_err().1, "declaration_nested");
        assert_eq!(trial.skipped, 0);
    }
    for (input, reason) in [
        (
            "Procedure A(X = P.Function)\nEndProcedure",
            "declaration_depth",
        ),
        ("Procedure Function()\nEndProcedure", "declaration_nested"),
        ("Call(X.Procedure);", "declaration_depth"),
        ("X.Function = 42;", "declaration_start"),
        (
            "&Before(X.Procedure)\nProcedure P()\nEndProcedure",
            "declaration_depth",
        ),
        ("Procedure A();\nEndProcedure", "declaration_semicolon"),
        (
            "Функция А(\nЗнач Б) Экспорт;\nКонецФункции",
            "declaration_semicolon",
        ),
        (
            "Procedure A(X = P.Function);\nEndProcedure",
            "declaration_semicolon",
        ),
        (
            "Procedure A()\n#If X.Function Then\n#EndIf\nEndProcedure",
            "preprocessor_condition",
        ),
    ] {
        let trial = compare(input.as_bytes());
        assert_eq!(trial.strict.unwrap_err().1, reason);
        assert_eq!(trial.candidate.unwrap_err().1, reason);
        assert_eq!(trial.skipped, 0);
    }
}

#[test]
fn a_member_does_not_hide_a_later_failure() {
    for (tail, reason) in [
        ("", "body_end"),
        ("EndFunction", "body_end"),
        (
            "EndProcedure\nFunction B() Export;",
            "declaration_semicolon",
        ),
        (
            "Function B()\nEndFunction\nEndProcedure",
            "declaration_nested",
        ),
        ("Call(Procedure B());\nEndProcedure", "declaration_depth"),
        ("#If Client Then\nEndProcedure", "preprocessor_section"),
        ("X = (;\nEndProcedure", "unmatched_delimiter"),
        (
            "EndProcedure\nProcedure A()\nEndProcedure",
            "duplicate_name",
        ),
    ] {
        let input = format!("Procedure A()\nItem.Procedure = \"Value\";\n{tail}");
        let trial = compare(input.as_bytes());
        assert_eq!(trial.strict.unwrap_err().1, "declaration_nested");
        assert_eq!(trial.candidate.unwrap_err().1, reason);
        assert_eq!(trial.skipped, 1);
    }
}

#[test]
fn old_envelopes_and_shared_input_checks_are_unchanged() {
    let input = "\u{feff}#Region Active\r\n&AtClient\r\nAsync Procedure A(\r\nX) Export\r\n\
                 #If Client Then\r\nX = \"Name.Procedure\"; // Name.Function\r\n#EndIf\r\n\
                 EndProcedure\r\n#EndRegion\r\nFunction B()\r\nEndFunction";
    let trial = compare(input.as_bytes());
    assert_eq!(trial.strict, Ok(2));
    assert_eq!(trial.candidate, Ok(2));
    assert_eq!(trial.skipped, 0);
    let large = vec![0xff; MAX_SOURCE + 1];
    for (bytes, reason) in [
        (large.as_slice(), "source_bytes"),
        (b"\xff", "invalid_utf8"),
        (b"Procedure A()\r\nEndProcedure\n", "line_endings"),
        (b"Procedure A()\nX.Procedure = \"", "unterminated_literal"),
    ] {
        let trial = compare(bytes);
        assert_eq!(trial.strict.unwrap_err().1, reason);
        assert_eq!(trial.candidate.unwrap_err().1, reason);
        assert_eq!(trial.skipped, 0);
    }
}
