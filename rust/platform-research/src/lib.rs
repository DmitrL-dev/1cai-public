//! Read-only checks for the deliberately narrow owned Linux fixture profile.
#![forbid(unsafe_code)]

pub mod diff;

use serde::Serialize;
use sha2::{Digest, Sha256};
use xml::reader::{EventReader, XmlEvent};

pub const MAX_BYTES: usize = 1 << 20;
const NS: &str = "http://v8.1c.ru/8.2/addin/bundle";

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Selected {
    pub manifest_sha256: String,
    pub sha256: String,
    pub bytes: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Limit,
    Manifest,
    Target,
    Digest,
    Schema,
    Binding,
    Page,
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn manifest(xml: &[u8]) -> Result<(), Error> {
    if xml.len() > 8192 {
        return Err(Error::Limit);
    }
    let source = std::str::from_utf8(xml).map_err(|_| Error::Manifest)?;
    if source.contains("<!") || source.contains('&') || source.contains('\0') {
        return Err(Error::Manifest);
    }
    let mut state = 0;
    for event in EventReader::new(source.as_bytes()) {
        match event.map_err(|_| Error::Manifest)? {
            XmlEvent::StartDocument { .. } | XmlEvent::Whitespace(_) => {}
            XmlEvent::StartElement {
                name, attributes, ..
            } if name.namespace.as_deref() == Some(NS) => {
                let attr = |key: &str, value: &str| {
                    attributes.iter().any(|a| {
                        a.name.namespace.is_none() && a.name.local_name == key && a.value == value
                    })
                };
                match (state, name.local_name.as_str()) {
                    (0, "bundle") if attributes.len() == 1 && attr("name", "Delivery") => {}
                    (1, "component")
                        if attributes.len() == 4
                            && attr("type", "native")
                            && attr("path", "delivery.so") =>
                    {
                        if !attr("os", "Linux") || !attr("arch", "x86_64") {
                            return Err(Error::Target);
                        }
                    }
                    _ => return Err(Error::Manifest),
                }
                state += 1;
            }
            XmlEvent::EndElement { .. } if state == 2 || state == 3 => state += 1,
            XmlEvent::EndDocument if state == 4 => return Ok(()),
            _ => return Err(Error::Manifest),
        }
    }
    Err(Error::Manifest)
}

/// A consistency check on selected bytes. This never opens a path from XML.
/// The caller supplies an independently recorded digest and authorized bytes.
pub fn select(xml: &[u8], bytes: &[u8], expected: &str) -> Result<Selected, Error> {
    manifest(xml)?;
    if bytes.len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    if digest(bytes) != expected {
        return Err(Error::Digest);
    }
    // ELF64, little endian, version 1, ET_DYN, EM_X86_64, EV_CURRENT.
    // This preflight checks the target header only. No claim about loadability.
    if bytes.len() < 64
        || &bytes[..7] != b"\x7fELF\x02\x01\x01"
        || bytes[16..24] != [3, 0, 62, 0, 1, 0, 0, 0]
        || bytes[52..54] != [64, 0]
    {
        return Err(Error::Target);
    }
    Ok(Selected {
        manifest_sha256: digest(xml),
        sha256: expected.to_owned(),
        bytes: bytes.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = include_str!("../fixtures/MANIFEST.XML");

    #[test]
    fn exact_component_only() {
        assert_eq!(manifest(XML.as_bytes()), Ok(()));
        for (from, to) in [
            ("delivery.so", "../delivery.so"),
            ("8.2", "9.0"),
            ("native", "plugin"),
            ("</bundle>", "<component/></bundle>"),
            ("<bundle", "<!DOCTYPE bundle><bundle"),
            ("</bundle>", ""),
        ] {
            assert_eq!(
                manifest(XML.replace(from, to).as_bytes()),
                Err(Error::Manifest)
            );
        }
        assert_eq!(manifest(&[b' '; 8193]), Err(Error::Limit));
        assert_eq!(
            manifest(XML.replace("x86_64", "i386").as_bytes()),
            Err(Error::Target)
        );
    }

    #[test]
    fn digest_target_and_size_are_independent() {
        let mut header = [0; 64];
        header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        header[16..24].copy_from_slice(&[3, 0, 62, 0, 1, 0, 0, 0]);
        header[52] = 64;
        let sha = digest(&header);
        assert_eq!(select(XML.as_bytes(), &header, &sha).unwrap().bytes, 64);
        header[18] = 183;
        assert_eq!(select(XML.as_bytes(), &header, &sha), Err(Error::Digest));
        for bytes in [&header[..], &header[..63], &[]] {
            assert_eq!(
                select(XML.as_bytes(), bytes, &digest(bytes)),
                Err(Error::Target)
            );
        }
        assert_eq!(
            select(XML.as_bytes(), &vec![0; MAX_BYTES + 1], ""),
            Err(Error::Limit)
        );
    }
}
