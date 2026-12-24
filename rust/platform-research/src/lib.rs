//! Read-only checks for the deliberately narrow owned Linux fixture profile.
#![forbid(unsafe_code)]

pub mod diff;

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use xml::reader::{EventReader, XmlEvent};

pub const MAX_BYTES: usize = 1 << 20;
const NS: &str = "http://v8.1c.ru/8.2/addin/bundle";

#[derive(Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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

pub const MAX_MANIFEST: usize = 8192;

/// No filesystem capabilities. Only an exact sibling in the same approved
/// snapshot and layer may supply the bytes for this selection.
#[derive(Debug, PartialEq, Eq)]
pub struct Component {
    file: String,
    manifest_sha256: String,
}

impl Component {
    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn verify(&self, bytes: &[u8], expected: &str) -> Result<Selected, Error> {
        verify(&self.manifest_sha256, bytes, expected)
    }
}

pub fn resolve(xml: &[u8], expected: &str) -> Result<Component, Error> {
    if xml.len() > MAX_MANIFEST {
        return Err(Error::Limit);
    }
    let manifest_sha256 = digest(xml);
    if manifest_sha256 != expected {
        return Err(Error::Digest);
    }
    let file = parse(xml, false)?;
    Ok(Component {
        file,
        manifest_sha256,
    })
}

fn parse(xml: &[u8], single: bool) -> Result<String, Error> {
    if xml.len() > MAX_MANIFEST {
        return Err(Error::Limit);
    }
    let source = std::str::from_utf8(xml).map_err(|_| Error::Manifest)?;
    if source.contains("<!") || source.contains('&') || source.contains('\0') {
        return Err(Error::Manifest);
    }
    let mut state = 0;
    let mut chosen = None;
    let mut paths = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for event in EventReader::new(source.as_bytes()) {
        match event.map_err(|_| Error::Manifest)? {
            XmlEvent::StartDocument { .. } | XmlEvent::Whitespace(_) => {}
            XmlEvent::StartElement {
                name, attributes, ..
            } if name.namespace.as_deref() == Some(NS) => {
                let attr = |key: &str| {
                    attributes
                        .iter()
                        .find(|a| a.name.namespace.is_none() && a.name.local_name == key)
                        .map(|a| a.value.as_str())
                        .ok_or(Error::Manifest)
                };
                match (state, name.local_name.as_str()) {
                    (0, "bundle") if attributes.len() == 1 && attr("name")? == "Delivery" => {}
                    (1, "component") if attributes.len() == 4 && attr("type")? == "native" => {
                        let (os, arch, path) = (attr("os")?, attr("arch")?, attr("path")?);
                        if single && (!paths.is_empty() || path != "delivery.so") {
                            return Err(Error::Manifest);
                        }
                        if !matches!(os, "Linux" | "Windows") || !matches!(arch, "x86_64" | "i386")
                        {
                            return Err(Error::Target);
                        }
                        let ext = if os == "Linux" { ".so" } else { ".dll" };
                        let stem = path.strip_suffix(ext).ok_or(Error::Manifest)?;
                        if stem.is_empty()
                            || path.len() > 128
                            || !stem.starts_with(|c: char| c.is_ascii_lowercase())
                            || !stem.bytes().all(|c| {
                                c.is_ascii_lowercase()
                                    || c.is_ascii_digit()
                                    || matches!(c, b'_' | b'-')
                            })
                        {
                            return Err(Error::Manifest);
                        }
                        if !paths.insert(path.to_owned())
                            || !targets.insert((os.to_owned(), arch.to_owned()))
                        {
                            return Err(Error::Binding);
                        }
                        if (os, arch) == ("Linux", "x86_64") {
                            chosen = Some(path.to_owned());
                        }
                    }
                    _ => return Err(Error::Manifest),
                }
                state += 1;
            }
            XmlEvent::EndElement { name } if state == 2 && name.local_name == "component" => {
                state = 1
            }
            XmlEvent::EndElement { name } if state == 1 && name.local_name == "bundle" => state = 3,
            XmlEvent::EndDocument if state == 3 && !paths.is_empty() => {
                return chosen.ok_or(Error::Target)
            }
            _ => return Err(Error::Manifest),
        }
    }
    Err(Error::Manifest)
}

fn manifest(xml: &[u8]) -> Result<(), Error> {
    parse(xml, true).map(drop)
}

/// A consistency check on selected bytes. This never opens a path from XML.
/// The caller supplies an independently recorded digest and authorized bytes.
pub fn select(xml: &[u8], bytes: &[u8], expected: &str) -> Result<Selected, Error> {
    manifest(xml)?;
    verify(&digest(xml), bytes, expected)
}

