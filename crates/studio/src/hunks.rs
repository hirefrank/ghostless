//! Line hunks between a session baseline (or disk/external version) and the
//! working draft, ported directly from `editor/src/hunks.rs`.
//!
//! Ranges stay on UTF-8 boundaries because they follow newline splits. Both
//! UTF-8 byte offsets and UTF-16 code-unit offsets are emitted at this single
//! IPC boundary so CodeMirror 6 stays aligned across emoji, accents, and CRLF.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::error::StudioError;
use crate::search::utf8_byte_to_utf16;

/// Maximum Unicode scalar characters kept in a hunk preview line (matching `editor/src/ui/compare.rs`).
const MAX_HUNK_PREVIEW_CHARS: usize = 42;

/// Pair of UTF-8 byte ranges in `before` and `after` representing one changed hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextHunk {
    pub before_bytes: Range<usize>,
    pub after_bytes: Range<usize>,
}

/// Serializable hunk descriptor for Tauri IPC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunkDto {
    pub index: usize,
    pub before_start_byte: usize,
    pub before_end_byte: usize,
    pub after_start_byte: usize,
    pub after_end_byte: usize,
    pub before_start_utf16: usize,
    pub before_end_utf16: usize,
    pub after_start_utf16: usize,
    pub after_end_utf16: usize,
    pub removed_preview: String,
    pub added_preview: String,
}

/// Response payload for `diff_hunks`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunksResponse {
    pub hunks: Vec<DiffHunkDto>,
    pub before_words: usize,
    pub after_words: usize,
    pub word_delta: i64,
}

/// Response payload for `revert_hunk`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevertHunkResponse {
    pub reverted: bool,
    pub content: String,
    pub hunks: Vec<DiffHunkDto>,
    pub before_words: usize,
    pub after_words: usize,
    pub word_delta: i64,
}

/// Compute line-aligned changed hunks between `before` and `after`.
#[must_use]
pub fn diff_hunks(before: &str, after: &str) -> Vec<TextHunk> {
    let before_lines = split_lines(before);
    let after_lines = split_lines(after);
    let ops = if before_lines.len().saturating_mul(after_lines.len()) > 640_000 {
        coarse_ops(before, after, &before_lines, &after_lines)
    } else {
        lcs_ops(before, after, &before_lines, &after_lines)
    };
    group_hunks(before, after, &before_lines, &after_lines, &ops)
}

/// Revert a single hunk by index, replacing its span in `after` with its baseline span in `before`.
#[must_use]
pub fn revert_hunk_text(before: &str, after: &str, index: usize) -> Option<String> {
    let hunk = diff_hunks(before, after).get(index)?.clone();
    let replacement = before.get(hunk.before_bytes)?;
    let mut next = after.to_owned();
    next.replace_range(hunk.after_bytes, replacement);
    Some(next)
}

/// Count alphanumeric words matching `editor/src/documents.rs::count_words`.
#[must_use]
pub fn count_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|token| token.chars().any(char::is_alphanumeric))
        .count()
}

/// Compute serializable hunks and word counts for Compare view IPC.
#[must_use]
pub fn compute_diff_hunks(before: &str, after: &str) -> DiffHunksResponse {
    let hunks = to_dtos(before, after, &diff_hunks(before, after));
    let before_words = count_words(before);
    let after_words = count_words(after);
    let word_delta = after_words as i64 - before_words as i64;
    DiffHunksResponse {
        hunks,
        before_words,
        after_words,
        word_delta,
    }
}

/// Revert a single hunk by index and return the updated draft text plus recomputed hunks.
pub fn apply_revert_hunk(
    before: &str,
    after: &str,
    index: usize,
) -> Result<RevertHunkResponse, StudioError> {
    let Some(content) = revert_hunk_text(before, after, index) else {
        return Err(StudioError::invalid_input(format!(
            "Hunk index {index} is out of range"
        )));
    };
    let next = compute_diff_hunks(before, &content);
    Ok(RevertHunkResponse {
        reverted: true,
        content,
        hunks: next.hunks,
        before_words: next.before_words,
        after_words: next.after_words,
        word_delta: next.word_delta,
    })
}

fn to_dtos(before: &str, after: &str, hunks: &[TextHunk]) -> Vec<DiffHunkDto> {
    hunks
        .iter()
        .enumerate()
        .map(|(index, hunk)| DiffHunkDto {
            index,
            before_start_byte: hunk.before_bytes.start,
            before_end_byte: hunk.before_bytes.end,
            after_start_byte: hunk.after_bytes.start,
            after_end_byte: hunk.after_bytes.end,
            before_start_utf16: utf8_byte_to_utf16(before, hunk.before_bytes.start),
            before_end_utf16: utf8_byte_to_utf16(before, hunk.before_bytes.end),
            after_start_utf16: utf8_byte_to_utf16(after, hunk.after_bytes.start),
            after_end_utf16: utf8_byte_to_utf16(after, hunk.after_bytes.end),
            removed_preview: preview(before, hunk.before_bytes.clone()),
            added_preview: preview(after, hunk.after_bytes.clone()),
        })
        .collect()
}

