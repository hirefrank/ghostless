//! In-process voice judging and build handlers backed by `ghostless-core` with
//! mtime-keyed `voice-stats.json` caching (Plan Section 6).
//!
//! Produces the exact same `JudgeReport` numbers and fields as
//! `ghostless judge --json`, enriched with `availableSections` and
//! `confirmedChecks` (matching `crates/cli/src/bridge.rs::Worker::judge`).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ghostless_core::build::{build_voice, stale_inputs};
use ghostless_core::checks::{checks_summary, passes_check};
use ghostless_core::judge::{JudgeOptions, judge_text as core_judge_text};
use ghostless_core::paths::{expanduser, find_project_with_source};
use ghostless_core::project::load_manifest;
use ghostless_core::schema::{BridgeBuildSummary, ConfirmedCheckView, JudgeReport};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::StudioError;

/// Error message returned when `voice-stats.json` has not been built yet.
pub const NEEDS_BUILD_ERROR: &str = "No voice-stats.json yet. Run build first.";

/// Mtime-keyed in-memory cache of compiled `voice-stats.json` objects per project root.
#[derive(Debug, Default)]
pub struct StatsCache {
    entries: HashMap<PathBuf, (SystemTime, Map<String, Value>)>,
    hits: u64,
    misses: u64,
}

impl StatsCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of cache hits served without re-parsing `voice-stats.json`.
    #[must_use]
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// Number of cache misses that loaded `voice-stats.json` from disk.
    #[must_use]
    pub fn misses(&self) -> u64 {
        self.misses
    }

    /// Drop any cached stats for `root`.
    pub fn invalidate(&mut self, root: &Path) {
        self.entries.remove(root);
    }

    /// Drop all cached stats entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn load(&mut self, root: &Path) -> Result<Option<Map<String, Value>>, StudioError> {
        let path = root.join("voice-stats.json");
        let mtime = match fs::metadata(&path).and_then(|meta| meta.modified()) {
            Ok(mt) => mt,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                self.entries.remove(root);
                return Ok(None);
            }
            Err(err) => return Err(StudioError::from(err)),
        };

        if let Some((cached_mtime, cached_stats)) = self.entries.get(root)
            && *cached_mtime == mtime
        {
            self.hits += 1;
            return Ok(Some(cached_stats.clone()));
        }

        let loaded = read_json_object(&path)?;
        self.misses += 1;
        self.entries
            .insert(root.to_path_buf(), (mtime, loaded.clone()));
        Ok(Some(loaded))
    }
}

/// Full judge payload returned by `judge_text` when `voice-stats.json` exists.
///
/// Flattens `ghostless_core::schema::JudgeReport` verbatim so every scored field
/// matches `ghostless judge --json`, while adding inspector UI metadata
/// (`availableSections` and `confirmedChecks`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioJudgeReport {
    #[serde(flatten)]
    pub report: JudgeReport,
    pub available_sections: Vec<String>,
    pub confirmed_checks: Vec<ConfirmedCheckView>,
}

/// IPC response for `judge_text`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StudioJudgeResponse {
    Report(Box<StudioJudgeReport>),
    NeedsBuild {
        #[serde(rename = "needsBuild")]
        needs_build: bool,
        error: String,
    },
}

impl StudioJudgeResponse {
    /// Access the underlying `JudgeReport` if `voice-stats.json` was present.
    #[must_use]
    pub fn report(&self) -> Option<&JudgeReport> {
        match self {
            Self::Report(full) => Some(&full.report),
            Self::NeedsBuild { .. } => None,
        }
    }

    /// Returns `true` when the project needs `ghostless build` before judging.
    #[must_use]
    pub fn is_needs_build(&self) -> bool {
        matches!(
            self,
            Self::NeedsBuild {
                needs_build: true,
                ..
            }
        )
    }
}