/// Compare the narrow Core projection with independently pinned input bytes.
/// Never take a filename, tool arguments or a runtime claim from the sender.
/// This is a cross-check within one controlled run, not a signed attestation.
pub fn bind_archive_selection(
    xml: &[u8],
    bytes: &[u8],
    expected: &str,
    claim: &[u8],
) -> Result<Selected, Error> {
    if claim.len() > 512 {
        return Err(Error::Limit);
    }
    if claim.first() != Some(&b'{') {
        return Err(Error::Schema);
    }
    let selected: Selected = serde_json::from_slice(claim).map_err(|_| Error::Schema)?;
    if selected != select(xml, bytes, expected)? {
        return Err(Error::Binding);
    }
    Ok(selected)
}

fn verify(manifest_sha256: &str, bytes: &[u8], expected: &str) -> Result<Selected, Error> {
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
        manifest_sha256: manifest_sha256.to_owned(),
        sha256: expected.to_owned(),
        bytes: bytes.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = include_str!("../fixtures/MANIFEST.XML");
    const BUNDLE: &str = include_str!("../fixtures/bundle.xml");

    #[test]
    fn complete_catalog_and_explicit_target_are_required() {
        let load = |s: &str| resolve(s.as_bytes(), &digest(s.as_bytes()));
        assert_eq!(load(BUNDLE).unwrap().file(), "delivery.so");
        assert_eq!(load(XML).unwrap().file(), "delivery.so");
        assert_eq!(manifest(BUNDLE.as_bytes()), Err(Error::Manifest));
        assert_eq!(
            resolve(BUNDLE.as_bytes(), &digest(XML.as_bytes())),
            Err(Error::Digest)
        );
        let target = BUNDLE.lines().nth(2).unwrap();
        assert_eq!(load(&BUNDLE.replace(target, "")), Err(Error::Target));
        for name in [
            "../x.so",
            "a/b.so",
            "a\\b.so",
            "x.so.",
            "X.so",
            "x.so:other",
            "x.dll",
            "x%2f.so",
            "x\u{00a0}.so",
        ] {
            assert_eq!(
                load(&BUNDLE.replace("delivery.so", name)),
                Err(Error::Manifest)
            );
        }
        for bad in [
            BUNDLE.replace("delivery32.so", "delivery.so"),
            BUNDLE.replace("i386", "x86_64"),
            BUNDLE.replace(target, &format!("{target}{target}")),
        ] {
            assert_eq!(load(&bad), Err(Error::Binding));
        }
        for bad in [
            BUNDLE.replace("delivery32.so", "../unselected.so"),
            BUNDLE.replace("native", "other"),
            BUNDLE.replace("</bundle>", "<bundle/></bundle>"),
            BUNDLE.replace("Windows", "Unknown"),
            BUNDLE.replace("name=\"Delivery\"", "name=\"Another\""),
            format!("{BUNDLE}{XML}"),
        ] {
            assert!(load(&bad).is_err());
        }
        assert_eq!(resolve(&[0; MAX_MANIFEST + 1], ""), Err(Error::Limit));
    }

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
    fn archive_selection_matches_the_frozen_pair_before_analysis() {
        let mut header = [0; 64];
        header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        header[16..24].copy_from_slice(&[3, 0, 62, 0, 1, 0, 0, 0]);
        header[52] = 64;
        let sha = digest(&header);
        let selected = select(XML.as_bytes(), &header, &sha).unwrap();
        let claim = serde_json::to_string(&selected).unwrap();
        let bind = |s: &[u8]| bind_archive_selection(XML.as_bytes(), &header, &sha, s);
        assert_eq!(bind(claim.as_bytes()), Ok(selected));
        for other in [
            claim.replace(&sha, &"0".repeat(64)),
            claim.replace(&digest(XML.as_bytes()), &"1".repeat(64)),
            claim.replace("\"bytes\":64", "\"bytes\":65"),
        ] {
            assert_eq!(bind(other.as_bytes()), Err(Error::Binding));
        }
        for other in [
            claim.replace('{', "{\"path\":\"other.so\","),
            claim.replace('{', "{\"bytes\":64,"),
            "[]".into(),
            format!("{claim}{claim}"),
        ] {
            assert_eq!(bind(other.as_bytes()), Err(Error::Schema));
        }
        assert_eq!(bind(&[b'{'; 513]), Err(Error::Limit));
        header[63] = 1;
        assert_eq!(
            bind_archive_selection(XML.as_bytes(), &header, &sha, claim.as_bytes()),
            Err(Error::Digest)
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
