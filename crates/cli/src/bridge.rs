//! Local, line-delimited JSON interface for the desktop editor.
//! Mirrors `lib/ghostless/bridge.py`.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use ghostless_core::build::{build_voice, stale_inputs};
use ghostless_core::checks::{
    checks_summary, confirm_check, passes_check, reject_check, write_pair_checks,
};
use ghostless_core::error::CoreError;
use ghostless_core::io::{JsonStyle, py_repr_str, to_python_json};
use ghostless_core::judge::{JudgeOptions, judge_text};
use ghostless_core::learn::promote_final;
use ghostless_core::paths::{expanduser, find_project_with_source, resolve_path, version};
use ghostless_core::project::{load_manifest, require_contained_path, save_note};
use ghostless_core::rules::{confirm_rule, reject_rule, retire_rule, rules_summary};
use ghostless_core::schema::{
    BridgeBuildSummary, BridgeErrResponse, BridgeNoteSaveResult, BridgeOkResponse,
    ConfirmedCheckView, PingResult, ProjectResolveResult,
};
use ghostless_core::sessions::{finish_session, list_sessions, snapshot_session, start_session};

fn required_text(
    params: &Map<String, Value>,
    name: &str,
    default: Option<&str>,
) -> Result<String, CoreError> {
    match params.get(name) {
        Some(Value::String(s)) => Ok(s.clone()),
        None => match default {
            Some(d) => Ok(d.to_string()),
            None => Err(CoreError::project(format!(
                "Parameter {} must be a string.",
                py_repr_str(name)
            ))),
        },
        Some(_) => Err(CoreError::project(format!(
            "Parameter {} must be a string.",
            py_repr_str(name)
        ))),
    }
}

fn optional_text(params: &Map<String, Value>, name: &str) -> Result<Option<String>, CoreError> {
    match params.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(CoreError::project(format!(
            "Parameter {} must be a string.",
            py_repr_str(name)
        ))),
    }
}

fn strings_param(params: &Map<String, Value>, name: &str) -> Result<Vec<String>, CoreError> {
    match params.get(name) {
        None => Ok(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(s) = item.as_str() else {
                    return Err(CoreError::project(format!(
                        "Parameter {} must be a list of strings.",
                        py_repr_str(name)
                    )));
                };
                out.push(s.to_string());
            }
            Ok(out)
        }
        Some(_) => Err(CoreError::project(format!(
            "Parameter {} must be a list of strings.",
            py_repr_str(name)
        ))),
    }
}

fn flag_param(params: &Map<String, Value>, name: &str) -> Result<bool, CoreError> {
    match params.get(name) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(CoreError::project(format!(
            "Parameter {} must be a boolean.",
            py_repr_str(name)
        ))),
    }
}

fn read_object(path: &Path) -> Result<Map<String, Value>, CoreError> {
    let bytes = fs::read(path)?;
    let raw = String::from_utf8(bytes)
        .map_err(|exc| CoreError::project(format!("Cannot read {}: {exc}", path.display())))?;
    let data: Value = serde_json::from_str(&raw)
        .map_err(|exc| CoreError::project(format!("Cannot read {}: {exc}", path.display())))?;
    match data {
        Value::Object(map) => Ok(map),
        _ => Err(CoreError::project(format!(
            "{} must contain a JSON object.",
            path.display()
        ))),
    }
}

fn resolve_project(params: &Map<String, Value>) -> Result<ProjectResolveResult, CoreError> {
    let path = optional_text(params, "path")?;
    let candidates: Vec<Option<PathBuf>> = if let Some(p) = path {
        let workspace = resolve_path(&expanduser(Path::new(&p)));
        let mut list = Vec::new();
        for ancestor in workspace.ancestors() {
            list.push(Some(ancestor.to_path_buf()));
            list.push(Some(ancestor.join("voice")));
        }
        list
    } else {
        vec![None]
    };

    for candidate in candidates {
        if let Ok((root, source)) = find_project_with_source(candidate.as_deref()) {
            return Ok(ProjectResolveResult {
                project: Some(root.to_string_lossy().into_owned()),
                source: Some(source.to_string()),
            });
        }
    }
    Ok(ProjectResolveResult {
        project: None,
        source: None,
    })
}

