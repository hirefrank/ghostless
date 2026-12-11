import {
  type Extension,
  type Range,
  StateEffect,
  StateField,
} from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import type { JudgeTextResult } from "../ipc.ts";
import { findNonProseRanges, type SourceRange } from "./markdown-decor.ts";

export type VoiceLensKind = "banned" | "confirmed-rule" | "structure";
export type VoiceLensSeverity = "danger" | "warning";

export interface VoiceLensMark {
  readonly from: number;
  readonly to: number;
  readonly kind: VoiceLensKind;
  readonly severity: VoiceLensSeverity;
  readonly label: string;
}

export interface VoiceLensInput {
  readonly enabled: boolean;
  readonly report: JudgeTextResult | null;
}

interface VoiceLensFieldState {
  readonly enabled: boolean;
  readonly report: JudgeTextResult | null;
  readonly decorations: DecorationSet;
}

const WORD_CHAR_RE = /^[\p{L}\p{N}_]$/u;

function overlaps(excluded: readonly SourceRange[], range: SourceRange): boolean {
  return excluded.some((other) => other.from < range.to && other.to > range.from);
}

function isWordBoundary(ch: string | undefined): boolean {
  return ch === undefined || !WORD_CHAR_RE.test(ch);
}

interface CodePointEntry {
  readonly offset: number;
  readonly char: string;
  readonly lower: string;
}

function toCodePoints(text: string): CodePointEntry[] {
  const out: CodePointEntry[] = [];
  let offset = 0;
  while (offset < text.length) {
    const cp = text.codePointAt(offset);
    if (cp === undefined) {
      break;
    }
    const width = cp > 0xffff ? 2 : 1;
    const ch = text.slice(offset, offset + width);
    out.push({ offset, char: ch, lower: ch.toLowerCase() });
    offset += width;
  }
  return out;
}

/**
 * Find case-insensitive whole-word occurrences of `word` outside `excluded`
 * non-prose ranges, matching `editor/src/voice_lens.rs::word_ranges` while
 * preserving exact UTF-16 CodeMirror offsets across multi-byte/emoji text.
 */
export function findWordRanges(
  text: string,
  word: string,
  excluded: readonly SourceRange[],
): readonly SourceRange[] {
  const needle = toCodePoints(word);
  if (needle.length === 0) {
    return [];
  }

  const chars = toCodePoints(text);
  const out: SourceRange[] = [];
  let index = 0;

  while (index + needle.length <= chars.length) {
    let matched = true;
    for (let j = 0; j < needle.length; j += 1) {
      if (chars[index + j]?.lower !== needle[j]?.lower) {
        matched = false;
        break;
      }
    }

    if (matched) {
      const startEntry = chars[index];
      const endIndex = index + needle.length;
      const start = startEntry ? startEntry.offset : text.length;
      const end = chars[endIndex]?.offset ?? text.length;
      const range: SourceRange = { from: start, to: end };
      const before = index > 0 ? chars[index - 1]?.char : undefined;
      const after = chars[endIndex]?.char;
      if (
        isWordBoundary(before) &&
        isWordBoundary(after) &&
        !overlaps(excluded, range)
      ) {
        out.push(range);
      }
      index += needle.length;
    } else {
      index += 1;
    }
  }

  return out;
}

/**
 * Find exact substring occurrences of a structural-tell `excerpt` outside
 * `excluded` non-prose ranges, matching `editor/src/voice_lens.rs::excerpt_ranges`.
 */
export function findExcerptRanges(
  text: string,
  excerpt: string,
  excluded: readonly SourceRange[],
): readonly SourceRange[] {
  if (excerpt.length === 0) {
    return [];
  }
  const out: SourceRange[] = [];
  let pos = 0;
  while (pos < text.length) {
    const start = text.indexOf(excerpt, pos);
    if (start === -1) {
      break;
    }
    const end = start + excerpt.length;
    const range: SourceRange = { from: start, to: end };
    if (!overlaps(excluded, range)) {
      out.push(range);
    }
    pos = end;
  }
  return out;
}

