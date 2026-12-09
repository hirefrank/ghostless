//! Cancellable workspace folder search mirroring `editor/src/{search,quick_open}.rs`.
//!
//! Runs on an isolated search lane (`SearchController`) separate from
//! `AutosaveManager` and `StatsCache` so search I/O never blocks saves or
//! finish writes (`editor/AGENTS.md` lane isolation). Converts UTF-8 byte
//! offsets to UTF-16 code-unit offsets at this single IPC boundary so
//! CodeMirror 6 receives exact positions across emoji, CJK, accents, and CRLF.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ghostless_core::paths::expanduser;
use serde::{Deserialize, Serialize};

use crate::error::StudioError;
use crate::workspace::{WorkspaceTreeNode, scan_workspace_tree};

/// Maximum file size scanned during workspace folder search (2 MiB, matching `editor/src/quick_open.rs`).
pub const MAX_SEARCH_FILE_BYTES: usize = 2 * 1024 * 1024;

/// Default and maximum number of matches returned by a single folder search.
pub const DEFAULT_MAX_SEARCH_RESULTS: usize = 200;

/// Chunk size used when streaming files from disk so cancellation is checked mid-read.
pub const SEARCH_READ_CHUNK_BYTES: usize = 32 * 1024;

/// Maximum Unicode scalar characters kept in a match preview line.
const MAX_PREVIEW_CHARS: usize = 240;

/// Request payload for `search_workspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSearchRequest {
    pub workspace_root: PathBuf,
    #[serde(default)]
    pub voice_project: Option<PathBuf>,
    #[serde(default)]
    pub show_all_files: bool,
    pub query: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub whole_word: bool,
    #[serde(default)]
    pub max_results: Option<usize>,
    /// Open editor buffers overriding their on-disk copies.
    ///
    /// A `Some(text)` entry searches the in-memory text instead of reading disk.
    /// A `None` entry explicitly excludes that file (e.g. an oversized open buffer
    /// whose stale disk copy must not be searched).
    #[serde(default)]
    pub open_buffers: HashMap<PathBuf, Option<String>>,
    #[serde(default)]
    pub request_id: Option<u64>,
}

/// A single match returned by `search_workspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSearchMatch {
    pub rel_path: String,
    pub abs_path: String,
    pub line_no: usize,
    pub byte_offset: usize,
    pub utf16_offset: usize,
    pub utf16_end: usize,
    pub byte_column: usize,
    pub preview: String,
    pub source_line: String,
}

/// Response payload for `search_workspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSearchResult {
    pub request_id: u64,
    pub query: String,
    pub matches: Vec<FolderSearchMatch>,
    pub cancelled: bool,
    pub truncated: bool,
}

/// Cancellation handle for one in-flight workspace search.
#[derive(Debug)]
pub struct SearchToken {
    pub request_id: u64,
    cancel_flag: Arc<AtomicBool>,
}

impl SearchToken {
    /// Returns `true` once this search has been cancelled or superseded.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }

    /// Cancel this specific search token directly.
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }
}

struct SearchSlot {
    seq: u64,
    highest_client_id: u64,
    active_cancel: Option<Arc<AtomicBool>>,
}

/// Isolated cancellation coordinator for workspace folder searches.
///
/// Starting a new search automatically cancels any previous in-flight search.
/// If a stale client `request_id` arrives out-of-order after a newer request
/// has already started (e.g. threadpool scheduling jitter), it receives an
/// already-cancelled token without disturbing the newer search.
/// Holding the internal mutex lasts only long enough to swap an `Arc<AtomicBool>`,
/// so disk I/O runs completely unlocked.
pub struct SearchController {
    slot: Mutex<SearchSlot>,
}

impl Default for SearchController {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchController {
    #[must_use]
    pub fn new() -> Self {
        Self {
            slot: Mutex::new(SearchSlot {
                seq: 0,
                highest_client_id: 0,
                active_cancel: None,
            }),
        }
    }

