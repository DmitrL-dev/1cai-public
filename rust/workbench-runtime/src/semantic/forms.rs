use super::{Failure, Result};
use crate::{edt, navigation::linked};
use serde::{Deserialize, Serialize};
use xml::common::Position;
use xml::reader::{ParserConfig2, XmlEvent};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Events {
    pub names: Vec<String>,
    pub truncated: bool,
}

pub(super) fn paths(path: &str) -> Option<(String, String)> {
    let (layer, form) = path.split_once('/')?;
    let (kind, rest) = form.split_once('/')?;
    let name = rest.split_once('/')?.0;
    let (owner, module) = if let Some(dir) = form.strip_suffix("/Form.form") {
        (
            format!("{kind}/{name}/{name}.mdo"),
            format!("{dir}/Module.bsl"),
        )
    } else {
        (
            format!("{kind}/{name}.xml"),
            format!("{}/Module.bsl", form.strip_suffix(".xml")?),
        )
    };
    linked(&owner, form, &module).then(|| (format!("{layer}/{owner}"), format!("{layer}/{module}")))
}

pub(super) fn parse(path: &str, text: &str) -> Result<Events> {
    parse_located(path, text, |_| {})
}

pub(super) fn parse_located(path: &str, text: &str, mut locate: impl FnMut(u64)) -> Result<Events> {
    if path.ends_with(".form") {
        if text.len() > 1048576 {
            return Err(Failure::Limit);
        }
        let h = edt::handlers_located(text, locate).map_err(|_| Failure::InvalidForm)?;
        return Ok(Events {
            names: h.events,
            truncated: h.truncated,
        });
    }
    if text.contains("<!DOCTYPE") {
        return Err(Failure::InvalidForm);
    }
    let mut reader = ParserConfig2::new()
        .allow_multiple_root_elements(false)
        .max_entity_expansion_depth(0)
        .override_encoding(Some(xml::Encoding::Utf8))
        .max_name_length(512)
        .max_attributes(128)
        .max_attribute_length(65536)
        .max_data_length(1048576)
        .create_reader(text.trim_start_matches('\u{feff}').as_bytes());
    let mut events = Events {
        names: vec![],
        truncated: false,
    };
    let mut depth = 0usize;
    let mut value = None::<String>;
    let mut start = 0;
    loop {
        match reader.next().map_err(|_| Failure::InvalidForm)? {
            XmlEvent::EndDocument => break,
            XmlEvent::StartElement { name, .. } => {
                if depth == 0 && name.local_name != "Form" || value.is_some() {
                    return Err(Failure::InvalidForm);
                }
                depth += 1;
                if depth > 128 {
                    return Err(Failure::Limit);
                }
                if name.local_name == "Event" {
                    start = reader.position().row + 1;
                    value = Some(String::new());
                }
            }
            XmlEvent::Characters(text) | XmlEvent::CData(text) | XmlEvent::Whitespace(text) => {
                if let Some(v) = value.as_mut() {
                    if text.len() + v.len() > 1024 {
                        return Err(Failure::Limit);
                    }
                    v.push_str(&text);
                }
            }
            XmlEvent::EndElement { .. } => {
                depth -= 1;
                if let Some(v) = value.take() {
                    let s = v.trim();
                    if !s.is_empty() {
                        if events.names.len() >= 4096 {
                            events.truncated = true;
                        } else if edt::identifier(s) {
                            locate(start);
                            events.names.push(s.to_string());
                        } else {
                            events.truncated = true;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(events)
}
