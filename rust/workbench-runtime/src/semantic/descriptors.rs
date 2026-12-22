//! Bounded projection of an owner's own name, synonyms and fields. An
//! unrelated nested name in a type, form or rights document is not a field.
use super::{Failure, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use xml::reader::{ParserConfig2, XmlEvent};

pub(super) fn candidate(path: &str) -> Option<(&'static str, bool)> {
    if path == "Configuration.xml" {
        return Some(("Configuration", false));
    }
    if path == "Configuration/Configuration.mdo" {
        return Some(("Configuration", true));
    }
    let (folder, file) = path.split_once('/')?;
    let edt = if let Some((dir, name)) = file.split_once('/') {
        if name.strip_suffix(".mdo") == Some(dir) {
            true
        } else if name.strip_suffix(".xml") == Some(dir) {
            false
        } else {
            return None;
        }
    } else if file.ends_with(".xml") {
        false
    } else {
        return None;
    };
    let kind = match folder {
        "Catalogs" => "Catalog",
        "Documents" => "Document",
        "InformationRegisters" => "InformationRegister",
        "AccumulationRegisters" => "AccumulationRegister",
        "AccountingRegisters" => "AccountingRegister",
        "CalculationRegisters" => "CalculationRegister",
        "Enums" => "Enum",
        "ChartsOfAccounts" => "ChartOfAccounts",
        "ChartsOfCharacteristicTypes" => "ChartOfCharacteristicTypes",
        "ChartsOfCalculationTypes" => "ChartOfCalculationTypes",
        "BusinessProcesses" => "BusinessProcess",
        "Tasks" => "Task",
        "DataProcessors" => "DataProcessor",
        "Reports" => "Report",
        "CommonModules" => "CommonModule",
        "ExchangePlans" => "ExchangePlan",
        "Constants" => "Constant",
        "CommonForms" => "CommonForm",
        "CommonCommands" => "CommonCommand",
        "SettingsStorages" => "SettingsStorage",
        "SessionParameters" => "SessionParameter",
        "Roles" => "Role",
        "CommonTemplates" => "CommonTemplate",
        "FilterCriteria" => "FilterCriterion",
        "EventSubscriptions" => "EventSubscription",
        "ScheduledJobs" => "ScheduledJob",
        "FunctionalOptions" => "FunctionalOption",
        "FunctionalOptionsParameters" => "FunctionalOptionsParameter",
        "DefinedTypes" => "DefinedType",
        "Sequences" => "Sequence",
        "DocumentJournals" => "DocumentJournal",
        "CommandGroups" => "CommandGroup",
        "CommonAttributes" => "CommonAttribute",
        "Subsystems" => "Subsystem",
        "WebServices" => "WebService",
        "HTTPServices" => "HTTPService",
        "ExternalDataSources" => "ExternalDataSource",
        "IntegrationServices" => "IntegrationService",
        "WSReferences" => "WSReference",
        "XDTOPackages" => "XDTOPackage",
        _ => return None,
    };
    Some((kind, edt))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Name {
    pub name: String,
    pub synonyms: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Descriptor {
    pub owner: Name,
    pub uuid: Option<String>,
    pub fields: Vec<Name>,
}

#[derive(Default)]
struct Node {
    tag: String,
    attr_name: Option<String>,
    uuid: Option<String>,
    text: String,
    items: Vec<Node>,
}
impl Node {
    fn is(&self, name: &str) -> bool {
        self.tag.eq_ignore_ascii_case(name)
    }
    fn child(&self, name: &str) -> Option<&Node> {
        self.items.iter().find(|c| c.is(name))
    }
    fn scalar(&self, name: &str) -> Option<&str> {
        self.child(name)
            .map(|n| n.text.trim())
            .filter(|s| !s.is_empty())
    }
    fn aliases(&self) -> Result<Vec<String>> {
        let mut values = Vec::new();
        for node in self.items.iter().filter(|item| item.is("synonym")) {
            let start = values.len();
            for item in node.items.iter().filter(|i| i.is("item")) {
                if let Some(content) = item.scalar("content") {
                    values.push((item.scalar("lang").unwrap_or(""), content));
                }
            }
            if values.len() == start {
                let mut keys = node.items.iter().filter(|i| i.is("key"));
                for item in node.items.iter().filter(|i| i.is("value")) {
                    let key = keys.next().ok_or(Failure::InvalidSource)?;
                    if !item.text.trim().is_empty() {
                        values.push((key.text.trim(), item.text.trim()));
                    }
                }
                if keys.next().is_some() {
                    return Err(Failure::InvalidSource);
                }
            }
            if values.len() > 128 {
                return Err(Failure::Limit);
            }
        }
        values.sort_by_key(|(lang, _)| match *lang {
            "ru" => 0,
            "" => 1,
            _ => 2,
        });
        Ok(values
            .into_iter()
            .map(|(_, value)| value.to_owned())
            .collect())
    }
    fn label(&self) -> Result<Name> {
        let props = self.child("Properties").unwrap_or(self);
        let name = props
            .scalar("Name")
            .or(self.attr_name.as_deref())
            .unwrap_or("");
        Ok(Name {
            name: name.to_owned(),
            synonyms: props.aliases()?,
        })
    }
    fn fields(&self) -> &[Node] {
        &self.child("ChildObjects").unwrap_or(self).items
    }
}

fn decode(raw: &[u8]) -> Result<Cow<'_, str>> {
    if raw.starts_with(&[0xff, 0xfe]) || raw.starts_with(&[0xfe, 0xff]) {
        if !raw.len().is_multiple_of(2) {
            return Err(Failure::InvalidSource);
        }
        let unit = if raw[0] == 0xff {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        let units = raw[2..].as_chunks::<2>().0.iter().copied().map(unit);
        return char::decode_utf16(units)
            .collect::<std::result::Result<String, _>>()
            .map(Cow::Owned)
            .map_err(|_| Failure::InvalidSource);
    }
    let text = std::str::from_utf8(raw).map_err(|_| Failure::InvalidSource)?;
    Ok(Cow::Borrowed(text.strip_prefix('\u{feff}').unwrap_or(text)))
}

fn tree(raw: &[u8]) -> Result<Node> {
    let text = decode(raw)?;
    if text.contains("<!DOCTYPE") || text.contains('\0') {
        return Err(Failure::InvalidSource);
    }
    let parser = ParserConfig2::new()
        .allow_multiple_root_elements(false)
        .max_entity_expansion_depth(0)
        .override_encoding(Some(xml::Encoding::Utf8))
        .max_name_length(512)
        .max_attributes(128)
        .max_attribute_length(65536)
        .max_data_length(4 * 1024 * 1024)
        .create_reader(text.as_bytes());
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut nodes = 0;
    for event in parser {
        match event.map_err(|_| Failure::InvalidSource)? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                nodes += 1;
                if nodes > 50_000 || stack.len() >= 64 {
                    return Err(Failure::Limit);
                }
                let mut n = Node {
                    tag: name.local_name,
                    ..Default::default()
                };
                for a in attributes {
                    if a.name.namespace.is_some() {
                        continue;
                    }
                    match a.name.local_name.as_str() {
                        "uuid" if a.value.len() <= 256 => n.uuid = Some(a.value),
                        "name" if a.value.len() <= 4096 => n.attr_name = Some(a.value),
                        "uuid" | "name" => return Err(Failure::Limit),
                        _ => {}
                    }
                }
                stack.push(n);
            }
            XmlEvent::Characters(s) | XmlEvent::CData(s) | XmlEvent::Whitespace(s) => {
                if let Some(n) = stack.last_mut() {
                    if n.is("name")
                        || n.is("lang")
                        || n.is("content")
                        || n.is("key")
                        || n.is("value")
                    {
                        if n.text.len() + s.len() > 4096 {
                            return Err(Failure::Limit);
                        }
                        n.text.push_str(&s);
                    }
                }
            }
            XmlEvent::EndElement { .. } => {
                let n = stack.pop().ok_or(Failure::InvalidSource)?;
                let direct = stack.len() == 1;
                if let Some(parent) = stack.last_mut() {
                    // Drop unrelated subtrees as soon as they close.
                    if direct || relevant(&n.tag) {
                        parent.items.push(n);
                    }
                } else if root.replace(n).is_some() {
                    return Err(Failure::InvalidSource);
                }
            }
            _ => {}
        }
    }
    root.ok_or(Failure::InvalidSource)
}

fn relevant(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "properties"
            | "childobjects"
            | "name"
            | "synonym"
            | "item"
            | "lang"
            | "content"
            | "key"
            | "value"
            | "tabularsection"
            | "tabularsections"
            | "attribute"
            | "attributes"
            | "dimension"
            | "dimensions"
            | "resource"
            | "resources"
    )
}