    /// Supersede any older active search and mint a fresh cancellation token.
    ///
    /// Returns a pre-cancelled token if `requested_id` is strictly older than
    /// a request already started on this controller.
    #[must_use]
    pub fn begin(&self, requested_id: Option<u64>) -> SearchToken {
        let mut guard = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(id) = requested_id {
            if id < guard.highest_client_id {
                return SearchToken {
                    request_id: id,
                    cancel_flag: Arc::new(AtomicBool::new(true)),
                };
            }
            guard.highest_client_id = id;
        }
        if let Some(prev) = guard.active_cancel.take() {
            prev.store(true, Ordering::Relaxed);
        }
        guard.seq = guard.seq.saturating_add(1);
        let request_id = requested_id.unwrap_or(guard.seq);
        let cancel_flag = Arc::new(AtomicBool::new(false));
        guard.active_cancel = Some(Arc::clone(&cancel_flag));
        SearchToken {
            request_id,
            cancel_flag,
        }
    }

    /// Cancel the currently active search, if any, and return the updated sequence number.
    pub fn cancel(&self) -> u64 {
        let mut guard = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(prev) = guard.active_cancel.take() {
            prev.store(true, Ordering::Relaxed);
        }
        guard.seq = guard.seq.saturating_add(1);
        guard.seq
    }

    /// Clear the active slot once `token` finishes (only if it has not been superseded).
    pub fn finish(&self, token: &SearchToken) {
        let mut guard = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard
            .active_cancel
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, &token.cancel_flag))
        {
            guard.active_cancel = None;
        }
    }
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\''
}

fn folded_prefix_len(text: &str, mut needle: &str) -> Option<usize> {
    for (offset, character) in text.char_indices() {
        for lower in character.to_lowercase() {
            needle = needle.strip_prefix(lower)?;
        }
        if needle.is_empty() {
            return Some(offset + character.len_utf8());
        }
    }
    None
}

/// Yield non-overlapping UTF-8 byte ranges matching `query` inside `text`,
/// periodically polling `cancelled` inside long lines so cancellation stays responsive.
pub fn match_ranges<'a>(
    mut text: &'a str,
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
    cancelled: impl Fn() -> bool + 'a,
) -> impl Iterator<Item = Range<usize>> + 'a {
    let needle = if case_sensitive {
        query.to_owned()
    } else {
        query.chars().flat_map(char::to_lowercase).collect()
    };
    if needle.is_empty() {
        text = "";
    }
    let mut next_start = 0;
    text.char_indices()
        .enumerate()
        // A long paragraph may have no hits to yield back to the workspace scanner.
        .take_while(move |(index, _)| index % 1024 != 0 || !cancelled())
        .filter_map(move |(_, (start, _))| {
            if start < next_start
                || (whole_word && text[..start].chars().next_back().is_some_and(word_char))
            {
                return None;
            }
            let tail = &text[start..];
            let len = if case_sensitive {
                tail.starts_with(&needle).then_some(needle.len())?
            } else {
                folded_prefix_len(tail, &needle)?
            };
            let end = start + len;
            if whole_word && text[end..].chars().next().is_some_and(word_char) {
                return None;
            }
            next_start = end;
            Some(start..end)
        })
}

/// Convert a UTF-8 byte offset within `text` into its exact UTF-16 code-unit offset
/// for CodeMirror 6 ranges. Clamps gracefully to the nearest char boundary.
#[must_use]
pub fn utf8_byte_to_utf16(text: &str, byte_offset: usize) -> usize {
    let clamped = text.floor_char_boundary(byte_offset.min(text.len()));
    text[..clamped].encode_utf16().count()
}

fn read_search_file(path: &Path, cancelled: &impl Fn() -> bool) -> Option<String> {
    if !fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_SEARCH_FILE_BYTES as u64)
        || cancelled()
    {
        return None;
    }
    read_search_text(fs::File::open(path).ok()?, cancelled)
}

