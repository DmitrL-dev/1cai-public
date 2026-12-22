//! Strict projections for revision checks. The permissive search projection
//! must never promote an observed string to a declaration.
use super::{tree, Failure, Node, Result, Space};
use crate::{edt::identifier, key, module_identity::valid_uuid};
use std::collections::{BTreeMap, HashSet};

#[derive(Default, Debug)]
pub(crate) struct Document {
    /// Root first, followed by all UUIDs under supported direct owners.
    pub ids: Vec<String>,
    /// A separate XML form has a reference here, an MDO embeds its UUID.
    pub forms: BTreeMap<String, Option<String>>,
}

fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Failure::InvalidSource)
    }
}
fn no_declaration(n: &Node) -> bool {
    n.uuid.is_none() && n.items.iter().all(no_declaration)
}
fn structural(n: &Node, mdo: bool) -> bool {
    if mdo {
        matches!(n.space, Space::Bare | Space::Mdo)
    } else {
        n.space == Space::Metadata
    }
}

fn single<'a>(node: &'a Node, tag: &str, mdo: bool) -> Result<Option<&'a Node>> {
    let mut children = node.items.iter().filter(|c| c.tag == tag);
    let Some(item) = children.next() else {
        return Ok(None);
    };
    require(children.next().is_none() && structural(item, mdo))?;
    Ok(Some(item))
}

fn name(node: &Node, mdo: bool) -> Result<&str> {
    let parent = if mdo {
        node
    } else {
        single(node, "Properties", false)?.ok_or(Failure::InvalidSource)?
    };
    let value =
        single(parent, if mdo { "name" } else { "Name" }, mdo)?.ok_or(Failure::InvalidSource)?;
    require(value.items.is_empty() && value.attributes == 0 && identifier(&value.text))?;
    Ok(&value.text)
}

fn uuid(n: &Node) -> Result<String> {
    let raw = n.uuid.as_deref().ok_or(Failure::InvalidSource)?;
    let id = raw.to_ascii_lowercase();
    require(valid_uuid(&id))?;
    Ok(id)
}

fn nested(kind: &str, parent: &str, mdo: bool, depth: usize) -> bool {
    if depth != 0 {
        return matches!(
            (parent, kind),
            ("TabularSection", "Attribute")
                | ("Operation", "Parameter")
                | ("tabularSections", "attributes")
        );
    }
    if mdo {
        matches!(
            kind,
            "attributes"
                | "tabularSections"
                | "dimensions"
                | "resources"
                | "forms"
                | "commands"
                | "enumValues"
        )
    } else {
        matches!(
            kind,
            "Attribute"
                | "TabularSection"
                | "Dimension"
                | "Resource"
                | "Form"
                | "Command"
                | "EnumValue"
                | "Operation"
                | "Parameter"
                | "Column"
                | "AddressingAttribute"
        )
    }
}

impl Document {
    fn visit(&mut self, node: &Node, mdo: bool, depth: usize) -> Result<()> {
        require(depth <= 2 && structural(node, mdo))?;
        let id = uuid(node)?;
        if !mdo {
            require(node.attributes == 1)?;
        }
        self.ids.push(id);
        if self.ids.len() > 20_000 {
            return Err(Failure::Limit);
        }
        let children = if mdo {
            node
        } else {
            for part in &node.items {
                if matches!(
                    part.tag.as_str(),
                    "Properties" | "ChildObjects" | "InternalInfo"
                ) {
                    require(structural(part, false))?;
                }
                if part.tag != "ChildObjects" {
                    require(no_declaration(part))?
                }
            }
            let Some(group) = single(node, "ChildObjects", false)? else {
                return Ok(());
            };
            require(group.uuid.is_none())?;
            group
        };
        let mut siblings = HashSet::new();
        for child in &children.items {
            let tag = child.tag.as_str();
            if !mdo && tag == "Form" && child.uuid.is_none() {
                require(
                    depth == 0
                        && structural(child, false)
                        && child.items.is_empty()
                        && child.attributes == 0
                        && identifier(&child.text)
                        && siblings.insert(("Form", key(&child.text))),
                )?;
                self.forms.insert(child.text.clone(), None);
            } else if nested(tag, &node.tag, mdo, depth) && (mdo || child.uuid.is_some()) {
                require(child.uuid.is_some() && structural(child, mdo))?;
                let label = name(child, mdo)?;
                require(siblings.insert((tag, key(label))))?;
                if mdo && tag == "forms" {
                    self.forms.insert(label.to_owned(), Some(uuid(child)?));
                }
                self.visit(child, mdo, depth + 1)?;
            } else {
                require(no_declaration(child))?;
            }
        }
        Ok(())
    }

