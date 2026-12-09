//! Shared metric constants and typed internal schemas.
//! Mirrors the core types and constants in `lib/ghostless/schema.py`.

use std::fmt;
use std::path::PathBuf;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::{Map, Value};

use crate::io::{format_python_float, round_half_to_even};

/// Structural rule display labels (exact order from `lib/ghostless/schema.py`).
pub const STRUCTURAL_RULE_LABELS: &[(&str, &str)] = &[
    ("cut-em-dash", "Cut em dashes"),
    ("add-em-dash", "Add em dashes"),
    ("cut-semicolon", "Cut semicolons"),
    ("cut-exclamation", "Cut exclamation marks"),
    ("split-paragraphs", "Split paragraphs"),
    ("merge-paragraphs", "Merge paragraphs"),
];

/// Look up the display label for a structural rule name.
pub fn structural_rule_label(name: &str) -> Option<&'static str> {
    STRUCTURAL_RULE_LABELS
        .iter()
        .find(|&&(k, _)| k == name)
        .map(|&(_, v)| v)
}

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

/// Look up the human-readable label for a metric key.
pub fn metric_label(key: &str) -> Option<&'static str> {
    METRIC_LABELS
        .iter()
        .find(|&&(k, _)| k == key)
        .map(|&(_, v)| v)
}

/// Numeric value preserving Python's `int` vs `float` distinction in JSON and string formatting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PyNumber {
    Int(i64),
    Float(f64),
}

impl PyNumber {
    /// Convert to `f64`.
    pub fn as_f64(self) -> f64 {
        match self {
            Self::Int(v) => v as f64,
            Self::Float(v) => v,
        }
    }

    /// Match Python's `_clean` / `_round_median`: integer when `value.is_integer()`,
    /// otherwise rounded to 4 decimal places with half-to-even rounding.
    pub fn clean(value: f64) -> Self {
        if value.is_finite()
            && value.fract() == 0.0
            && value >= (i64::MIN as f64)
            && value <= (i64::MAX as f64)
        {
            Self::Int(value as i64)
        } else {
            Self::Float(round_half_to_even(value, 4))
        }
    }
}

impl fmt::Display for PyNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::Float(v) => match format_python_float(*v) {
                Some(s) => f.write_str(&s),
                None => write!(f, "{v}"),
            },
        }
    }
}

impl Serialize for PyNumber {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Int(v) => serializer.serialize_i64(*v),
            Self::Float(v) => serializer.serialize_f64(*v),
        }
    }
}

impl<'de> Deserialize<'de> for PyNumber {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PyNumberVisitor;

        impl de::Visitor<'_> for PyNumberVisitor {
            type Value = PyNumber;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an integer or floating-point number")
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(PyNumber::Int(v))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                i64::try_from(v)
                    .map(PyNumber::Int)
                    .or_else(|_| Ok(PyNumber::Float(v as f64)))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(PyNumber::Float(v))
            }
        }

        deserializer.deserialize_any(PyNumberVisitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Gold,
    Silver,
    Bronze,
    Edited,
}

impl Tier {
    pub const ALL: [Self; 4] = [Self::Gold, Self::Silver, Self::Bronze, Self::Edited];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gold => "gold",
            Self::Silver => "silver",
            Self::Bronze => "bronze",
            Self::Edited => "edited",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "gold" => Some(Self::Gold),
            "silver" => Some(Self::Silver),
            "bronze" => Some(Self::Bronze),
            "edited" => Some(Self::Edited),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Prose,
    Spoken,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prose => "prose",
            Self::Spoken => "spoken",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "prose" => Some(Self::Prose),
            "spoken" => Some(Self::Spoken),
            _ => None,
        }
    }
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

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AiFirst => "ai-first",
            Self::WriterFirst => "writer-first",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "ai-first" => Some(Self::AiFirst),
            "writer-first" => Some(Self::WriterFirst),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProvenanceOrigin {
    Unaided,
    WriterFirst,
    AiFirst,
}