pub(super) fn parse(raw: &[u8], kind: &str, edt: bool) -> Result<Descriptor> {
    let root = tree(raw)?;
    let node = if edt {
        if root.tag != kind
            || root.uuid.as_deref().is_none_or(str::is_empty)
            || root.scalar("name").is_none()
        {
            return Err(Failure::InvalidSource);
        }
        &root
    } else {
        if root.tag != "MetaDataObject" {
            return Err(Failure::InvalidSource);
        }
        let mut objects = root
            .items
            .iter()
            .filter(|c| !matches!(c.tag.as_str(), "InternalInfo" | "Properties"));
        let object = objects.next().ok_or(Failure::InvalidSource)?;
        if object.tag != kind || objects.next().is_some() || object.child("Properties").is_none() {
            return Err(Failure::InvalidSource);
        }
        object
    };
    let owner = node.label()?;
    if owner.name.is_empty() {
        return Err(Failure::InvalidSource);
    }
    let mut fields = vec![];
    for field in node.fields() {
        match field.tag.to_ascii_lowercase().as_str() {
            "attribute" | "attributes" | "dimension" | "dimensions" | "resource" | "resources" => {
                fields.push(field.label()?)
            }
            "tabularsection" | "tabularsections" => {
                for column in field
                    .fields()
                    .iter()
                    .filter(|c| c.is("attribute") || c.is("attributes"))
                {
                    fields.push(column.label()?);
                }
            }
            _ => {}
        }
    }
    Ok(Descriptor {
        owner,
        uuid: node.uuid.clone(),
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_encodings_multilingual_names_and_structural_fields() {
        let raw = r#"<MetaDataObject xmlns:v8="urn:v8"><Document uuid="observed">
        <Properties><Name>Поставка</Name><Synonym>
        <v8:item><v8:lang>en</v8:lang><v8:content>Delivery</v8:content></v8:item>
        <v8:item><v8:lang>ru</v8:lang><v8:content>Приёмка &amp; отгрузка</v8:content></v8:item>
        </Synonym><Type><Name>Hidden</Name></Type></Properties>
        <ChildObjects><Attribute><Properties><Name>Склад</Name></Properties></Attribute>
        <TabularSection><ChildObjects><Attribute><Properties><Name><![CDATA[Строка]]></Name></Properties></Attribute></ChildObjects></TabularSection>
        <Form><Attribute><Name>Trap</Name></Attribute></Form></ChildObjects></Document></MetaDataObject>"#;
        let utf16 = |bytes: fn(u16) -> [u8; 2]| {
            std::iter::once(0xfeff)
                .chain(raw.encode_utf16())
                .flat_map(bytes)
                .collect::<Vec<_>>()
        };
        for data in [
            raw.as_bytes().to_vec(),
            utf16(u16::to_le_bytes),
            utf16(u16::to_be_bytes),
        ] {
            let d = parse(&data, "Document", false).unwrap();
            assert_eq!(d.owner.name, "Поставка");
            assert_eq!(d.owner.synonyms, ["Приёмка & отгрузка", "Delivery"]);
            assert_eq!(
                d.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
                ["Склад", "Строка"]
            );
        }
    }
    #[test]
    fn wrong_owners_entities_and_decoys_cannot_become_objects() {
        for xml in ["<Document><Properties><Name>Wrong</Name></Properties></Document>",
            "<MetaDataObject><Catalog><Properties><Name>Wrong</Name></Properties></Catalog></MetaDataObject>",
            "<MetaDataObject><Document><Properties><Name>x</Name></Properties></Document><Other/></MetaDataObject>",
            "<!DOCTYPE x><MetaDataObject><Document><Properties><Name>x</Name></Properties></Document></MetaDataObject>",
            "<MetaDataObject><Document><Properties><Type><Name>Trap</Name></Type></Properties></Document></MetaDataObject>"] {
            assert_eq!(parse(xml.as_bytes(),"Document",false).unwrap_err(),Failure::InvalidSource);
        }
        assert_eq!(
            parse(b"<Catalog><name>x</name></Catalog>", "Catalog", true).unwrap_err(),
            Failure::InvalidSource
        );
        let deep = format!("{}{}", "<x>".repeat(65), "</x>".repeat(65));
        assert_eq!(
            parse(deep.as_bytes(), "Catalog", true).unwrap_err(),
            Failure::Limit
        );
        assert!(candidate("Documents/Order/Forms/Item/Ext/Form.xml").is_none());
        assert!(candidate("Catalogs/A/B.mdo").is_none());
        assert_eq!(candidate("Catalogs/A/A.mdo"), Some(("Catalog", true)));
        assert_eq!(
            candidate("InformationRegisters/R.xml"),
            Some(("InformationRegister", false))
        );
    }
}
