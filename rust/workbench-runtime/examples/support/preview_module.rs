//! One byte-exact fixture for both offline and installed comparisons.
pub(crate) fn module(local: bool, upstream: bool) -> String {
    let mut s = String::from("\u{feff}// Контрольная версия\r\n");
    for i in 0..1024 {
        let value = match i {
            17 if local => 18001,
            981 if upstream => 54002,
            _ => i,
        };
        s.push_str(&format!("Функция Остаток{i}(Количество) Экспорт\r\n    // Ожидаемая величина {i}\r\n    Возврат Количество + {value};\r\nКонецФункции\r\n\r\n"));
    }
    s
}