fn confirmed_checks_for(
    root: &Path,
    text: &str,
    section: Option<&str>,
) -> Result<Vec<ConfirmedCheckView>, CoreError> {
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
            return Err(CoreError::project(format!(
                "Confirmed check {id} needs a span and polarity."
            )));
        };
        let Some(polarity) = check.get("polarity").and_then(Value::as_str) else {
            return Err(CoreError::project(format!(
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

fn bridge_list_sessions(root: &Path) -> Result<Vec<Value>, CoreError> {
    let items = list_sessions(root)?;
    let mut out = Vec::with_capacity(items.len());
    for mut item in items {
        let rel = item
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let folder = root.join(&rel);
        if let Ok(metadata) = read_object(&folder.join("session.json")) {
            let section = metadata
                .get("section")
                .and_then(Value::as_str)
                .map_or(Value::Null, |s| Value::String(s.to_string()));
            let origin = metadata
                .get("origin")
                .and_then(Value::as_str)
                .map_or(Value::Null, |s| Value::String(s.to_string()));
            item.insert("section".into(), section);
            item.insert("origin".into(), origin);
            if let Ok(receipt) = read_object(&folder.join("receipt.json")) {
                let rate = receipt
                    .get("changes")
                    .and_then(Value::as_object)
                    .and_then(|c| c.get("editRate"))
                    .and_then(Value::as_f64);
                let learned = receipt
                    .get("learnedPath")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                item.insert(
                    "editRate".into(),
                    rate.and_then(serde_json::Number::from_f64)
                        .map_or(Value::Null, Value::Number),
                );
                item.insert(
                    "learnedPath".into(),
                    learned.map_or(Value::Null, Value::String),
                );
            }
        }
        out.push(Value::Object(item));
    }
    Ok(out)
}

fn confirm_section(params: &Map<String, Value>) -> Result<(Option<String>, bool), CoreError> {
    let section = optional_text(params, "section")?;
    let make_global = flag_param(params, "global")?;
    if make_global && section.is_some() {
        return Err(CoreError::project(
            "Parameter 'section' cannot be combined with 'global'.",
        ));
    }
    if make_global {
        Ok((None, true))
    } else {
        Ok((section, false))
    }
}

fn decide_rule(root: &Path, params: &Map<String, Value>) -> Result<Value, CoreError> {
    let action = required_text(params, "action", None)?;
    let identifier = required_text(params, "ruleId", None)?;
    let section = optional_text(params, "section")?;
    let make_global = flag_param(params, "global")?;
    if action == "confirm" {
        let (sec, global) = confirm_section(params)?;
        let res = confirm_rule(
            root,
            &identifier,
            if global { None } else { sec.as_deref() },
        )?;
        return Ok(Value::Object(res));
    }
    if section.is_some() || make_global {
        return Err(CoreError::project(
            "Parameters 'section' and 'global' apply to confirm.",
        ));
    }
    match action.as_str() {
        "reject" => Ok(Value::Object(reject_rule(root, &identifier)?)),
        "retire" => Ok(Value::Object(retire_rule(root, &identifier)?)),
        other => Err(CoreError::project(format!(
            "Unknown rule action {}.",
            py_repr_str(other)
        ))),
    }
}

fn decide_check(root: &Path, params: &Map<String, Value>) -> Result<Value, CoreError> {
    let action = required_text(params, "action", None)?;
    let target = required_text(params, "target", None)?;
    let section = optional_text(params, "section")?;
    let make_global = flag_param(params, "global")?;
    if action == "confirm" {
        let (sec, clear_section) = confirm_section(params)?;
        let res = confirm_check(root, &target, sec.as_deref(), clear_section)?;
        return Ok(Value::Object(res));
    }
    if section.is_some() || make_global {
        return Err(CoreError::project(
            "Parameters 'section' and 'global' apply to confirm.",
        ));
    }
    match action.as_str() {
        "reject" => Ok(Value::Object(reject_check(root, &target)?)),
        "add" => {
            if target.is_empty()
                || target == "."
                || target == ".."
                || target.contains('/')
                || target.contains('\\')
            {
                return Err(CoreError::project(format!(
                    "Invalid learned pair slug: {}",
                    py_repr_str(&target)
                )));
            }
            let gold = root.join("gold");
            require_contained_path(&gold, &gold.join(&target), "slug")?;
            let text = required_text(params, "text", None)?;
            let res = write_pair_checks(root, &target, &[text])?;
            Ok(Value::Array(res.into_iter().map(Value::Object).collect()))
        }
        other => Err(CoreError::project(format!(
            "Unknown check action {}.",
            py_repr_str(other)
        ))),
    }
}

/// Stateful NDJSON bridge worker with mtime-keyed `voice-stats.json` cache.
#[derive(Default)]
pub struct Worker {
    stats_cache: HashMap<PathBuf, (SystemTime, Map<String, Value>)>,
}

impl Worker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle_value(&mut self, payload: Value) -> String {
        let Value::Object(map) = payload else {
            return encode_err(Value::Null, "Request must be a JSON object.".to_string());
        };
        let id = map.get("id").cloned().unwrap_or(Value::Null);
        let method = match required_text(&map, "method", None) {
            Ok(m) => m,
            Err(err) => return encode_err(id, err.to_string()),
        };
        let params = match map.get("params") {
            None => Map::new(),
            Some(Value::Object(obj)) => obj.clone(),
            Some(_) => {
                return encode_err(id, "Parameter 'params' must be an object.".to_string());
            }
        };

        match self.dispatch(&method, &params) {
            Ok(result) => encode_ok(id, result),
            Err(err) => encode_err(id, err.to_string()),
        }
    }

    fn project_root(params: &Map<String, Value>) -> Result<PathBuf, CoreError> {
        let p = required_text(params, "project", None)?;
        let (root, _) = find_project_with_source(Some(Path::new(&p)))?;
        Ok(root)
    }

    fn dispatch(&mut self, method: &str, params: &Map<String, Value>) -> Result<Value, CoreError> {
        match method {
            "ping" => Ok(serde_json::to_value(PingResult { version: version() })?),
            "resolve_project" => Ok(serde_json::to_value(resolve_project(params)?)?),
            "judge_text" => {
                let root = Self::project_root(params)?;
                self.judge(&root, params)
            }
            "sessions_list" => {
                let root = Self::project_root(params)?;
                Ok(Value::Array(bridge_list_sessions(&root)?))
            }
            "session_start" => {
                let root = Self::project_root(params)?;
                let draft_str = required_text(params, "draft", None)?;
                let draft = expanduser(Path::new(&draft_str));
                let section = optional_text(params, "section")?;
                let origin = required_text(params, "origin", Some("ai-first"))?;
                let sources = strings_param(params, "sources")?;
                Ok(Value::Object(start_session(
                    &root,
                    &draft,
                    section.as_deref(),
                    &origin,
                    &sources,
                )?))
            }
            "session_snapshot" => {
                let root = Self::project_root(params)?;
                let session = required_text(params, "session", None)?;
                let after = required_text(params, "after", None)?;
                let notes = required_text(params, "notes", None)?;
                Ok(Value::Object(snapshot_session(
                    &root, &session, &after, &notes,
                )?))
            }
            "session_finish" => {
                let root = Self::project_root(params)?;
                self.finish(&root, params)
            }
            "build" => {
                let root = Self::project_root(params)?;
                let stats = self.build(&root)?;
                let summary = BridgeBuildSummary {
                    gold_pieces: stats.gold_pieces,
                    counts: stats.counts,
                    bronze_format_only: stats.bronze_format_only,
                    warnings: stats.warnings,
                    generated_at: stats.generated_at,
                };
                Ok(serde_json::to_value(summary)?)
            }
            "rules_list" => {
                let root = Self::project_root(params)?;
                Ok(serde_json::to_value(rules_summary(&root, None)?)?)
            }
            "rules_decide" => {
                let root = Self::project_root(params)?;
                decide_rule(&root, params)
            }
            "checks_list" => {
                let root = Self::project_root(params)?;
                Ok(serde_json::to_value(checks_summary(&root)?)?)
            }
            "checks_decide" => {
                let root = Self::project_root(params)?;
                decide_check(&root, params)
            }
            "save_note" => {
                let root = Self::project_root(params)?;
                let kind = required_text(params, "kind", None)?;
                let text = required_text(params, "text", None)?;
                let saved = save_note(&root, &kind, &text)?;
                let resp = BridgeNoteSaveResult {
                    path: saved.path.to_string_lossy().into_owned(),
                    created: saved.created,
                    appended: saved.appended,
                };
                Ok(serde_json::to_value(resp)?)
            }
            "promote" => {
                let root = Self::project_root(params)?;
                let slug = required_text(params, "slug", None)?;
                let demote = flag_param(params, "demote")?;
                Ok(Value::Object(promote_final(&root, &slug, !demote)?))
            }
            other => Err(CoreError::project(format!(
                "Unknown method {}.",
                py_repr_str(other)
            ))),
        }
    }

    fn build(&mut self, root: &Path) -> Result<ghostless_core::schema::CompiledStats, CoreError> {
        self.stats_cache.remove(root);
        build_voice(root)
    }

    fn judge(&mut self, root: &Path, params: &Map<String, Value>) -> Result<Value, CoreError> {
        let text = required_text(params, "text", None)?;
        let section = optional_text(params, "section")?;
        let path = root.join("voice-stats.json");
        let mtime = match fs::metadata(&path).and_then(|m| m.modified()) {
            Ok(mt) => mt,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                self.stats_cache.remove(root);
                return Ok(json!({
                    "needsBuild": true,
                    "error": "No voice-stats.json yet. Run build first.",
                }));
            }
            Err(err) => return Err(CoreError::Io(err)),
        };

        let needs_reload = match self.stats_cache.get(root) {
            Some((cached_mtime, _)) => *cached_mtime != mtime,
            None => true,
        };
        if needs_reload {
            let loaded = read_object(&path)?;
            self.stats_cache.insert(root.to_path_buf(), (mtime, loaded));
        }
        let stats = self.stats_cache.get(root).unwrap().1.clone();
        let manifest = load_manifest(root)?;

        let mut overrides_map = Map::new();
        for (k, v) in &manifest.overrides {
            if let Some(num) = serde_json::Number::from_f64(*v) {
                overrides_map.insert(k.clone(), Value::Number(num));
            }
        }
        let opts = JudgeOptions {
            section: section.as_deref(),
            fail_under: manifest.fail_under,
            overrides: Some(&overrides_map),
            placeholder: Some(&manifest.placeholder),
        };
        let report = judge_text(&text, &stats, &opts)?;
        let stale = stale_inputs(root);
        let mut available_sections: Vec<String> = stats
            .get("sections")
            .and_then(Value::as_object)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        available_sections.sort();
        let confirmed = confirmed_checks_for(root, &text, section.as_deref())?;

        let mut out = match serde_json::to_value(&report)? {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        out.insert("stale".into(), Value::Bool(!stale.is_empty()));
        out.insert("staleSources".into(), serde_json::to_value(&stale)?);
        out.insert(
            "availableSections".into(),
            serde_json::to_value(&available_sections)?,
        );
        out.insert("confirmedChecks".into(), serde_json::to_value(&confirmed)?);
        Ok(Value::Object(out))
    }

    fn finish(&mut self, root: &Path, params: &Map<String, Value>) -> Result<Value, CoreError> {
        let final_str = optional_text(params, "final")?;
        let final_path = final_str.as_deref().map(|s| expanduser(Path::new(s)));
        let rebuild = flag_param(params, "rebuild")?;
        let promote = flag_param(params, "promote")?;
        let session = required_text(params, "session", None)?;
        let note = optional_text(params, "note")?;
        let checks = strings_param(params, "checks")?;

        let mut result = finish_session(
            root,
            final_path.as_deref(),
            Some(&session),
            note.as_deref(),
            &checks,
        )?;
        let learned = result
            .get("learnedPath")
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut warnings: Vec<String> = Vec::new();
        if promote
            && result.get("origin").and_then(Value::as_str) == Some("ai-first")
            && let Some(ref lp) = learned
            && let Some(slug) = lp.strip_prefix("gold/")
        {
            match promote_final(root, slug, true) {
                Ok(promo) => {
                    result.insert("promotion".into(), Value::Object(promo));
                }
                Err(exc) => {
                    warnings.push(format!("Promotion failed: {exc}"));
                }
            }
        }
        if rebuild {
            match self.build(root) {
                Ok(_) => {
                    result.insert("rebuilt".into(), Value::Bool(true));
                }
                Err(exc) => {
                    warnings.push(format!("Rebuild failed: {exc}"));
                }
            }
        }
        if !warnings.is_empty() {
            result.insert("warnings".into(), serde_json::to_value(&warnings)?);
        }
        Ok(Value::Object(result))
    }
}

/// Process a single decoded JSON object request without retaining state across calls.
pub fn handle_value(payload: Value) -> String {
    Worker::new().handle_value(payload)
}

fn encode_ok(id: Value, result: Value) -> String {
    let resp = BridgeOkResponse {
        id,
        ok: true,
        result,
    };
    to_python_json(&resp, JsonStyle::Compact, false, false).unwrap_or_else(|err| {
        to_python_json(
            &json!({"id": Value::Null, "ok": false, "error": err.to_string()}),
            JsonStyle::Compact,
            false,
            false,
        )
        .unwrap()
    })
}

fn encode_err(id: Value, error: String) -> String {
    let resp = BridgeErrResponse {
        id,
        ok: false,
        error,
    };
    to_python_json(&resp, JsonStyle::Compact, false, false).unwrap_or_else(|err| {
        to_python_json(
            &json!({"id": Value::Null, "ok": false, "error": err.to_string()}),
            JsonStyle::Compact,
            false,
            false,
        )
        .unwrap()
    })
}

/// Read UTF-8 NDJSON requests from stdin until EOF and flush each UTF-8 response line.
pub fn serve_stdio() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut buf = Vec::new();
    let mut worker = Worker::new();

    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {
                let response = match std::str::from_utf8(&buf) {
                    Ok(line) => match serde_json::from_str::<Value>(line) {
                        Ok(val) => worker.handle_value(val),
                        Err(err) => encode_err(Value::Null, err.to_string()),
                    },
                    Err(err) => encode_err(Value::Null, err.to_string()),
                };
                if writer.write_all(response.as_bytes()).is_err()
                    || writer.write_all(b"\n").is_err()
                    || writer.flush().is_err()
                {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    0
}