impl ProvenanceOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unaided => "unaided",
            Self::WriterFirst => "writer-first",
            Self::AiFirst => "ai-first",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "unaided" => Some(Self::Unaided),
            "writer-first" => Some(Self::WriterFirst),
            "ai-first" => Some(Self::AiFirst),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confirmation {
    None,
    Origin,
    Promoted,
}

impl Confirmation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Origin => "origin",
            Self::Promoted => "promoted",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "none" => Some(Self::None),
            "origin" => Some(Self::Origin),
            "promoted" => Some(Self::Promoted),
            _ => None,
        }
    }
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

impl ConfidenceLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestFile {
    pub kind: String,
    pub version: i64,
    pub weights: IndexMap<String, f64>,
    #[serde(rename = "goldVoiceMinimum")]
    pub gold_voice_minimum: i64,
    #[serde(rename = "updateCheck")]
    pub update_check: bool,
    #[serde(rename = "failUnder")]
    pub fail_under: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub root: PathBuf,
    pub weights: IndexMap<Tier, f64>,
    pub gold_voice_minimum: usize,
    pub fail_under: i64,
    pub update_check: bool,
    pub overrides: IndexMap<String, f64>,
    pub placeholder: String,
    pub pieces: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceJson {
    pub origin: Option<String>,
    pub confirmation: String,
    pub model: Option<String>,
    pub tool: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSaveResult {
    pub path: PathBuf,
    pub created: bool,
    pub appended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeNoteSaveResult {
    pub path: String,
    pub created: bool,
    pub appended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationResult {
    pub root: PathBuf,
    pub gitignore: PathBuf,
    pub changed: bool,
    pub legacy_removed: bool,
    pub created: Vec<String>,
    pub tracked: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Distribution {
    pub short: Option<f64>,
    pub medium: Option<f64>,
    pub long: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenerRates {
    pub and: Option<f64>,
    pub but: Option<f64>,
    pub so: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    #[serde(rename = "rhythmWords")]
    pub rhythm_words: f64,
    #[serde(rename = "rhythmSentences")]
    pub rhythm_sentences: PyNumber,
    #[serde(rename = "dictionWords")]
    pub diction_words: f64,
    #[serde(rename = "formatParagraphs")]
    pub format_paragraphs: PyNumber,
    #[serde(rename = "medianSentenceLength")]
    pub median_sentence_length: Option<PyNumber>,
    #[serde(rename = "sentenceLengthDistribution")]
    pub sentence_length_distribution: Distribution,
    #[serde(rename = "contractionsPer1k")]
    pub contractions_per_1k: Option<f64>,
    #[serde(rename = "iPer1k")]
    pub i_per_1k: Option<f64>,
    #[serde(rename = "emDashesPer1k")]
    pub em_dashes_per_1k: Option<f64>,
    #[serde(rename = "questionsPer1k")]
    pub questions_per_1k: Option<f64>,
    #[serde(rename = "medianParagraphLength")]
    pub median_paragraph_length: Option<PyNumber>,
    #[serde(rename = "openerShare")]
    pub opener_share: Option<f64>,
    pub openers: OpenerRates,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignaturePhrase {
    pub phrase: String,
    pub count: usize,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricBlock {
    pub metrics: Metrics,
    #[serde(rename = "signaturePhrases")]
    pub signature_phrases: Vec<SignaturePhrase>,
    #[serde(rename = "banList")]
    pub ban_list: Vec<String>,
    #[serde(rename = "tellsInUse")]
    pub tells_in_use: Vec<String>,
    #[serde(rename = "dictionEmpty")]
    pub diction_empty: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SectionBlock {
    pub pieces: usize,
    pub weighted: MetricBlock,
    pub unweighted: MetricBlock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierCounts {
    pub gold: usize,
    pub silver: usize,
    pub bronze: usize,
    pub edited: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceCounts {
    pub prose: TierCounts,
    pub spoken: TierCounts,
    pub learned: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceCounts {
    pub unaided: usize,
    #[serde(rename = "writer-first")]
    pub writer_first: usize,
    #[serde(rename = "ai-first")]
    pub ai_first: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditedPoolInfo {
    pub pieces: usize,
    #[serde(rename = "configuredWeight")]
    pub configured_weight: PyNumber,
    #[serde(rename = "countedWeight")]
    pub counted_weight: PyNumber,
    #[serde(rename = "maxShare")]
    pub max_share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileRow {
    pub path: String,
    pub tier: Tier,
    pub kind: Kind,
    pub section: Option<String>,
    pub weight: f64,
    pub words: usize,
    pub learned: bool,
    pub origin: Option<String>,
    pub confirmation: Option<String>,
    pub model: Option<String>,
    pub tool: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfidenceMinimums {
    pub words: usize,
    pub pieces: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusConfidence {
    pub level: ConfidenceLevel,
    pub trustworthy: bool,
    pub pieces: usize,
    pub words: usize,
    #[serde(rename = "writtenWords")]
    pub written_words: usize,
    pub sentences: usize,
    pub minimums: ConfidenceMinimums,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordCount {
    pub word: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovedSpan {
    pub tokens: usize,
    pub text: String,
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenAlignment {
    pub deletions: usize,
    pub insertions: usize,
    pub replacements: usize,
    #[serde(rename = "movedTokens")]
    pub moved_tokens: usize,
    #[serde(rename = "movedSpans")]
    pub moved_spans: Vec<MovedSpan>,
    #[serde(rename = "unchangedTokens")]
    pub unchanged_tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffSummary {
    #[serde(rename = "wordsBefore")]
    pub words_before: usize,
    #[serde(rename = "wordsAfter")]
    pub words_after: usize,
    #[serde(rename = "wordsRemoved")]
    pub words_removed: usize,
    #[serde(rename = "wordsAdded")]
    pub words_added: usize,
    #[serde(rename = "medianSentenceLengthBefore")]
    pub median_sentence_length_before: Option<PyNumber>,
    #[serde(rename = "medianSentenceLengthAfter")]
    pub median_sentence_length_after: Option<PyNumber>,
    #[serde(rename = "contractionsPer1kBefore")]
    pub contractions_per_1k_before: Option<f64>,
    #[serde(rename = "contractionsPer1kAfter")]
    pub contractions_per_1k_after: Option<f64>,
    #[serde(rename = "removedWords")]
    pub removed_words: Vec<WordCount>,
    #[serde(rename = "addedWords")]
    pub added_words: Vec<WordCount>,
    #[serde(rename = "tokenEdits")]
    pub token_edits: usize,
    #[serde(rename = "unchangedTokens")]
    pub unchanged_tokens: usize,
    pub deletions: usize,
    pub insertions: usize,
    pub replacements: usize,
    #[serde(rename = "movedTokens")]
    pub moved_tokens: usize,
    #[serde(rename = "movedSpans")]
    pub moved_spans: Vec<MovedSpan>,
    #[serde(rename = "editRate")]
    pub edit_rate: f64,
    #[serde(rename = "editRateDenominator")]
    pub edit_rate_denominator: usize,
    #[serde(rename = "paragraphsBefore")]
    pub paragraphs_before: usize,
    #[serde(rename = "paragraphsAfter")]
    pub paragraphs_after: usize,
    #[serde(rename = "sentencesBefore")]
    pub sentences_before: usize,
    #[serde(rename = "sentencesAfter")]
    pub sentences_after: usize,
    #[serde(rename = "structuralChanges")]
    pub structural_changes: Vec<Map<String, Value>>,
    #[serde(rename = "structuralChangeCount")]
    pub structural_change_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditLearnEntry {
    pub slug: String,
    pub date: Value,
    pub section: Value,
    pub origin: Option<ProvenanceOrigin>,
    pub confirmation: Confirmation,
    pub model: Option<String>,
    pub tool: Option<String>,
    pub tier: Tier,
    #[serde(rename = "wordsBefore")]
    pub words_before: usize,
    #[serde(rename = "wordsAfter")]
    pub words_after: usize,
    #[serde(rename = "wordsRemoved")]
    pub words_removed: usize,
    #[serde(rename = "wordsAdded")]
    pub words_added: usize,
    #[serde(rename = "medianSentenceLengthBefore")]
    pub median_sentence_length_before: Option<PyNumber>,
    #[serde(rename = "medianSentenceLengthAfter")]
    pub median_sentence_length_after: Option<PyNumber>,
    #[serde(rename = "contractionsPer1kBefore")]
    pub contractions_per_1k_before: Option<f64>,
    #[serde(rename = "contractionsPer1kAfter")]
    pub contractions_per_1k_after: Option<f64>,
    #[serde(rename = "removedWords")]
    pub removed_words: Vec<WordCount>,
    #[serde(rename = "addedWords")]
    pub added_words: Vec<WordCount>,
    #[serde(rename = "tokenEdits")]
    pub token_edits: usize,
    #[serde(rename = "unchangedTokens")]
    pub unchanged_tokens: usize,
    pub deletions: usize,
    pub insertions: usize,
    pub replacements: usize,
    #[serde(rename = "movedTokens")]
    pub moved_tokens: usize,
    #[serde(rename = "movedSpans")]
    pub moved_spans: Vec<MovedSpan>,
    #[serde(rename = "editRate")]
    pub edit_rate: f64,
    #[serde(rename = "editRateDenominator")]
    pub edit_rate_denominator: usize,
    #[serde(rename = "paragraphsBefore")]
    pub paragraphs_before: usize,
    #[serde(rename = "paragraphsAfter")]
    pub paragraphs_after: usize,
    #[serde(rename = "sentencesBefore")]
    pub sentences_before: usize,
    #[serde(rename = "sentencesAfter")]
    pub sentences_after: usize,
    #[serde(rename = "structuralChanges")]
    pub structural_changes: Vec<Map<String, Value>>,
    #[serde(rename = "structuralChangeCount")]
    pub structural_change_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct EditSummary {
    pub learns: Vec<EditLearnEntry>,
    #[serde(rename = "repeatedRemovals")]
    pub repeated_removals: IndexMap<String, usize>,
    #[serde(rename = "repeatedAdditions")]
    pub repeated_additions: IndexMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleExample {
    pub slug: String,
    pub receipt: String,
    pub before_snippet: String,
    pub after_snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleCounterexample {
    pub slug: String,
    pub receipt: String,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleCandidate {
    pub id: String,
    pub kind: String,
    pub word: String,
    pub support: usize,
    #[serde(rename = "minimumSupport")]
    pub minimum_support: usize,
    pub pieces: Vec<String>,
    pub receipts: Vec<String>,
    pub sections: Vec<String>,
    pub origins: Vec<String>,
    pub examples: Vec<RuleExample>,
    pub counterexamples: Vec<RuleCounterexample>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmedRule {
    pub id: String,
    pub kind: String,
    pub word: String,
    pub support: usize,
    #[serde(rename = "minimumSupport")]
    pub minimum_support: usize,
    pub pieces: Vec<String>,
    pub receipts: Vec<String>,
    pub sections: Vec<String>,
    pub origins: Vec<String>,
    pub examples: Vec<RuleExample>,
    pub counterexamples: Vec<RuleCounterexample>,
    pub scope: Option<String>,
    #[serde(rename = "confirmedAt")]
    pub confirmed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuppressedRule {
    pub id: String,
    pub kind: String,
    pub word: String,
    pub status: String,
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSummary {
    #[serde(rename = "minimumSupport")]
    pub minimum_support: usize,
    pub confirmed: Vec<ConfirmedRule>,
    pub hypotheses: Vec<RuleCandidate>,
    pub rejected: Vec<SuppressedRule>,
    pub retired: Vec<SuppressedRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecksSummary {
    pub confirmed: Vec<Map<String, Value>>,
    pub pending: Vec<Map<String, Value>>,
    pub rejected: Vec<Map<String, Value>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledStats {
    #[serde(rename = "schemaVersion")]
    pub schema_version: i64,
    pub weights: IndexMap<String, f64>,
    #[serde(rename = "goldVoiceMinimum")]
    pub gold_voice_minimum: usize,
    #[serde(rename = "goldPieces")]
    pub gold_pieces: usize,
    #[serde(rename = "bronzeFormatOnly")]
    pub bronze_format_only: bool,
    pub edited: EditedPoolInfo,
    pub counts: PieceCounts,
    pub provenance: ProvenanceCounts,
    pub files: Vec<FileRow>,
    pub weighted: MetricBlock,
    pub unweighted: MetricBlock,
    #[serde(rename = "byTier")]
    pub by_tier: IndexMap<String, MetricBlock>,
    pub sections: IndexMap<String, SectionBlock>,
    pub warnings: Vec<String>,
    pub edits: EditSummary,
    #[serde(rename = "generatedAt", skip_serializing_if = "Option::is_none")]
    pub generated_at: Option<String>,
    #[serde(rename = "failUnder", skip_serializing_if = "Option::is_none")]
    pub fail_under: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overrides: Option<IndexMap<String, f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<RuleSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<ChecksSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audience: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JudgeCheck {
    pub metric: String,
    pub label: String,
    pub target: PyNumber,
    pub actual: PyNumber,
    pub low: f64,
    pub high: f64,
    pub status: String,
    pub penalty: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BannedHit {
    pub tell: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmedRuleHit {
    pub id: String,
    pub word: String,
    pub scope: Option<String>,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructureHitDict {
    pub kind: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JudgeReport {
    pub ok: bool,
    pub score: i64,
    #[serde(rename = "failUnder")]
    pub fail_under: i64,
    #[serde(rename = "reviewRequired", skip_serializing_if = "Option::is_none")]
    pub review_required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assessment: Option<String>,
    pub section: String,
    pub checks: Vec<JudgeCheck>,
    pub banned: Vec<BannedHit>,
    #[serde(rename = "confirmedRules")]
    pub confirmed_rules: Vec<ConfirmedRuleHit>,
    pub structure: Vec<StructureHitDict>,
    pub placeholders: Vec<String>,
    pub draft: Map<String, Value>,
    pub targets: Map<String, Value>,
    pub confidence: CorpusConfidence,
    #[serde(rename = "lowConfidence")]
    pub low_confidence: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
    #[serde(rename = "staleSources", skip_serializing_if = "Option::is_none")]
    pub stale_sources: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmedCheckView {
    pub id: String,
    pub text: Option<String>,
    pub span: String,
    pub polarity: String,
    pub section: Option<String>,
    pub pass: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeBuildSummary {
    #[serde(rename = "goldPieces")]
    pub gold_pieces: usize,
    pub counts: PieceCounts,
    #[serde(rename = "bronzeFormatOnly")]
    pub bronze_format_only: bool,
    pub warnings: Vec<String>,
    #[serde(rename = "generatedAt")]
    pub generated_at: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldoutCase {
    pub slug: String,
    pub section: Option<String>,
    pub before: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckGradeItem {
    pub check: String,
    pub text: String,
    pub slug: String,
    pub case: String,
    pub pass: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeReport {
    pub passes: usize,
    pub total: usize,
    pub label: Option<String>,
    pub session: Option<String>,
    pub fresh: bool,
    #[serde(rename = "skillSha256")]
    pub skill_sha256: Option<String>,
    #[serde(rename = "skillFiles")]
    pub skill_files: IndexMap<String, Option<String>>,
    #[serde(rename = "guideSha256")]
    pub guide_sha256: Option<String>,
    pub items: Vec<CheckGradeItem>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalTrainSummary {
    pub pieces: usize,
    pub words: usize,
    #[serde(rename = "writtenWords")]
    pub written_words: usize,
    pub sentences: usize,
    pub confidence: ConfidenceLevel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoldoutSummary {
    pub pieces: usize,
    pub judged: usize,
    #[serde(rename = "meanScore")]
    pub mean_score: Option<f64>,
    #[serde(rename = "minScore")]
    pub min_score: Option<f64>,
    #[serde(rename = "maxScore")]
    pub max_score: Option<f64>,
    #[serde(rename = "meanEditRate")]
    pub mean_edit_rate: Option<f64>,
    #[serde(rename = "passRate")]
    pub pass_rate: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreGroup {
    pub count: usize,
    #[serde(rename = "meanScore")]
    pub mean_score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcceptanceSummary {
    pub threshold: f64,
    pub accepted: ScoreGroup,
    pub revised: ScoreGroup,
    #[serde(rename = "scoreGap")]
    pub score_gap: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorrelationSummary {
    pub pearson: Option<f64>,
    pub spearman: Option<f64>,
    pub n: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum EvalItem {
    Piece {
        path: String,
        section: Option<String>,
        words: usize,
        score: Option<i64>,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Edit {
        slug: String,
        section: Option<String>,
        origin: Option<String>,
        words: usize,
        score: Option<i64>,
        ok: bool,
        #[serde(rename = "editRate")]
        edit_rate: f64,
        accepted: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

impl EvalItem {
    pub fn score(&self) -> Option<i64> {
        match self {
            Self::Piece { score, .. } | Self::Edit { score, .. } => *score,
        }
    }

    pub fn ok(&self) -> bool {
        match self {
            Self::Piece { ok, .. } | Self::Edit { ok, .. } => *ok,
        }
    }

    pub fn edit_rate(&self) -> Option<f64> {
        match self {
            Self::Edit { edit_rate, .. } => Some(*edit_rate),
            Self::Piece { .. } => None,
        }
    }

    pub fn accepted(&self) -> bool {
        match self {
            Self::Edit { accepted, .. } => *accepted,
            Self::Piece { .. } => false,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Piece { error, .. } | Self::Edit { error, .. } => error.as_deref(),
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Edit { slug, .. } if !slug.is_empty() => slug,
            Self::Piece { path, .. } if !path.is_empty() => path,
            _ => "?",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoldoutEval {
    pub pieces: usize,
    pub train: EvalTrainSummary,
    pub summary: HoldoutSummary,
    pub items: Vec<EvalItem>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EvalReport {
    pub ok: bool,
    pub mode: String,
    pub cv: bool,
    pub error: Option<String>,
    pub seed: i64,
    #[serde(rename = "totalCount")]
    pub total_count: usize,
    #[serde(rename = "holdoutCount")]
    pub holdout_count: usize,
    pub train: Option<EvalTrainSummary>,
    pub holdout: Option<HoldoutSummary>,
    pub correlation: Option<CorrelationSummary>,
    pub acceptance: Option<AcceptanceSummary>,
    pub direction: String,
    pub verdict: String,
    pub items: Vec<EvalItem>,
    pub holdouts: Option<HoldoutEval>,
    #[serde(rename = "confirmedChecks")]
    pub confirmed_checks: Option<GradeReport>,
    pub notes: Vec<String>,
}

impl Serialize for EvalReport {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(None)?;
        if !self.ok {
            map.serialize_entry("ok", &self.ok)?;
            map.serialize_entry("mode", &self.mode)?;
            map.serialize_entry("cv", &self.cv)?;
            if let Some(ref error) = self.error {
                map.serialize_entry("error", error)?;
            }
            map.serialize_entry("seed", &self.seed)?;
            map.serialize_entry("totalCount", &self.total_count)?;
            map.serialize_entry("holdoutCount", &self.holdout_count)?;
            map.serialize_entry("train", &self.train)?;
            map.serialize_entry("holdout", &self.holdout)?;
            map.serialize_entry("correlation", &self.correlation)?;
            map.serialize_entry("acceptance", &self.acceptance)?;
            map.serialize_entry("direction", &self.direction)?;
            map.serialize_entry("verdict", &self.verdict)?;
            map.serialize_entry("items", &self.items)?;
            map.serialize_entry("notes", &self.notes)?;
            map.serialize_entry("holdouts", &self.holdouts)?;
            if let Some(ref checks) = self.confirmed_checks {
                map.serialize_entry("confirmedChecks", checks)?;
            }
        } else if self.mode == "holdouts" {
            map.serialize_entry("ok", &self.ok)?;
            map.serialize_entry("mode", &self.mode)?;
            map.serialize_entry("cv", &self.cv)?;
            map.serialize_entry("seed", &self.seed)?;
            map.serialize_entry("totalCount", &self.total_count)?;
            map.serialize_entry("holdoutCount", &self.holdout_count)?;
            map.serialize_entry("train", &self.train)?;
            map.serialize_entry("holdout", &self.holdout)?;
            map.serialize_entry("correlation", &self.correlation)?;
            map.serialize_entry("acceptance", &self.acceptance)?;
            map.serialize_entry("direction", &self.direction)?;
            map.serialize_entry("verdict", &self.verdict)?;
            map.serialize_entry("items", &self.items)?;
            map.serialize_entry("holdouts", &self.holdouts)?;
            if let Some(ref checks) = self.confirmed_checks {
                map.serialize_entry("confirmedChecks", checks)?;
            }
            map.serialize_entry("notes", &self.notes)?;
        } else if self.mode == "prose" {
            // Python `_evaluate_prose` builds the dict without `cv`, then `evaluate`
            // appends `cv`, `holdouts`, and `confirmedChecks` after `notes`.
            map.serialize_entry("ok", &self.ok)?;
            map.serialize_entry("mode", &self.mode)?;
            map.serialize_entry("seed", &self.seed)?;
            map.serialize_entry("totalCount", &self.total_count)?;
            map.serialize_entry("holdoutCount", &self.holdout_count)?;
            map.serialize_entry("train", &self.train)?;
            map.serialize_entry("holdout", &self.holdout)?;
            map.serialize_entry("correlation", &self.correlation)?;
            map.serialize_entry("acceptance", &self.acceptance)?;
            map.serialize_entry("direction", &self.direction)?;
            map.serialize_entry("verdict", &self.verdict)?;
            map.serialize_entry("items", &self.items)?;
            map.serialize_entry("notes", &self.notes)?;
            map.serialize_entry("cv", &self.cv)?;
            map.serialize_entry("holdouts", &self.holdouts)?;
            if let Some(ref checks) = self.confirmed_checks {
                map.serialize_entry("confirmedChecks", checks)?;
            }
        } else {
            // Edits mode (`_finalize_edits_report` + `holdouts`, `confirmedChecks`).
            map.serialize_entry("ok", &self.ok)?;
            map.serialize_entry("mode", &self.mode)?;
            map.serialize_entry("cv", &self.cv)?;
            map.serialize_entry("seed", &self.seed)?;
            map.serialize_entry("totalCount", &self.total_count)?;
            map.serialize_entry("holdoutCount", &self.holdout_count)?;
            map.serialize_entry("train", &self.train)?;
            map.serialize_entry("holdout", &self.holdout)?;
            map.serialize_entry("correlation", &self.correlation)?;
            map.serialize_entry("acceptance", &self.acceptance)?;
            map.serialize_entry("direction", &self.direction)?;
            map.serialize_entry("verdict", &self.verdict)?;
            map.serialize_entry("items", &self.items)?;
            map.serialize_entry("notes", &self.notes)?;
            map.serialize_entry("holdouts", &self.holdouts)?;
            if let Some(ref checks) = self.confirmed_checks {
                map.serialize_entry("confirmedChecks", checks)?;
            }
        }
        map.end()
    }
}
