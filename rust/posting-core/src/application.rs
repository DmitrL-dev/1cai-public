//! Metadata and reproducible results for the built-in expense application.
//! A receipt is a comparison target, never a program, starting state or signature.

use crate::{bsl, decode, ledger, register, MAX_SCENARIO};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_RECEIPT: usize = 64 * 1024;
const APPLICATION: &str = "rentgen.expense.application/1";
const MODEL: &str = "rentgen.expense.model/1";
const RECEIPT: &str = "rentgen.expense.replay-receipt/1";
const DOCUMENT: &str = "РасходнаяНакладная";
const INVALID: &str = "INVALID_RECEIPT";

// Every level has a closed set of fields. In particular, no untyped JSON map
// may silently collapse a duplicate key while decoding a supplied receipt.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Descriptor {
    pub schema: String,
    pub model: Model,
    pub model_sha256: String,
    pub source_sha256: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub schema: String,
    pub scenario_schema: String,
    pub trace_schema: String,
    pub document: String,
    pub types: Types,
    pub references: [Reference; 4],
    pub operations: [Operation; 2],
    pub limits: Limits,
    pub register: Register,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Types {
    pub code: Code,
    pub quantity: Quantity,
    pub revision: Revision,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Code {
    pub kind: String,
    pub alphabet: String,
    pub min_length: usize,
    pub max_length: usize,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quantity {
    pub kind: String,
    pub milli_per_unit: i64,
    pub min_opening_milli: i64,
    pub min_line_milli: i64,
    pub max_milli: i64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub kind: String,
    pub min: u32,
    pub max: u32,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub field: String,
    pub target: String,
    pub key_type: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub op: String,
    pub min_lines: usize,
    pub max_lines: usize,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub max_scenario_bytes: usize,
    pub min_opening: usize,
    pub max_opening: usize,
    pub unique_opening_sku: bool,
    pub max_commands: usize,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    pub schema: String,
    pub name: String,
    pub dimensions: [String; 2],
    pub resource: String,
    pub recorder: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub schema: String,
    pub application: Descriptor,
    pub scenario_sha256: String,
    pub report_sha256: String,
    pub register_sha256: String,
    /// One-based source line of each command's actual return, including rejections.
    pub decisions: Vec<usize>,
}

fn reference(field: &str, target: &str) -> Reference {
    Reference {
        field: field.into(),
        target: target.into(),
        key_type: "code".into(),
    }
}

fn model() -> Model {
    Model {
        schema: MODEL.into(),
        scenario_schema: ledger::SCENARIO_SCHEMA.into(),
        trace_schema: ledger::TRACE_SCHEMA.into(),
        document: DOCUMENT.into(),
        types: Types {
            code: Code {
                kind: "string".into(),
                alphabet: ledger::CODE_ALPHABET.into(),
                min_length: ledger::MIN_CODE_LEN,
                max_length: ledger::MAX_CODE_LEN,
            },
            quantity: Quantity {
                kind: "i64".into(),
                milli_per_unit: 1000,
                min_opening_milli: ledger::MIN_OPENING_MILLI,
                min_line_milli: ledger::MIN_LINE_MILLI,
                max_milli: ledger::MAX_MILLI,
            },
            revision: Revision {
                kind: "u32".into(),
                min: u32::MIN,
                max: ledger::MAX_COMMANDS as u32,
            },
        },
        references: [
            reference("warehouse", "Склад"),
            reference("opening[].sku", "Номенклатура"),
            reference("commands[].document", DOCUMENT),
            reference("commands[].lines[].sku", "opening[].sku"),
        ],
        operations: [
            Operation {
                op: ledger::POST.into(),
                min_lines: ledger::MIN_ITEMS,
                max_lines: ledger::MAX_ITEMS,
            },
            Operation {
                op: ledger::CANCEL.into(),
                min_lines: 0,
                max_lines: 0,
            },
        ],
        limits: Limits {
            max_scenario_bytes: MAX_SCENARIO,
            min_opening: ledger::MIN_ITEMS,
            max_opening: ledger::MAX_ITEMS,
            unique_opening_sku: true,
            max_commands: ledger::MAX_COMMANDS,
        },
        register: Register {
            schema: register::SCHEMA.into(),
            name: "ОстаткиТоваров".into(),
            dimensions: ["warehouse".into(), "sku".into()],
            resource: "delta_milli".into(),
            recorder: DOCUMENT.into(),
        },
    }
}

// Hash typed objects in declaration order, without the CLI's trailing LF.
fn digest(value: &impl Serialize) -> Result<String, &'static str> {
    let bytes = serde_json::to_vec(value).map_err(|_| "RECEIPT_ENCODING_FAILED")?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// Bind the model to the entire, byte-preserved client module, including its BOM.
pub fn describe() -> Result<Descriptor, &'static str> {
    let model = model();
    Ok(Descriptor {
        schema: APPLICATION.into(),
        model_sha256: digest(&model)?,
        model,
        source_sha256: format!("{:x}", Sha256::digest(bsl::MODULE.as_bytes())),
    })
}

/// Both engines must agree on every step before recording the full register.
pub fn attest(input: &[u8]) -> Result<Receipt, &'static str> {
    checked_receipt(input, bsl::inspect(input)?)
}

fn checked_receipt(input: &[u8], inspected: bsl::Inspection) -> Result<Receipt, &'static str> {
    let application = describe()?;
    let report = &inspected.report;
    if inspected.source.sha256 != application.source_sha256
        || crate::replay(input)? != inspected.report
    {
        return Err("BSL_MISMATCH");
    }
    let register = register::query(input, 0, report.scenario.commands.len())?;
    Ok(Receipt {
        schema: RECEIPT.into(),
        application,
        scenario_sha256: digest(&report.scenario)?,
        report_sha256: digest(report)?,
        register_sha256: digest(&register)?,
        decisions: inspected.decisions,
    })
}

fn valid_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

/// Recompute using only the local model, source and separately supplied scenario.
/// Matching self-reported hashes alone cannot establish a match.
pub fn verify(input: &[u8], supplied: &[u8]) -> Result<(), &'static str> {
    let receipt: Receipt = decode(supplied, MAX_RECEIPT).ok_or(INVALID)?;
    let application = &receipt.application;
    let model = &application.model;
    if receipt.schema != RECEIPT
        || application.schema != APPLICATION
        || model.schema != MODEL
        || model.scenario_schema != ledger::SCENARIO_SCHEMA
        || model.trace_schema != ledger::TRACE_SCHEMA
        || model.register.schema != register::SCHEMA
    {
        return Err("UNSUPPORTED_RECEIPT");
    }
    let hashes = [
        &application.model_sha256,
        &application.source_sha256,
        &receipt.scenario_sha256,
        &receipt.report_sha256,
        &receipt.register_sha256,
    ];
    if hashes.iter().any(|h| !valid_digest(h))
        || receipt.decisions.len() > ledger::MAX_COMMANDS
        || receipt.decisions.contains(&0)
    {
        return Err(INVALID);
    }
    if receipt != attest(input)? {
        return Err("RECEIPT_MISMATCH");
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn disagreement_on_an_intermediate_rejection_prevents_a_receipt() {
    let input = include_bytes!("../fixtures/expense.json");
    let mut observed = bsl::inspect(input).unwrap();
    observed.report.trace.steps[5].status = "UNKNOWN_SKU".into();
    assert_eq!(checked_receipt(input, observed), Err("BSL_MISMATCH"));
}