/**
 * Compute all Voice Lens underline marks for `text` and `report`, skipping
 * YAML frontmatter, fenced code, inline code, HTML comments, and `em-dash`
 * summary hits — matching `editor/src/voice_lens.rs::spans`.
 */
export function computeVoiceLensMarks(
  text: string,
  report: JudgeTextResult | null,
): readonly VoiceLensMark[] {
  if (!report || report.needsBuild) {
    return [];
  }

  const excluded = findNonProseRanges(text);
  const marks: VoiceLensMark[] = [];

  for (const hit of report.banned ?? []) {
    for (const range of findWordRanges(text, hit.tell, excluded)) {
      marks.push({
        from: range.from,
        to: range.to,
        kind: "banned",
        severity: "danger",
        label: `Banned tell: ${hit.tell}`,
      });
    }
  }

  for (const hit of report.confirmedRules ?? []) {
    for (const range of findWordRanges(text, hit.word, excluded)) {
      marks.push({
        from: range.from,
        to: range.to,
        kind: "confirmed-rule",
        severity: "warning",
        label: `Confirmed rule: ${hit.word}`,
      });
    }
  }

  for (const hit of report.structure ?? []) {
    if (hit.kind === "em-dash" || hit.excerpt.length === 0) {
      continue;
    }
    for (const range of findExcerptRanges(text, hit.excerpt, excluded)) {
      marks.push({
        from: range.from,
        to: range.to,
        kind: "structure",
        severity: "warning",
        label: `Structural tell (${hit.kind})`,
      });
    }
  }

  return marks;
}

function buildVoiceLensDecorations(
  text: string,
  docLength: number,
  enabled: boolean,
  report: JudgeTextResult | null,
): DecorationSet {
  if (!enabled || !report || report.needsBuild) {
    return Decoration.none;
  }

  const marks = computeVoiceLensMarks(text, report);
  if (marks.length === 0) {
    return Decoration.none;
  }

  const ranges: Range<Decoration>[] = [];
  for (const mark of marks) {
    if (mark.from >= 0 && mark.from < mark.to && mark.to <= docLength) {
      const deco = Decoration.mark({
        class:
          mark.severity === "danger"
            ? "cm-gl-lens cm-gl-lens-danger"
            : "cm-gl-lens cm-gl-lens-warning",
        attributes: {
          "data-lens-kind": mark.kind,
          title: mark.label,
        },
      });
      ranges.push(deco.range(mark.from, mark.to));
    }
  }

  return Decoration.set(ranges, true);
}

/** StateEffect updating the active Voice Lens toggle and latest judge report. */
export const setVoiceLensEffect = StateEffect.define<VoiceLensInput>();

/**
 * CodeMirror 6 `StateField` rendering Voice Lens underlines on non-prose-stripped
 * ranges whenever Voice Lens is enabled and a judge report is attached.
 */
export const voiceLensField = StateField.define<VoiceLensFieldState>({
  create() {
    return {
      enabled: true,
      report: null,
      decorations: Decoration.none,
    };
  },
  update(value, tr) {
    let enabled = value.enabled;
    let report = value.report;
    let changed = false;

    for (const effect of tr.effects) {
      if (effect.is(setVoiceLensEffect)) {
        enabled = effect.value.enabled;
        report = effect.value.report;
        changed = true;
      }
    }

    if (!changed && !tr.docChanged) {
      return value;
    }

    const docText = tr.state.doc.toString();
    return {
      enabled,
      report,
      decorations: buildVoiceLensDecorations(
        docText,
        tr.state.doc.length,
        enabled,
        report,
      ),
    };
  },
  provide: (field) => EditorView.decorations.from(field, (state) => state.decorations),
});

/** CodeMirror 6 extension enabling Voice Lens `StateField` underlines. */
export function voiceLensExtension(): Extension {
  return voiceLensField;
}
