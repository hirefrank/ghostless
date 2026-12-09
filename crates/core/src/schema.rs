//! Shared metric constants and typed internal schemas.
//! Mirrors the core types and constants in `lib/ghostless/schema.py`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Structural rule display labels (exact order from `lib/ghostless/schema.py`).
pub const STRUCTURAL_RULE_LABELS: &[(&str, &str)] = &[
    ("cut-em-dash", "Cut em dashes"),
    ("add-em-dash", "Add em dashes"),
    ("cut-semicolon", "Cut semicolons"),
    ("cut-exclamation", "Cut exclamation marks"),
    ("split-paragraphs", "Split paragraphs"),
    ("merge-paragraphs", "Merge paragraphs"),
];

/// Two-direction voice metrics.
pub const BOTH_DIRECTIONS: &[&str] = &[
    "medianSentenceLength",
    "contractionsPer1k",
    "iPer1k",
    "questionsPer1k",
    "openerShare",
    "medianParagraphLength",
];

/// Metrics a manifest `overrides` entry may pin.
pub const OVERRIDABLE_METRICS: &[&str] = &[
    "medianSentenceLength",
    "contractionsPer1k",
    "iPer1k",
    "questionsPer1k",
    "openerShare",
    "medianParagraphLength",
    "emDashesPer1k",
];

/// Human-readable metric labels (exact order from `lib/ghostless/schema.py`).
pub const METRIC_LABELS: &[(&str, &str)] = &[
    ("medianSentenceLength", "median sentence length"),
    ("contractionsPer1k", "contractions per 1k"),
    ("iPer1k", "first-person I per 1k"),
    ("questionsPer1k", "questions per 1k"),
    ("openerShare", "And/But/So opener share"),
    ("medianParagraphLength", "median paragraph length"),
    ("emDashesPer1k", "em dashes per 1k"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Gold,
    Silver,
    Bronze,
    Edited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Prose,
    Spoken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pool {
    Rhythm,
    Diction,
    Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    AiFirst,
    WriterFirst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProvenanceOrigin {
    Unaided,
    WriterFirst,
    AiFirst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confirmation {
    None,
    Origin,
    Promoted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleKind {
    Cut,
    Add,
    Struct,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleStatus {
    Confirmed,
    Rejected,
    Retired,
    Hypothesis,
    Sparse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfidenceLevel {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BannedHit {
    pub tell: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructureHitDict {
    pub kind: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectResolveResult {
    pub project: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PingResult {
    pub version: String,
}

/// Bridge JSON-RPC-like request line (`{"id", "method", "params"}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeRequest {
    #[serde(default)]
    pub id: Value,
    #[serde(default)]
    pub method: Option<Value>,
    #[serde(default)]
    pub params: Option<Value>,
}

/// Bridge success response (`{"id", "ok": true, "result"}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeOkResponse<T: Serialize> {
    pub id: Value,
    pub ok: bool,
    pub result: T,
}

/// Bridge error response (`{"id", "ok": false, "error"}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeErrResponse {
    pub id: Value,
    pub ok: bool,
    pub error: String,
}