fn preview(text: &str, range: Range<usize>) -> String {
    let slice = text.get(range).unwrap_or("");
    let line = slice.lines().next().unwrap_or("").trim();
    let shortened = line
        .chars()
        .take(MAX_HUNK_PREVIEW_CHARS)
        .collect::<String>();
    if line.chars().count() > MAX_HUNK_PREVIEW_CHARS {
        format!("{shortened}…")
    } else {
        shortened
    }
}

fn split_lines(text: &str) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            lines.push((start, index + 1));
            start = index + 1;
        }
    }
    if start < text.len() {
        lines.push((start, text.len()));
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal,
    Delete,
    Insert,
}

fn lcs_ops(
    before_text: &str,
    after_text: &str,
    before: &[(usize, usize)],
    after: &[(usize, usize)],
) -> Vec<Op> {
    let n = before.len();
    let m = after.len();
    let mut scores = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            scores[at(i, j)] = if line_eq(before_text, after_text, before, after, i, j) {
                scores[at(i + 1, j + 1)] + 1
            } else {
                scores[at(i + 1, j)].max(scores[at(i, j + 1)])
            };
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if line_eq(before_text, after_text, before, after, i, j) {
            ops.push(Op::Equal);
            i += 1;
            j += 1;
        } else if scores[at(i + 1, j)] >= scores[at(i, j + 1)] {
            ops.push(Op::Delete);
            i += 1;
        } else {
            ops.push(Op::Insert);
            j += 1;
        }
    }
    while i < n {
        ops.push(Op::Delete);
        i += 1;
    }
    while j < m {
        ops.push(Op::Insert);
        j += 1;
    }
    ops
}

