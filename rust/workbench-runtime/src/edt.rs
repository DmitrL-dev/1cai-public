//! Bounded, read-only projection of literal EDT form handlers. A field name
//! or an event type alone is never a reference to a BSL declaration.
use serde::Serialize;
use xml::common::Position;
use xml::reader::{ParserConfig2, XmlEvent};

const INVALID: &str = "INVALID_EDT_FORM";
const NAMESPACE: &str = "http://g5.1c.ru/v8/dt/form";
#[derive(Default, Serialize, Debug)]
pub struct Handlers {
    pub events: Vec<String>,
    pub truncated: bool,
}

#[derive(Default)]
struct Pair {
    depth: usize,
    event: Option<String>,
    name: Option<String>,
}

pub(crate) fn identifier(name: &str) -> bool {
    fn letter(c: char) -> bool {
        matches!(c, '_' | 'A'..='Z' | 'a'..='z' | 'А'..='я' | 'ё' | 'Ё') || c.is_alphabetic()
    }
    let mut chars = name.chars();
    chars.next().is_some_and(letter)
        && chars.all(|c| c.is_ascii_digit() || letter(c) || c.is_numeric())
        && (name.len() <= 256 || name.chars().count() <= 256)
}

#[test]
fn descriptor_identifiers_obey_unicode_and_scalar_length_limits() {
    for name in [
        "Т1",
        "Ё",
        "ё2",
        "İ",
        "Ф_забор",
        "单号",
        "𝛁",
        "e\u{301}",
        "",
        "1A",
        "_",
        "не-так",
        "Ω_2",
        "A३",
    ] {
        let mut chars = name.chars();
        let valid = chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
            && chars.all(|c| c == '_' || c.is_alphanumeric());
        assert_eq!(identifier(name), valid, "{name}");
    }
    for c in ['я', 'x', '𐐀'] {
        assert!(identifier(&c.to_string().repeat(256)));
        assert!(!identifier(&c.to_string().repeat(257)));
    }
}

pub fn handlers(text: &str) -> Result<Handlers, &'static str> {
    handlers_located(text, |_| {})
}

pub(crate) fn handlers_located(
    text: &str,
    mut locate: impl FnMut(u64),
) -> Result<Handlers, &'static str> {
    if text.contains("<!DOCTYPE") {
        return Err(INVALID);
    }
    let mut reader = ParserConfig2::new()
        .allow_multiple_root_elements(false)
        .override_encoding(Some(xml::Encoding::Utf8))
        .max_entity_expansion_depth(0)
        .max_name_length(512)
        .max_attributes(128)
        .max_attribute_length(65536)
        .max_data_length(1048576)
        .create_reader(text.trim_start_matches('\u{feff}').as_bytes());
    let mut result = Handlers::default();
    let mut depth = 0;
    let mut pair = None::<Pair>;
    let mut value = String::new();
    let mut start = 0;
    loop {
        match reader.next().map_err(|_| INVALID)? {
            XmlEvent::EndDocument => break,
            XmlEvent::StartElement { name, .. } => {
                depth += 1;
                if depth > 128 {
                    return Err(INVALID);
                }
                let tag = name.local_name.as_str();
                if depth == 1 {
                    if tag != "Form" || name.namespace.as_deref() != Some(NAMESPACE) {
                        return Err(INVALID);
                    }
                } else if let Some(p) = &pair {
                    if depth != p.depth + 1
                        || name.namespace.is_some()
                        || !matches!(tag, "event" | "name")
                    {
                        return Err(INVALID);
                    }
                    value.clear();
                } else if tag == "handlers" && name.namespace.is_none() {
                    start = reader.position().row + 1;
                    pair = Some(Pair {
                        depth,
                        ..Default::default()
                    });
                }
            }
            XmlEvent::Characters(s) | XmlEvent::CData(s) | XmlEvent::Whitespace(s)
                if pair.is_some() =>
            {
                if pair.as_ref().is_some_and(|p| depth == p.depth) {
                    if !s.trim().is_empty() {
                        return Err(INVALID);
                    }
                } else {
                    if value.len() + s.len() > 1024 {
                        return Err(INVALID);
                    }
                    value.push_str(&s);
                }
            }
            XmlEvent::EndElement { name } => {
                if let Some(p) = pair.as_mut() {
                    if depth == p.depth {
                        let Pair { event, name, .. } = pair.take().unwrap();
                        let (Some(event), Some(name)) = (event, name) else {
                            return Err(INVALID);
                        };
                        if !identifier(&name) || !identifier(&event) {
                            return Err(INVALID);
                        }
                        if !result.events.contains(&name) {
                            if result.events.len() == 200 {
                                result.truncated = true;
                            } else {
                                locate(start);
                                result.events.push(name);
                            }
                        }
                    } else {
                        let slot = if name.local_name == "name" {
                            &mut p.name
                        } else {
                            &mut p.event
                        };
                        if slot.replace(value.trim().to_owned()).is_some() {
                            return Err(INVALID);
                        }
                    }
                }
                depth -= 1;
            }
            _ => (),
        }
    }
    Ok(result)
}