    pub(crate) fn parse(data: &[u8], kind: &str, expected: &str, mdo: bool) -> Result<Self> {
        let root = tree::<true>(data)?;
        let object = if mdo {
            require(root.space == Space::Mdo)?;
            &root
        } else {
            require(
                root.space == Space::Metadata
                    && root.tag == "MetaDataObject"
                    && root.uuid.is_none()
                    && root.items.len() == 1,
            )?;
            &root.items[0]
        };
        require(object.tag == kind && structural(object, mdo))?;
        let label = name(object, mdo)?;
        require(kind == "Configuration" || label == expected)?;
        let mut doc = Self::default();
        doc.visit(object, mdo, 0)?;
        Ok(doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const XML: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Document uuid="441eef26-f717-4189-a7f8-9aadfa29515a"><Properties><Name>Order</Name></Properties><ChildObjects><Form>Item</Form></ChildObjects></Document></MetaDataObject>"#;
    #[test]
    fn refuses_foreign_containers_namespaces_attributes_and_ambiguous_forms() {
        let good = Document::parse(XML.as_bytes(), "Document", "Order", false).unwrap();
        assert_eq!(good.ids.len(), 1);
        assert_eq!(good.forms["Item"], None);
        let id = &good.ids[0];
        for data in [
            XML.replace("8.3/MDClasses", "8.3/Other"),
            XML.replace("<Properties>", "<Properties xmlns='urn:foreign'>"),
            XML.replace("<Name>", "<Name xmlns='urn:foreign'>"),
            XML.replace("Order", "Alias"),
            XML.replace("Order", "Or<x/>der"),
            XML.replace("</Name>", "</Name><Name>Order</Name>"),
            XML.replace("uuid=", "xmlns:x='urn:other' x:uuid="),
            XML.replace("<ChildObjects>", "<ChildObjects xmlns='urn:other'>"),
            XML.replace("</Form>", "</Form><Form>item</Form>"),
            XML.replace("Item", "It<Reference/>em"),
            XML.replace(
                "</Properties>",
                &format!("<Other uuid='{id}'/></Properties>"),
            ),
            XML.replace(
                "</ChildObjects>",
                &format!("<Nested><Attribute uuid='{id}'/></Nested></ChildObjects>"),
            ),
            XML.replace(id, "00000000-0000-0000-0000-000000000000"),
            XML.replace("uuid=", "UUID="),
            format!("<!DOCTYPE MetaDataObject>{XML}"),
        ] {
            assert!(Document::parse(data.as_bytes(), "Document", "Order", false).is_err());
        }
    }
    #[test]
    fn mdo_needs_an_explicit_immediate_form_identity() {
        let data = r#"<md:Document xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass" uuid="441eef26-f717-4189-a7f8-9aadfa29515a"><name>Order</name><forms uuid="7623FD04-B2A2-47D6-BD32-3F6CEFF6A284"><name>Item</name></forms></md:Document>"#;
        let child = Document::parse(data.as_bytes(), "Document", "Order", true).unwrap();
        assert_eq!(
            child.forms["Item"].as_deref(),
            Some("7623fd04-b2a2-47d6-bd32-3f6ceff6a284")
        );
        for s in [
            data.replace("forms", "wrapper"),
            data.replace("<forms ", "<forms xmlns='urn:other' "),
            data.replace("uuid=\"7623", "value=\"7623"),
            data.replace("Item", "Other.Name"),
            data.replace("<name>", "<name xmlns='urn:other'>"),
        ] {
            assert!(Document::parse(s.as_bytes(), "Document", "Order", true).is_err());
        }
    }
}