fn read_search_text(reader: impl Read, cancelled: &impl Fn() -> bool) -> Option<String> {
    let mut reader = reader.take(MAX_SEARCH_FILE_BYTES as u64 + 1);
    let mut chunk = [0; SEARCH_READ_CHUNK_BYTES];
    let mut bytes = Vec::new();
    while !cancelled() {
        match reader.read(&mut chunk) {
            Ok(0) => {
                // A cancellation can arrive during the final blocking read.
                return if cancelled() {
                    None
                } else {
                    String::from_utf8(bytes).ok()
                };
            }
            Ok(len) => {
                if bytes.len() + len > MAX_SEARCH_FILE_BYTES || chunk[..len].contains(&0) {
                    return None;
                }
                bytes.extend_from_slice(&chunk[..len]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    None
}

fn flatten_files<'a>(nodes: &'a [WorkspaceTreeNode], out: &mut Vec<&'a WorkspaceTreeNode>) {
    for node in nodes {
        if node.dir {
            flatten_files(&node.children, out);
        } else {
            out.push(node);
        }
    }
}

/// Run a cancellable workspace folder search using `scan_workspace_tree` visibility rules
/// and open-buffer overrides.
pub fn search_workspace_with_cancel(
    request: &FolderSearchRequest,
    request_id: u64,
    cancelled: impl Fn() -> bool,
) -> Result<FolderSearchResult, StudioError> {
    let limit = request
        .max_results
        .unwrap_or(DEFAULT_MAX_SEARCH_RESULTS)
        .min(DEFAULT_MAX_SEARCH_RESULTS);
    if request.query.chars().count() < 2 || limit == 0 {
        return Ok(FolderSearchResult {
            request_id,
            query: request.query.clone(),
            matches: Vec::new(),
            cancelled: cancelled(),
            truncated: false,
        });
    }

    let expanded_root = expanduser(&request.workspace_root);
    let expanded_voice = request.voice_project.as_deref().map(expanduser);
    let tree = scan_workspace_tree(
        &expanded_root,
        expanded_voice.as_deref(),
        request.show_all_files,
    )?;

    if cancelled() {
        return Ok(FolderSearchResult {
            request_id,
            query: request.query.clone(),
            matches: Vec::new(),
            cancelled: true,
            truncated: false,
        });
    }

    let mut normalized_buffers: HashMap<PathBuf, Option<&str>> =
        HashMap::with_capacity(request.open_buffers.len());
    for (path, content) in &request.open_buffers {
        let expanded = expanduser(path);
        let key = expanded.canonicalize().unwrap_or(expanded);
        normalized_buffers.insert(key, content.as_deref());
    }

    let mut files = Vec::new();
    flatten_files(&tree.nodes, &mut files);

    let mut results = Vec::new();
    let mut truncated = false;

    'files: for file in files {
        if cancelled() {
            return Ok(FolderSearchResult {
                request_id,
                query: request.query.clone(),
                matches: results,
                cancelled: true,
                truncated,
            });
        }

        let abs_path = PathBuf::from(&file.abs_path);
        let disk_text;
        let text: &str = match normalized_buffers.get(&abs_path) {
            Some(Some(buf)) => buf,
            Some(None) => continue,
            None => {
                let Some(loaded) = read_search_file(&abs_path, &cancelled) else {
                    continue;
                };
                disk_text = loaded;
                &disk_text
            }
        };

        if text.len() > MAX_SEARCH_FILE_BYTES || text.contains('\0') {
            continue;
        }

        let mut byte_line_offset = 0usize;
        let mut utf16_line_offset = 0usize;
        for (line_index, line) in text.split_inclusive('\n').enumerate() {
            if cancelled() {
                return Ok(FolderSearchResult {
                    request_id,
                    query: request.query.clone(),
                    matches: results,
                    cancelled: true,
                    truncated,
                });
            }

            let mut found = match_ranges(
                line,
                &request.query,
                request.case_sensitive,
                request.whole_word,
                &cancelled,
            )
            .peekable();

            if found.peek().is_some() {
                let source_line = line.trim_end_matches(['\r', '\n']).to_owned();
                let preview: String = line.trim().chars().take(MAX_PREVIEW_CHARS).collect();
                for range in found {
                    if results.len() == limit {
                        truncated = true;
                        break 'files;
                    }
                    let utf16_col_start = utf8_byte_to_utf16(line, range.start);
                    let utf16_col_end = utf8_byte_to_utf16(line, range.end);
                    results.push(FolderSearchMatch {
                        rel_path: file.rel_path.clone(),
                        abs_path: file.abs_path.clone(),
                        line_no: line_index + 1,
                        byte_offset: byte_line_offset + range.start,
                        utf16_offset: utf16_line_offset + utf16_col_start,
                        utf16_end: utf16_line_offset + utf16_col_end,
                        byte_column: range.start,
                        preview: preview.clone(),
                        source_line: source_line.clone(),
                    });
                }
            }

            byte_line_offset += line.len();
            utf16_line_offset += line.encode_utf16().count();
        }
    }

    Ok(FolderSearchResult {
        request_id,
        query: request.query.clone(),
        matches: results,
        cancelled: cancelled(),
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct ReaderFn<F>(F);

    impl<F: FnMut(&mut [u8]) -> io::Result<usize>> Read for ReaderFn<F> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            (self.0)(buffer)
        }
    }

    #[test]
    fn unicode_and_word_boundaries() {
        let text = "Café — “smart quotes” こんにちは ✨ café DELVE delved delve's delve";
        for query in ["café", "—", "“smart quotes”", "こんにちは", "✨"] {
            let ranges: Vec<_> = match_ranges(text, query, false, false, || false).collect();
            assert!(!ranges.is_empty());
            assert!(
                ranges
                    .iter()
                    .all(|r| text.is_char_boundary(r.start) && text.is_char_boundary(r.end))
            );
        }
        assert_eq!(
            match_ranges(text, "café", false, false, || false).count(),
            2
        );
        assert_eq!(
            match_ranges(text, "delve", false, true, || false).count(),
            2
        );
        assert_eq!(
            match_ranges("İ", "i\u{307}", false, false, || false).collect::<Vec<_>>(),
            vec![0..2]
        );
    }

    #[test]
    fn sparse_search_checks_cancellation_inside_a_long_line() {
        let text = format!("{}needle", "x".repeat(4096));
        let checks = Cell::new(0);
        let cancelled = || {
            checks.set(checks.get() + 1);
            checks.get() >= 2
        };
        assert_eq!(
            match_ranges(&text, "needle", false, false, cancelled).next(),
            None
        );
        assert_eq!(checks.get(), 2);
    }

    #[test]
    fn cancelled_file_read_stops_before_the_next_chunk() {
        let reads = Cell::new(0);
        let mut file = io::repeat(b'x').take((SEARCH_READ_CHUNK_BYTES * 3) as u64);
        let reader = ReaderFn(|buffer: &mut [u8]| {
            reads.set(reads.get() + 1);
            file.read(buffer)
        });
        assert!(read_search_text(reader, &|| reads.get() > 0).is_none());
        assert_eq!(reads.get(), 1);
        assert_eq!(file.limit(), (SEARCH_READ_CHUNK_BYTES * 2) as u64);
    }

    #[test]
    fn file_read_keeps_utf8_across_chunks_and_rejects_excess_and_nul() {
        let source = format!("{}✨", "x".repeat(SEARCH_READ_CHUNK_BYTES - 1));
        assert_eq!(read_search_text(source.as_bytes(), &|| false), Some(source));
        assert!(read_search_text(io::repeat(b'x'), &|| false).is_none());
        assert!(read_search_text(&b"hello\0world"[..], &|| false).is_none());
    }

    #[test]
    fn utf8_to_utf16_handles_surrogate_pairs_and_crlf() {
        let text = "🚀 Café\r\n日本語 ✨ end";
        let end_byte = text.find("end").unwrap();
        let end_utf16 = utf8_byte_to_utf16(text, end_byte);
        let expected: usize = text[..end_byte].encode_utf16().count();
        assert_eq!(end_utf16, expected);
        // 🚀 is 4 UTF-8 bytes but 2 UTF-16 code units.
        assert_eq!(utf8_byte_to_utf16(text, 4), 2);
    }

    #[test]
    fn search_controller_cancels_superseded_tokens() {
        let controller = SearchController::new();
        let t1 = controller.begin(Some(10));
        assert_eq!(t1.request_id, 10);
        assert!(!t1.is_cancelled());

        let t2 = controller.begin(Some(11));
        assert!(t1.is_cancelled());
        assert!(!t2.is_cancelled());

        // Finishing superseded t1 must not clear t2's cancellation slot.
        controller.finish(&t1);

        // An out-of-order older request_id arrives pre-cancelled and leaves t2 active.
        let stale = controller.begin(Some(9));
        assert!(stale.is_cancelled());
        assert!(!t2.is_cancelled());

        controller.cancel();
        assert!(t2.is_cancelled());
    }
}
