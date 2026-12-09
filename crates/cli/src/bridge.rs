//! Local, line-delimited JSON interface for the desktop editor.
//! Mirrors `lib/ghostless/bridge.py` for the methods supported by Stage 1 M1.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use ghostless_core::error::CoreError;
use ghostless_core::io::{JsonStyle, to_python_json};
use ghostless_core::paths::{expanduser, find_project_with_source, resolve_path, version};
use ghostless_core::schema::{
    BridgeErrResponse, BridgeOkResponse, PingResult, ProjectResolveResult,
};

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
                "Parameter '{name}' must be a string."
            ))),
        },
        Some(_) => Err(CoreError::project(format!(
            "Parameter '{name}' must be a string."
        ))),
    }
}

fn optional_text(params: &Map<String, Value>, name: &str) -> Result<Option<String>, CoreError> {
    match params.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(CoreError::project(format!(
            "Parameter '{name}' must be a string."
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

/// Process a single decoded JSON object request and return the serialized NDJSON response line.
pub fn handle_value(payload: Value) -> String {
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

    match dispatch(&method, &params) {
        Ok(result) => encode_ok(id, result),
        Err(err) => encode_err(id, err.to_string()),
    }
}

fn dispatch(method: &str, params: &Map<String, Value>) -> Result<Value, CoreError> {
    match method {
        "ping" => Ok(serde_json::to_value(PingResult { version: version() })?),
        "resolve_project" => Ok(serde_json::to_value(resolve_project(params)?)?),
        "judge_text" | "sessions_list" | "session_start" | "session_snapshot"
        | "session_finish" | "build" | "rules_list" | "rules_decide" | "checks_list"
        | "checks_decide" | "save_note" | "promote" => Err(CoreError::project(format!(
            "Method '{method}' is not yet ported to Rust."
        ))),
        other => Err(CoreError::project(format!("Unknown method '{other}'."))),
    }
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

    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {
                let response = match std::str::from_utf8(&buf) {
                    Ok(line) => match serde_json::from_str::<Value>(line) {
                        Ok(val) => handle_value(val),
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
