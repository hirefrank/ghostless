//! Write one self-contained voice guide for hosts that cannot read local files.
//! Mirrors `lib/ghostless/export.py`.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::error::CoreError;
use crate::guide::{GoldExcerpt, render_paste};
use crate::io::atomic_write_text;
use crate::project::{discover, load_manifest};
use crate::schema::{Kind, Tier};
use crate::text::words;

pub const EXCERPT_WORDS: usize = 120;
pub const EXCERPT_LIMIT: usize = 3;

/// Extract up to `limit` short excerpts from gold prose pieces in `root`.
pub fn gold_excerpts(
    root: &Path,
    limit: usize,
    word_limit: usize,
) -> Result<Vec<GoldExcerpt>, CoreError> {
    let manifest = load_manifest(root)?;
    let pieces = discover(root, &manifest)?;
    let mut excerpts = Vec::new();
    for piece in pieces {
        if piece.tier != Tier::Gold || piece.kind != Kind::Prose {
            continue;
        }
        let snippet = first_words(&piece.text, word_limit);
        if snippet.is_empty() {
            continue;
        }
        excerpts.push(GoldExcerpt {
            section: piece.section.unwrap_or_default(),
            text: snippet,
        });
        if excerpts.len() >= limit {
            break;
        }
    }
    Ok(excerpts)
}

/// Write `voice-guide.paste.md` (or `out`) atomically and return its path.
pub fn write_export(
    root: &Path,
    stats: &Map<String, Value>,
    excerpts: bool,
    out: Option<&Path>,
) -> Result<PathBuf, CoreError> {
    let destination = match out {
        Some(p) => p.to_path_buf(),
        None => root.join("voice-guide.paste.md"),
    };
    let excerpt_list = if excerpts {
        Some(gold_excerpts(root, EXCERPT_LIMIT, EXCERPT_WORDS)?)
    } else {
        None
    };
    let body = render_paste(stats, excerpt_list.as_deref());
    atomic_write_text(&destination, &body)?;
    Ok(destination)
}

fn first_words(text: &str, limit: usize) -> String {
    let tokens = words(text);
    if tokens.is_empty() {
        return String::new();
    }
    let mut snippet = tokens
        .iter()
        .take(limit)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    if tokens.len() > limit {
        snippet.push_str(" …");
    }
    snippet
}
