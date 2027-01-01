//! Build a single offline form from the same library as the CLI.
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

fn inline_hash(body: &str) -> String {
    format!(
        "'sha256-{}'",
        STANDARD.encode(Sha256::digest(body.as_bytes()))
    )
}

fn insert(template: &str, key: &str, body: &str) -> String {
    assert_eq!(template.matches(key).count(), 1, "unexpected marker {key}");
    template.replacen(key, body, 1)
}

// Emit a managed form module whose sole action assigns this exact HTML to
// the form attribute. The page is a set of string literals, never BSL source
// evaluated at runtime. Keep individual lines and procedure bodies bounded.
fn workbook(page: &str) -> String {
    assert!(!page.contains(['\r', '\0']));
    let mut literals = Vec::new();
    for line in page.split_inclusive('\n') {
        let text = line.strip_suffix('\n').unwrap_or(line);
        for chunk in text.chars().collect::<Vec<_>>().chunks(384) {
            let value = chunk.iter().collect::<String>().replace('"', "\"\"");
            literals.push(format!("\"{value}\""));
        }
        if line.ends_with('\n') {
            literals.push("Символы.ПС".to_owned());
        }
    }
    let mut bsl = String::from(
        "\u{feff}&НаКлиенте\nПроцедура ПриОткрытии(Отказ)\n    Части = Новый Массив;\n",
    );
    for (i, _) in literals.chunks(96).enumerate() {
        writeln!(bsl, "    Фрагмент{i}(Части);").unwrap();
    }
    bsl.push_str("    РентгенHTML = СтрСоединить(Части, \"\");\nКонецПроцедуры\n");
    for (i, group) in literals.chunks(96).enumerate() {
        writeln!(bsl, "\n&НаКлиенте\nПроцедура Фрагмент{i}(Части)").unwrap();
        for value in group {
            writeln!(bsl, "    Части.Добавить({value});").unwrap();
        }
        bsl.push_str("КонецПроцедуры\n");
    }
    bsl
}

fn write_new(path: &Path, body: &str) -> std::io::Result<()> {
    let mut out = OpenOptions::new().write(true).create_new(true).open(path)?;
    out.write_all(body.as_bytes())?;
    out.sync_all()
}

fn main() -> std::io::Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    assert!(
        matches!(args.len(), 2 | 3),
        "offline MODULE.wasm OUTPUT.html [Workbook.bsl]"
    );
    let module = fs::read(&args[0])?;
    assert!(module.starts_with(b"\0asm\x01\0\0\0"));
    let style = include_str!("../web/app.css").replace("\r\n", "\n");
    let app = include_str!("../web/app.js").replace("\r\n", "\n");
    let host = insert(
        &include_str!("../web/host.js").replace("\r\n", "\n"),
        "/*WASM*/",
        &STANDARD.encode(&module),
    );
    for script in [&host, &app] {
        assert!(!script.to_ascii_lowercase().contains("</script"));
    }
    assert!(!style.to_ascii_lowercase().contains("</style"));
    let mut page = include_str!("../web/index.html").replace("\r\n", "\n");
    for (key, value) in [
        (
            "/*SCRIPT_HASHES*/",
            format!("{} {}", inline_hash(&host), inline_hash(&app)),
        ),
        ("/*STYLE_HASH*/", inline_hash(&style)),
        (
            "/*EXPENSE_EXAMPLE*/",
            STANDARD.encode(include_str!("../fixtures/expense.json").replace("\r\n", "\n")),
        ),
        (
            "/*RETURNS_EXAMPLE*/",
            STANDARD.encode(include_str!("../fixtures/stock-links.json").replace("\r\n", "\n")),
        ),
        ("/*RENTGEN_STYLE*/", style),
        ("/*RENTGEN_HOST*/", host),
        ("/*RENTGEN_APP*/", app),
    ] {
        page = insert(&page, key, &value);
    }
    write_new(Path::new(&args[1]), &page)?;
    if let Some(module) = args.get(2) {
        write_new(Path::new(module), &workbook(&page))?;
    }
    Ok(())
}

#[test]
fn literal_fragments_escape_quotes_and_keep_line_feeds_out_of_strings() {
    let module = workbook(&format!("{}\"\"\n\nx", "я".repeat(385)));
    assert!(module.contains(&format!("Части.Добавить(\"{}\");", "я".repeat(384))));
    assert!(module.contains("Части.Добавить(\"я\"\"\"\"\");"));
    assert_eq!(module.matches("Части.Добавить(Символы.ПС);").count(), 2);
    assert_eq!(module.matches("    Фрагмент0(Части);").count(), 1);
    assert!(module.ends_with("Части.Добавить(\"x\");\nКонецПроцедуры\n"));
}