fn coarse_ops(
    before_text: &str,
    after_text: &str,
    before: &[(usize, usize)],
    after: &[(usize, usize)],
) -> Vec<Op> {
    let shared = before.len().min(after.len());
    let mut ops = Vec::new();
    let mut prefix = 0;
    while prefix < shared && line_eq(before_text, after_text, before, after, prefix, prefix) {
        ops.push(Op::Equal);
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < shared - prefix
        && line_eq(
            before_text,
            after_text,
            before,
            after,
            before.len() - 1 - suffix,
            after.len() - 1 - suffix,
        )
    {
        suffix += 1;
    }
    for _ in prefix..(before.len() - suffix) {
        ops.push(Op::Delete);
    }
    for _ in prefix..(after.len() - suffix) {
        ops.push(Op::Insert);
    }
    for _ in 0..suffix {
        ops.push(Op::Equal);
    }
    ops
}

fn line_eq(
    before_text: &str,
    after_text: &str,
    before: &[(usize, usize)],
    after: &[(usize, usize)],
    i: usize,
    j: usize,
) -> bool {
    before_text.get(before[i].0..before[i].1) == after_text.get(after[j].0..after[j].1)
}

fn group_hunks(
    before_text: &str,
    after_text: &str,
    before_lines: &[(usize, usize)],
    after_lines: &[(usize, usize)],
    ops: &[Op],
) -> Vec<TextHunk> {
    let mut hunks = Vec::new();
    let (mut before_index, mut after_index) = (0, 0);
    let mut cursor = 0;
    while cursor < ops.len() {
        if ops[cursor] == Op::Equal {
            before_index += 1;
            after_index += 1;
            cursor += 1;
            continue;
        }
        let before_start = before_index;
        let after_start = after_index;
        while cursor < ops.len() && ops[cursor] != Op::Equal {
            match ops[cursor] {
                Op::Delete => before_index += 1,
                Op::Insert => after_index += 1,
                Op::Equal => {}
            }
            cursor += 1;
        }
        let before_bytes = span(before_lines, before_start, before_index, before_text.len());
        let after_bytes = span(after_lines, after_start, after_index, after_text.len());
        if before_text.get(before_bytes.clone()) != after_text.get(after_bytes.clone()) {
            hunks.push(TextHunk {
                before_bytes,
                after_bytes,
            });
        }
    }
    hunks
}

fn span(lines: &[(usize, usize)], start: usize, end: usize, len: usize) -> Range<usize> {
    let from = lines.get(start).map(|line| line.0).unwrap_or(len);
    let to = if end == 0 {
        from
    } else {
        lines.get(end - 1).map(|line| line.1).unwrap_or(len)
    };
    from..to
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported verbatim from `editor/src/hunks.rs`.
    #[test]
    fn reverting_the_middle_hunk_leaves_the_others() {
        let before = "Alpha paragraph.\n\nMiddle paragraph.\n\nOmega paragraph.\n";
        let after = "Alpha changed.\n\nMiddle edited.\n\nOmega changed.\n";
        let hunks = diff_hunks(before, after);
        assert_eq!(hunks.len(), 3, "{hunks:?}");
        let reverted = revert_hunk_text(before, after, 1).unwrap();
        assert_eq!(
            reverted,
            "Alpha changed.\n\nMiddle paragraph.\n\nOmega changed.\n"
        );
        assert_eq!(diff_hunks(before, &reverted).len(), 2);
    }

    // Ported verbatim from `editor/src/hunks.rs`.
    #[test]
    fn hunks_keep_emoji_and_emdash_intact_and_full_revert_matches() {
        let before = "Café — draft.\n\nSecond line ✨.\n";
        let after = "Café — revision.\n\nSecond line 🌟.\n";
        let hunks = diff_hunks(before, after);
        assert_eq!(hunks.len(), 2);
        let mut current = after.to_owned();
        for index in (0..hunks.len()).rev() {
            current = revert_hunk_text(before, &current, index).unwrap();
        }
        assert_eq!(current, before);
        assert!(diff_hunks(before, before).is_empty());
    }

    #[test]
    fn dto_emits_exact_utf16_offsets_and_word_deltas_across_crlf_frontmatter_and_emoji() {
        let before =
            "---\r\ntitle: Café 🚀\r\n---\r\n\r\nFirst paragraph.\r\n\r\nSecond ✨ line.\r\n";
        let after = "---\r\ntitle: Café 🚀\r\n---\r\n\r\nFirst paragraph.\r\n\r\nSecond 🌟 updated line.\r\n";
        let res = compute_diff_hunks(before, after);
        assert_eq!(res.hunks.len(), 1);
        let hunk = &res.hunks[0];
        assert_eq!(hunk.index, 0);
        assert_eq!(
            &before[hunk.before_start_byte..hunk.before_end_byte],
            "Second ✨ line.\r\n"
        );
        assert_eq!(
            &after[hunk.after_start_byte..hunk.after_end_byte],
            "Second 🌟 updated line.\r\n"
        );
        // Verify UTF-16 code unit slices match UTF-8 slices verbatim.
        let before_u16: Vec<u16> = before.encode_utf16().collect();
        let after_u16: Vec<u16> = after.encode_utf16().collect();
        assert_eq!(
            String::from_utf16(&before_u16[hunk.before_start_utf16..hunk.before_end_utf16])
                .unwrap(),
            "Second ✨ line.\r\n"
        );
        assert_eq!(
            String::from_utf16(&after_u16[hunk.after_start_utf16..hunk.after_end_utf16]).unwrap(),
            "Second 🌟 updated line.\r\n"
        );
        assert_eq!(res.word_delta, 1);
        assert_eq!(res.after_words, res.before_words + 1);
    }

    #[test]
    fn apply_revert_hunk_updates_text_and_errors_out_of_range() {
        let before = "One.\n\nTwo.\n";
        let after = "One edited.\n\nTwo edited.\n";
        let applied = apply_revert_hunk(before, after, 0).unwrap();
        assert!(applied.reverted);
        assert_eq!(applied.content, "One.\n\nTwo edited.\n");
        assert_eq!(applied.hunks.len(), 1);
        assert_eq!(applied.word_delta, 1);

        let err = apply_revert_hunk(before, after, 99).unwrap_err();
        assert!(matches!(err, StudioError::InvalidInput { .. }));
    }

    #[test]
    fn preview_truncates_at_42_unicode_scalars() {
        let long_before = "é".repeat(50);
        let long_after = "✨".repeat(50);
        let res = compute_diff_hunks(&long_before, &long_after);
        assert_eq!(res.hunks.len(), 1);
        assert_eq!(res.hunks[0].removed_preview.chars().count(), 43);
        assert!(res.hunks[0].removed_preview.ends_with('…'));
        assert_eq!(res.hunks[0].added_preview.chars().count(), 43);
        assert!(res.hunks[0].added_preview.ends_with('…'));
    }

    #[test]
    fn handles_pure_insert_pure_delete_and_coarse_fallback() {
        let ins = apply_revert_hunk("", "Added line.\n", 0).unwrap();
        assert_eq!(ins.content, "");
        assert!(ins.hunks.is_empty());

        let del = apply_revert_hunk("Original line.\n", "", 0).unwrap();
        assert_eq!(del.content, "Original line.\n");
        assert!(del.hunks.is_empty());

        // > 640_000 line pairs triggers coarse_ops fallback cleanly.
        let mut before = String::new();
        let mut after = String::new();
        for i in 0..850 {
            before.push_str(&format!("line {i}\n"));
            if i == 425 {
                after.push_str("changed 425\n");
            } else {
                after.push_str(&format!("line {i}\n"));
            }
        }
        let hunks = diff_hunks(&before, &after);
        assert_eq!(hunks.len(), 1);
        assert_eq!(revert_hunk_text(&before, &after, 0).unwrap(), before);
    }

    #[test]
    fn word_count_skips_punctuation_only_tokens() {
        assert_eq!(count_words("Café — draft."), 2);
        assert_eq!(count_words("  ---  ***  "), 0);
        assert_eq!(count_words(""), 0);
    }
}
