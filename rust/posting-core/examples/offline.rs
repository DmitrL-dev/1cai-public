//! Build a single offline form from the same library as the CLI.
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;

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

fn main() -> std::io::Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    assert_eq!(args.len(), 2, "offline MODULE.wasm OUTPUT.html");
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
        ("/*RENTGEN_STYLE*/", style),
        ("/*RENTGEN_HOST*/", host),
        ("/*RENTGEN_APP*/", app),
    ] {
        page = insert(&page, key, &value);
    }
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args[1])?;
    out.write_all(page.as_bytes())?;
    out.sync_all()
}
