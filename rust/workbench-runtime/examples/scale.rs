//! Create a deterministic corpus for both versions of examples/project.
use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::args_os().nth(1).expect("new empty output path"));
    fs::create_dir(&root).unwrap();
    let base = root.join("base/CommonModules");
    for i in 0..2109 {
        let dir = base.join(format!("M{i}/Ext"));
        fs::create_dir_all(&dir).unwrap();
        let mut text = String::new();
        for j in 0..17 {
            text.push_str(&format!("Процедура Действие{j}() Экспорт\r\n"));
            let next = (i + 1) % 2109;
            for _ in 0..2 {
                text.push_str(&format!("    M0.Действие{j}(); M{next}.Действие{j}(); Локально(); Объект.Записать();\r\n"));
            }
            if j == 0 {
                text.push_str(
                    "    Выполнить(\"M0.Действие0()\"); Вычислить(Код); Таблица[0].Метод();\r\n",
                );
            }
            text.push_str("    // Контрольное описание процедуры и параметров\r\n");
            text.push_str(
                &"    Если Значение = 0 Тогда Значение = Значение + 1; КонецЕсли;\r\n".repeat(12),
            );
            text.push_str("КонецПроцедуры\r\n");
        }
        fs::write(dir.join("Module.bsl"), text).unwrap();
    }
}
