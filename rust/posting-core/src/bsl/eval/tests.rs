use super::super::parser::parse;
use super::*;
use serde_json::json;

fn run(body: &str, input: Json) -> Outcome<(Json, Vec<usize>)> {
    let source = format!("&НаКлиенте\nФункция F(X)\n{body}\nКонецФункции");
    execute(&parse(&source, 1).unwrap(), "f", input, None)
}

#[test]
fn inclusive_comparison_requires_integers_and_binds_after_addition() {
    for (input, expected) in [(-3, false), (-2, true), (-1, true), (32, true)] {
        let (value, _) = run("Возврат X + 1 >= -1;", json!(input)).unwrap();
        assert_eq!(value, json!(expected));
    }
    for other in [json!("4"), json!(true), json!(null)] {
        assert_eq!(
            run("Возврат X >= 4;", other).unwrap_err().code,
            "BSL_RUNTIME"
        );
    }
    assert!(parse(
        "&НаКлиенте\nФункция F(X)\n Возврат X > = 3;\nКонецФункции",
        1
    )
    .is_err());
}

#[test]
fn call_shares_objects_but_locals_are_private_and_map_keys_are_exact() {
    let source = r#"&НаКлиенте
Функция F(Вход)
    Таблица = Новый Соответствие;
    Вывод = Новый Массив;
    Итог = Новый Структура("Число, Список", 0, Вывод);
    Для Каждого Имя Из Вход.ЗАПИСИ Цикл
        Учесть(Имя, Таблица, Итог);
    КонецЦикла;
    Для Каждого Пара Из Таблица Цикл
        Вывод.Добавить(Новый Структура("Key,Sum", Пара.Ключ, Пара.Значение));
    КонецЦикла;
    Возврат Итог;
КонецФункции
&НаКлиенте
Функция Учесть(Код, Данные, Объект)
    Было = Данные.Получить(Код);
    Если Было = Неопределено Тогда
        Было = 0;
    КонецЕсли;
    Данные.Вставить(Код, Было + 1);
    Объект.ЧИСЛО = Объект.число + Данные[Код];
    Вывод = Неопределено;
    Возврат Истина;
КонецФункции"#;
    let functions = parse(source, 1).unwrap();
    let (value, lines) = execute(&functions, "f", json!({"Записи":["a","A","a"]}), None).unwrap();
    assert_eq!(
        value,
        json!({"Число": 4, "Список": [{"Key":"a","Sum":2},{"Key":"A","Sum":1}]})
    );
    assert_eq!(lines, [23, 23, 23, 12]);
}

#[test]
fn lazy_branches_only_visit_selected_calls_and_return_from_nested_blocks() {
    let source = r#"&НаКлиенте
Функция F(X)
    Возврат ?(X.Флаг, G(X.Коллекция), -X.Минимум);
КонецФункции
&НаКлиенте
Функция G(Элементы)
    Для Каждого Число Из Элементы Цикл
        Если Ложь И НетТакойФункции() Тогда
            Возврат 0;
        ИначеЕсли Не Число = 0 И Число > 1 Тогда
            Возврат ?(Число <> 2, Ошибка, -Число);
        КонецЕсли;
    КонецЦикла;
    Возврат Неопределено;
КонецФункции"#;
    let functions = parse(source, 1).unwrap();
    let input = json!({"Флаг":true,"Коллекция":[0,2,3],"Минимум":i64::MIN});
    assert_eq!(
        execute(&functions, "f", input, None).unwrap(),
        (json!(-2), vec![11, 3])
    );
    let input = json!({"Флаг":true,"Коллекция":[0]});
    assert_eq!(
        execute(&functions, "f", input, None).unwrap(),
        (Json::Null, vec![14, 3])
    );
}

#[test]
fn bad_operands_unbound_names_and_overflows_fail_at_the_executing_statement() {
    for body in [
        "Возврат 9223372036854775807 + 1;",
        "Возврат -X.Min;",
        "Возврат X.НетПоля;",
        "Возврат X + 1;",
        "Возврат 1 И Ложь;",
        "Возврат Истина И 1;",
        "Возврат ?(X, 1, 2);",
        "Возврат F();",
        "Возврат Другая(X);",
        "Возврат Переменная;",
        "X.НетПоля = 1;",
        "X.Добавить(1);",
        "X.Запустить();",
        r#"Возврат Новый Структура("A,a", 1, 2);"#,
        r#"Возврат Новый Структура("A,B", 1);"#,
    ] {
        assert_eq!(
            run(body, json!({"Min":i64::MIN})).unwrap_err(),
            runtime(3),
            "{body}"
        );
    }
    assert_eq!(run("Y = X;", json!({})).unwrap_err(), runtime(2));
}

#[test]
fn cyclic_results_fail_but_two_paths_to_one_object_are_allowed() {
    let body = "A = Новый Массив;\nA.Добавить(A);\nВозврат A;";
    assert_eq!(run(body, json!({})).unwrap_err(), runtime(5));
    let body = "A = Новый Массив;\nA.Добавить(X);\nA.Добавить(X);\nВозврат A;";
    assert_eq!(
        run(body, json!({"n":1})).unwrap().0,
        json!([{"n":1},{"n":1}])
    );
}

#[test]
fn limits_cover_recursive_calls_containers_and_shared_output_expansion() {
    assert_eq!(run("Возврат F(X);", json!({})).unwrap_err(), limit(3));
    let body = "A = Новый Массив;\nДля Каждого N Из X Цикл\nA.Добавить(N);\nA.Добавить(N);\nКонецЦикла;\nВозврат A;";
    let input = Json::Array(vec![Json::Null; MAX_ITEMS]);
    assert_eq!(run(body, input).unwrap_err(), limit(5));

    // A ten-level graph holds one short string but expands to over a MiB.
    let body = r#"A = X.Text;
Для Каждого N Из X.Items Цикл
    A = Новый Структура("Left,Right", A, A);
КонецЦикла;
Возврат A;"#;
    let input = json!({"Text":"x".repeat(2048), "Items":vec![0; 10]});
    assert_eq!(run(body, input).unwrap_err(), limit(7));
}

#[test]
fn empty_loop_bodies_still_use_fuel() {
    let source =
        "&НаКлиенте\nФункция F(X)\nДля Каждого N Из X Цикл КонецЦикла;\nВозврат 1;\nКонецФункции";
    let functions = parse(source, 1).unwrap();
    let input = Json::Array(vec![Json::Null; 20]);
    let mut vm = Vm {
        functions: &functions,
        heap: Heap::new(),
        remaining: 10,
        returns: Vec::new(),
        recording: None,
    };
    let arg = vm.heap.import(&input, 2, 0).unwrap();
    assert_eq!(vm.call("f", &[arg], 2, 0).err(), Some(limit(3)));
}