/// Judge draft text in-process against `project` using an mtime-keyed [`StatsCache`].
pub fn judge_text_with_cache(
    cache: &mut StatsCache,
    project: &Path,
    text: &str,
    section: Option<&str>,
) -> Result<StudioJudgeResponse, StudioError> {
    let expanded = expanduser(project);
    let (root, _source) = find_project_with_source(Some(&expanded))?;

    let Some(stats) = cache.load(&root)? else {
        return Ok(StudioJudgeResponse::NeedsBuild {
            needs_build: true,
            error: NEEDS_BUILD_ERROR.to_string(),
        });
    };

    let manifest = load_manifest(&root)?;
    let mut overrides_map = Map::new();
    for (key, value) in &manifest.overrides {
        if let Some(num) = serde_json::Number::from_f64(*value) {
            overrides_map.insert(key.clone(), Value::Number(num));
        }
    }

    let effective_section = section.filter(|s| !s.is_empty());
    let opts = JudgeOptions {
        section: effective_section,
        fail_under: manifest.fail_under,
        overrides: Some(&overrides_map),
        placeholder: Some(&manifest.placeholder),
    };

    let mut report = core_judge_text(text, &stats, &opts)?;
    let stale = stale_inputs(&root);
    report.stale = Some(!stale.is_empty());
    report.stale_sources = Some(stale);

    let mut available_sections: Vec<String> = stats
        .get("sections")
        .and_then(Value::as_object)
        .map(|sections| sections.keys().cloned().collect())
        .unwrap_or_default();
    available_sections.sort();

    let confirmed_checks = confirmed_checks_for(&root, text, effective_section)?;

    Ok(StudioJudgeResponse::Report(Box::new(StudioJudgeReport {
        report,
        available_sections,
        confirmed_checks,
    })))
}

/// Stateless convenience wrapper around [`judge_text_with_cache`].
pub fn judge_text(
    project: &Path,
    text: &str,
    section: Option<&str>,
) -> Result<StudioJudgeResponse, StudioError> {
    let mut cache = StatsCache::new();
    judge_text_with_cache(&mut cache, project, text, section)
}

/// Rebuild a voice project's stats and guide in-process, invalidating `cache`.
pub fn build_voice_with_cache(
    cache: &mut StatsCache,
    project: &Path,
) -> Result<BridgeBuildSummary, StudioError> {
    let expanded = expanduser(project);
    let (root, _source) = find_project_with_source(Some(&expanded))?;
    cache.invalidate(&root);
    let stats = build_voice(&root)?;
    Ok(BridgeBuildSummary {
        gold_pieces: stats.gold_pieces,
        counts: stats.counts,
        bronze_format_only: stats.bronze_format_only,
        warnings: stats.warnings,
        generated_at: stats.generated_at,
    })
}

/// Stateless convenience wrapper around [`build_voice_with_cache`].
pub fn build_voice_project(project: &Path) -> Result<BridgeBuildSummary, StudioError> {
    let mut cache = StatsCache::new();
    build_voice_with_cache(&mut cache, project)
}

fn confirmed_checks_for(
    root: &Path,
    text: &str,
    section: Option<&str>,
) -> Result<Vec<ConfirmedCheckView>, StudioError> {
    let summary = checks_summary(root)?;
    let mut results = Vec::new();
    for check in summary.confirmed {
        let scope = check
            .get("section")
            .and_then(Value::as_str)
            .map(str::to_string);
        if scope.is_some() && scope.as_deref() != section {
            continue;
        }
        let id = check
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let Some(span) = check.get("span").and_then(Value::as_str) else {
            return Err(StudioError::project(format!(
                "Confirmed check {id} needs a span and polarity."
            )));
        };
        let Some(polarity) = check.get("polarity").and_then(Value::as_str) else {
            return Err(StudioError::project(format!(
                "Confirmed check {id} needs a span and polarity."
            )));
        };
        let pass = passes_check(text, polarity, span)?;
        results.push(ConfirmedCheckView {
            id,
            text: check
                .get("text")
                .and_then(Value::as_str)
                .map(str::to_string),
            span: span.to_string(),
            polarity: polarity.to_string(),
            section: scope,
            pass,
        });
    }
    Ok(results)
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, StudioError> {
    let raw = fs::read_to_string(path)
        .map_err(|err| StudioError::project(format!("Cannot read {}: {err}", path.display())))?;
    let parsed: Value = serde_json::from_str(&raw)
        .map_err(|err| StudioError::project(format!("Cannot read {}: {err}", path.display())))?;
    match parsed {
        Value::Object(map) => Ok(map),
        _ => Err(StudioError::project(format!(
            "{} must contain a JSON object.",
            path.display()
        ))),
    }
}
