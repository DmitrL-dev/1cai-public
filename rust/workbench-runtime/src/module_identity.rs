//! Shape of a module and the independently read descriptor evidence.
//! A path can select candidates. Only an XML declaration can supply a UUID.
use crate::{
    edt::identifier,
    revision::{hash, uuid},
};
use serde::{Deserialize, Serialize};

pub(crate) fn folder_kind(folder: &str) -> Option<&'static str> {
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
    Some(kind)
}

#[derive(Debug)]
pub(crate) struct Target<'a> {
    pub root: String,
    pub kind: &'static str,
    pub name: &'a str,
    pub form: Option<(&'a str, String)>,
}

/// Paths are exact catalogue spellings, including the layer.
pub(crate) fn target<'a>(path: &'a str, format: &str, encoding: &str) -> Option<Target<'a>> {
    let mdo = match (format, encoding) {
        ("edt", "mdo") => true,
        ("designer_xml" | "edt", "xml") => false,
        _ => return None,
    };
    let (layer, relative) = path.split_once('/')?;
    let (folder, rest) = relative.split_once('/')?;
    let (name, tail) = rest.split_once('/')?;
    let kind = folder_kind(folder)?;
    if !identifier(name) {
        return None;
    }
    let prefix = format!("{layer}/{folder}/{name}");
    let root = if mdo {
        format!("{prefix}/{name}.mdo")
    } else {
        format!("{prefix}.xml")
    };
    let parts: Vec<_> = tail.split('/').collect();
    let form = match (mdo, parts.as_slice()) {
        (true, ["Forms", f, "Module.bsl"]) | (false, ["Forms", f, "Ext", "Form", "Module.bsl"])
            if identifier(f) && !matches!(kind, "CommonModule" | "CommonForm") =>
        {
            let child = if mdo {
                root.clone()
            } else {
                format!("{prefix}/Forms/{f}.xml")
            };
            Some((*f, child))
        }
        (false, ["Ext", "Form", "Module.bsl"]) if kind == "CommonForm" => None,
        (true, ["Module.bsl"]) | (false, ["Ext", "Module.bsl"])
            if kind == "CommonModule" || (mdo && kind == "CommonForm") =>
        {
            None
        }
        (true, [file]) | (false, ["Ext", file]) if object_module(kind, file) => None,
        _ => return None,
    };
    Some(Target {
        root,
        kind,
        name,
        form,
    })
}

fn object_module(kind: &str, file: &str) -> bool {
    match file {
        "ObjectModule.bsl" => matches!(
            kind,
            "Catalog"
                | "Document"
                | "ChartOfAccounts"
                | "ChartOfCharacteristicTypes"
                | "ChartOfCalculationTypes"
                | "ExchangePlan"
                | "Task"
                | "BusinessProcess"
                | "DataProcessor"
                | "Report"
        ),
        "ManagerModule.bsl" => matches!(
            kind,
            "Catalog"
                | "Document"
                | "ChartOfAccounts"
                | "ChartOfCharacteristicTypes"
                | "ChartOfCalculationTypes"
                | "ExchangePlan"
                | "Task"
                | "BusinessProcess"
                | "DataProcessor"
                | "Report"
                | "InformationRegister"
                | "AccumulationRegister"
                | "AccountingRegister"
                | "CalculationRegister"
                | "Enum"
                | "DocumentJournal"
        ),
        "RecordSetModule.bsl" => matches!(
            kind,
            "InformationRegister"
                | "AccumulationRegister"
                | "AccountingRegister"
                | "CalculationRegister"
        ),
        _ => false,
    }
}

/// Maximum number of module paths returned in a single descriptor review.
pub const MAX_LINKED_MODULES: usize = 32;

pub(crate) fn valid_uuid(s: &str) -> bool {
    uuid(s) && s != "00000000-0000-0000-0000-000000000000"
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Object {
    pub path: String,
    pub sha256: String,
    pub kind: String,
    pub name: String,
    pub uuid: String,
}

impl Object {
    fn matches(&self, path: &str, kind: &str, name: &str) -> bool {
        self.path == path
            && self.kind == kind
            && self.name == name
            && valid_uuid(&self.uuid)
            && hash(&self.sha256)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub project_id: String,
    pub snapshot: String,
    pub path: String,
    pub sha256: String,
    pub source_format: String,
    pub encoding: String,
    pub object: Object,
    pub owner: Option<Object>,
}

impl Binding {
    pub(crate) fn valid(&self) -> bool {
        let Some(t) = target(&self.path, &self.source_format, &self.encoding) else {
            return false;
        };
        if !uuid(&self.project_id) || !hash(&self.snapshot) || !hash(&self.sha256) {
            return false;
        }
        match (&t.form, &self.owner) {
            (None, None) => self.object.matches(&t.root, t.kind, t.name),
            (Some((name, path)), Some(owner)) => {
                self.object.matches(path, "Form", name)
                    && owner.matches(&t.root, t.kind, t.name)
                    && owner.uuid != self.object.uuid
                    && (owner.path != self.object.path || owner.sha256 == self.object.sha256)
            }
            _ => false,
        }
    }
}
