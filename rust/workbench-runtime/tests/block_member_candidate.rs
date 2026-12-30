#![cfg(not(target_arch = "wasm32"))]

use rentgen_workbench_runtime::bsl_update::{
    inspect_layout, inspect_layout_site, inspect_member_candidate, MemberComparison,
    MemberTransfer, MAX_SOURCE,
};
use serde_json::json;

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
fn named_links_can_surround_a_field_in_one_body() {
    for (line, reason, skipped) in [
        ("X.Y.Z.Procedure = 1;", "declaration_nested", 1),
        (
            "Если Сервис.Найти(\"//\").Строки[0].фУнКцИя = Истина Тогда\nКонецЕсли;",
            "declaration_nested",
            1,
        ),
        (
            "Result = X.Y.Procedure.Fetch(Items[0]).Parts[Key].Value; // X..Function",
            "declaration_nested",
            1,
        ),
        (
            "Use(Factory().Group[Keys[0]].Field.Procedure);",
            "declaration_depth",
            1,
        ),
        (
            "Use(Owner.Procedure.Link(Call(Args.Function)).Title);",
            "declaration_depth",
            2,
        ),
    ] {
        let input = format!("Procedure Outer()\n{line}\nEndProcedure");
        let trial = compare(input.as_bytes());
        assert_eq!(trial.strict.unwrap_err().1, reason);
        assert_eq!(trial.candidate, Ok(1));
        assert_eq!(trial.skipped, skipped);
    }
}

#[test]
fn ambiguous_links_on_either_side_reject_the_whole_chain() {
    for line in [
        ".Item.Procedure = 1;",
        "X..Item.Procedure = 1;",
        "X.\nItem.Procedure = 1;",
        "X\n.Item.Procedure = 1;",
        "X. // comment\nItem.Procedure = 1;",
        "X // comment\n.Item.Procedure = 1;",
        "1.Item.Procedure = 1;",
        "\"X\".Item.Procedure = 1;",
        "еСлИ.Item.Procedure = 1;",
        "X.If.Field.Procedure = 1;",
        "(X).Item.Procedure = 1;",
        "X[].Item.Procedure = 1;",
        "X()[0].Item.Procedure = 1;",
        "X.Fetch(\n1).Item.Procedure = 1;",
        "X.Function.Item..Value = 1;",
        "X.Function.Item.;",
        "X.Function.Item.Если.Value = 1;",
        "X.Function.Item.Procedure = 1;",
        "X.Function.Item\n.Value = 1;",
        "X.Function.Item. // comment\nValue = 1;",
        "X.Function.Item[].Value = 1;",
        "X.Function.Item()[0].Value = 1;",
        "X.Function.Item[// comment\n0].Value = 1;",
        "X.Function.Item.Fetch\n().Value = 1;",
        // Walking back to X must not make the last link eligible before ';'.
        "Return X.Y.Procedure;",
    ] {
        let input = format!("Procedure Outer()\n{line}\nEndProcedure").replace('\n', "\r\n");
        let trial = compare(input.as_bytes());
        assert_eq!(trial.strict.unwrap_err().1, "declaration_nested");
        assert_eq!(trial.candidate.unwrap_err().1, "declaration_nested");
        assert_eq!(trial.skipped, 0);
    }
}

#[test]
fn a_qualified_name_never_bypasses_the_body_boundary() {
    for (input, reason) in [
        ("Owner.Item.Function = 1;", "declaration_start"),
        ("Call(Owner.Item.Function);", "declaration_depth"),
        (
            "Procedure P(A = Owner.Item.Function)\nEndProcedure",
            "declaration_depth",
        ),
        (
            "&Before(Owner.Item.Procedure)\nProcedure P()\nEndProcedure",
            "declaration_depth",
        ),
        (
            "Procedure P()\n#If Owner.Item.Procedure Then\n#EndIf\nEndProcedure",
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
fn long_chains_and_nested_arguments_use_the_existing_delimiter_pairs() {
    let n = 4096;
    let input = format!(
        "Procedure P()\nResult = {}Node{}.Procedure{}{};\nEndProcedure",
        "Load(".repeat(n),
        ".Part".repeat(n),
        ").Function.Value".repeat(n),
        ".Rest".repeat(n),
    );
    let trial = compare(input.as_bytes());
    assert_eq!(trial.strict.unwrap_err().1, "declaration_depth");
    assert_eq!(trial.candidate, Ok(1));
    assert_eq!(trial.skipped, n + 1);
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

#[test]
fn transfer_checks_both_directions_and_rejects_edits_in_one_body() {
    let mut transfer = MemberTransfer::default();
    for input in [
        "\u{feff}#Region Active\r\n&AtClient\r\nПроцедура Первая()\r\n\
         #If Client Then\r\nСвойства.Процедура = \"Private/Path\";\r\n\
         #EndIf\r\nКонецПроцедуры\r\n#EndRegion\r\n\
         Function Untouched()\r\nReturn 5;\r\nEndFunction\r\n\
         Procedure Empty()\r\nEndProcedure",
        "Procedure First()\nEndProcedure\nFunction Last()\nReturn Call(X.Procedure);\nEndFunction\n",
        "Procedure A()\nEndProcedure\nFunction Middle()\nReturn X.Function;\nEndFunction\n\
         Procedure C()\nEndProcedure",
    ] {
        let before = compare(input.as_bytes());
        let observed = transfer.observe(input.as_bytes());
        assert_eq!(observed.strict, before.strict);
        assert_eq!(observed.candidate, before.candidate);
        assert_eq!(observed.skipped, before.skipped);
        assert_eq!(inspect_layout(input.as_bytes()), Err("BSL_UPDATE_LAYOUT"));
    }
    assert_eq!(
        json!(transfer),
        json!({
            "modules":3,"single_body":0,"limited":0,
            "limited_by_reason":{"source_bytes":0,"lines":0},
            "applications":6,"bytes_verified":6,"order_verified":6,"strict_refused":6,
            "same_body_conflicts":3,"same_body_refused":3
        })
    );
}

#[test]
fn transfer_counts_only_new_layouts_and_never_credits_an_incomplete_pair() {
    let mut transfer = MemberTransfer::default();
    for input in [
        "Procedure A()\nEndProcedure\nProcedure B()\nEndProcedure",
        "Procedure A()\nCall(X.Procedure());\nEndProcedure",
        "Procedure A()\nX.Procedure = 1;\nEndProcedure\nProcedure B();\nEndProcedure",
    ] {
        transfer.observe(input.as_bytes());
    }
    let single = transfer.observe(b"Procedure A()\nX.Function = X.Function;\nEndProcedure");
    assert_eq!(single.candidate, Ok(1));
    assert_eq!(single.skipped, 2);

    // Each single edit fits. Only the two combined cross the corresponding cap.
    let base = "Procedure A()\nX.Procedure = 1;\nEndProcedure\nFunction B()\nEndFunction\n";
    let mut size = format!("{base}//");
    size.push_str(&"x".repeat(MAX_SOURCE - 9 - size.len()));
    let lines = format!("{base}{}", "\n".repeat(199_999 - base.lines().count()));
    for input in [size, lines] {
        let trial = transfer.observe(input.as_bytes());
        assert_eq!(trial.candidate, Ok(2));
    }
    assert_eq!(
        json!(transfer),
        json!({
            "modules":3,"single_body":1,"limited":2,
            "limited_by_reason":{"source_bytes":1,"lines":1},
            "applications":0,"bytes_verified":0,"order_verified":0,"strict_refused":0,
            "same_body_conflicts":0,"same_body_refused":0
        })
    );
}
