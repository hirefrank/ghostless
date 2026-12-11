import { type Extension, type Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

export interface SourceRange {
  readonly from: number;
  readonly to: number;
}

export interface FrontmatterField {
  readonly key: string;
  readonly value: string;
}

export interface HeadingEntry {
  readonly level: number;
  readonly title: string;
  readonly offset: number;
}

export type MarkdownLineKind =
  | "frontmatter-delim"
  | "frontmatter"
  | "fence-delim"
  | "fence-body"
  | "prose";

export interface ClassifiedLine {
  /** 1-based line number in the document. */
  readonly lineNumber: number;
  /** UTF-16 start offset of the line in the document. */
  readonly from: number;
  /** UTF-16 end offset excluding trailing `\r` / `\n`. */
  readonly to: number;
  /** UTF-16 end offset including trailing newline (if any). */
  readonly lineEnd: number;
  /** Line text without trailing `\r` / `\n`. */
  readonly text: string;
  readonly kind: MarkdownLineKind;
}

export interface MarkdownDecorOptions {
  readonly placeholderToken?: string;
}

function stripLineEnding(rawLine: string): string {
  let end = rawLine.length;
  while (end > 0) {
    const ch = rawLine.charCodeAt(end - 1);
    if (ch === 10 || ch === 13) {
      end -= 1;
    } else {
      break;
    }
  }
  return rawLine.slice(0, end);
}

/**
 * Find the UTF-16 end offset of a leading YAML frontmatter block (`---\n...\n---`),
 * matching `editor/src/markdown_decor.rs::frontmatter_end` across both `\r\n` and `\n`.
 */
export function findFrontmatterEnd(text: string): number | null {
  const firstNewline = text.indexOf("\n");
  if (firstNewline === -1) {
    return null;
  }
  const firstEnd = firstNewline + 1;
  if (stripLineEnding(text.slice(0, firstEnd)) !== "---") {
    return null;
  }

  let offset = firstEnd;
  while (offset < text.length) {
    const nextNewline = text.indexOf("\n", offset);
    const lineEnd = nextNewline === -1 ? text.length : nextNewline + 1;
    if (stripLineEnding(text.slice(offset, lineEnd)) === "---") {
      return lineEnd;
    }
    offset = lineEnd;
  }
  return null;
}

/**
 * Parse top-level `key: value` pairs from YAML frontmatter, matching
 * `editor/src/markdown_decor.rs::parse_frontmatter_fields`.
 */
export function parseFrontmatterFields(text: string): readonly FrontmatterField[] {
  const end = findFrontmatterEnd(text);
  if (end === null) {
    return [];
  }

  const fields: FrontmatterField[] = [];
  let offset = 0;
  let lineIndex = 0;
  while (offset < end) {
    const nextNewline = text.indexOf("\n", offset);
    const lineEnd = nextNewline === -1 || nextNewline + 1 > end ? end : nextNewline + 1;
    const line = stripLineEnding(text.slice(offset, lineEnd));
    if (lineIndex > 0 && lineEnd < end) {
      const colon = line.indexOf(":");
      if (colon !== -1) {
        const key = line.slice(0, colon).trim();
        if (key.length > 0) {
          fields.push({ key, value: line.slice(colon + 1).trim() });
        }
      }
    }
    offset = lineEnd;
    lineIndex += 1;
  }
  return fields;
}

function detectFenceMarker(lineText: string): "`" | "~" | null {
  const trimmed = lineText.trimStart();
  const first = trimmed[0];
  if (first !== "`" && first !== "~") {
    return null;
  }
  let count = 0;
  while (count < trimmed.length && trimmed[count] === first) {
    count += 1;
  }
  return count >= 3 ? first : null;
}

/**
 * Classify every line in a Markdown document into frontmatter, fenced code,
 * or prose, preserving exact UTF-16 offsets across `\r\n` and `\n`.
 */
export function classifyMarkdownLines(text: string): readonly ClassifiedLine[] {
  if (text.length === 0) {
    return [];
  }

  const fmEnd = findFrontmatterEnd(text) ?? 0;
  const result: ClassifiedLine[] = [];
  let offset = 0;
  let lineNumber = 1;
  let activeFence: "`" | "~" | null = null;

  while (offset < text.length) {
    const nextNewline = text.indexOf("\n", offset);
    const lineEnd = nextNewline === -1 ? text.length : nextNewline + 1;
    const rawLine = text.slice(offset, lineEnd);
    const content = stripLineEnding(rawLine);
    const to = offset + content.length;

    let kind: MarkdownLineKind;
    if (offset < fmEnd) {
      kind = offset === 0 || lineEnd === fmEnd ? "frontmatter-delim" : "frontmatter";
    } else {
      const marker = detectFenceMarker(content);
      if (marker !== null && (activeFence === null || activeFence === marker)) {
        activeFence = activeFence !== null ? null : marker;
        kind = "fence-delim";
      } else if (activeFence !== null) {
        kind = "fence-body";
      } else {
        kind = "prose";
      }
    }

    result.push({
      lineNumber,
      from: offset,
      to,
      lineEnd,
      text: content,
      kind,
    });

    offset = lineEnd;
    lineNumber += 1;
  }

  return result;
}

function parseHeading(lineText: string): { level: number; titleStart: number } | null {
  let count = 0;
  while (count < lineText.length && lineText.charCodeAt(count) === 35 /* '#' */) {
    count += 1;
  }
  if (count > 0 && count <= 6 && lineText.charCodeAt(count) === 32 /* ' ' */) {
    return { level: count, titleStart: count + 1 };
  }
  return null;
}

/**
 * Extract ATX headings outside frontmatter and fenced code blocks, matching
 * `editor/src/markdown_decor.rs::extract_headings`.
 */
export function extractHeadings(text: string): readonly HeadingEntry[] {
  const headings: HeadingEntry[] = [];
  for (const line of classifyMarkdownLines(text)) {
    if (line.kind !== "prose") {
      continue;
    }
    const parsed = parseHeading(line.text);
    if (!parsed) {
      continue;
    }
    headings.push({
      level: parsed.level,
      title: line.text.slice(parsed.titleStart).trim(),
      offset: line.from,
    });
  }
  return headings;
}

function findInlineCodeInLine(lineText: string): readonly SourceRange[] {
  const ranges: SourceRange[] = [];
  let pos = 0;
  while (pos < lineText.length) {
    const start = lineText.indexOf("`", pos);
    if (start === -1) {
      break;
    }
    const end = lineText.indexOf("`", start + 1);
    if (end === -1) {
      break;
    }
    ranges.push({ from: start, to: end + 1 });
    pos = end + 1;
  }
  return ranges;
}

function findHtmlCommentRanges(
  text: string,
  baseExcluded: readonly SourceRange[],
): readonly SourceRange[] {
  const ranges: SourceRange[] = [];
  let pos = 0;
  while (pos < text.length) {
    const start = text.indexOf("<!--", pos);
    if (start === -1) {
      break;
    }
    if (baseExcluded.some((r) => r.from <= start && start < r.to)) {
      pos = start + 4;
      continue;
    }
    const end = text.indexOf("-->", start + 4);
    if (end === -1) {
      break;
    }
    const to = end + 3;
    ranges.push({ from: start, to });
    pos = to;
  }
  return ranges;
}

/**
 * YAML frontmatter, fenced code lines, inline code spans, and HTML comments.
 * Voice Lens marks and placeholders both skip these ranges, matching
 * `editor/src/markdown_decor.rs::non_prose_ranges` and `ghostless-core`'s
 * non-prose stripping.
 */
export function findNonProseRanges(text: string): readonly SourceRange[] {
  const excluded: SourceRange[] = [];
  const fmEnd = findFrontmatterEnd(text);
  if (fmEnd !== null) {
    excluded.push({ from: 0, to: fmEnd });
  }
  for (const line of classifyMarkdownLines(text)) {
    if (line.kind === "frontmatter" || line.kind === "frontmatter-delim") {
      continue;
    }
    if (line.kind === "fence-delim" || line.kind === "fence-body") {
      excluded.push({ from: line.from, to: line.lineEnd });
    } else {
      for (const code of findInlineCodeInLine(line.text)) {
        excluded.push({ from: line.from + code.from, to: line.from + code.to });
      }
    }
  }
  for (const comment of findHtmlCommentRanges(text, excluded)) {
    excluded.push(comment);
  }
  return excluded;
}

function isGenericPlaceholderName(name: string): boolean {
  if (name.length < 2) {
    return false;
  }
  const first = name.charCodeAt(0);
  if (first < 65 || first > 90) {
    return false;
  }
  for (let i = 1; i < name.length; i += 1) {
    const code = name.charCodeAt(i);
    const isUpper = code >= 65 && code <= 90;
    const isDigit = code >= 48 && code <= 57;
    const isSep = code === 32 || code === 95 || code === 45; // ' ', '_', '-'
    if (!isUpper && !isDigit && !isSep) {
      return false;
    }
  }
  return true;
}

/**
 * Find `[TOKEN: ...]` placeholder ranges outside non-prose regions, matching
 * `editor/src/markdown_decor.rs::find_placeholder_ranges`.
 */
export function findPlaceholderRanges(
  text: string,
  placeholderToken?: string,
): readonly SourceRange[] {
  const ranges: SourceRange[] = [];
  const excluded = findNonProseRanges(text);
  const customLower = placeholderToken?.toLowerCase();
  let pos = 0;

  while (pos < text.length) {
    const start = text.indexOf("[", pos);
    if (start === -1) {
      break;
    }
    const end = text.indexOf("]", start + 1);
    if (end === -1) {
      break;
    }
    const candidateFrom = start;
    const candidateTo = end + 1;
    const overlapsExcluded = excluded.some(
      (r) => r.from < candidateTo && r.to > candidateFrom,
    );

    if (!overlapsExcluded) {
      const inner = text.slice(start + 1, end);
      const colon = inner.indexOf(":");
      if (colon !== -1) {
        const name = inner.slice(0, colon);
        if (
          isGenericPlaceholderName(name) ||
          (customLower !== undefined && name.toLowerCase() === customLower)
        ) {
          ranges.push({ from: candidateFrom, to: candidateTo });
          pos = candidateTo;
          continue;
        }
      }
    }
    pos = start + 1;
  }

  return ranges;
}

const frontmatterDelimDeco = Decoration.line({
  class: "cm-gl-frontmatter cm-gl-frontmatter-delim",
});
const frontmatterBodyDeco = Decoration.line({
  class: "cm-gl-frontmatter",
});
const fenceDelimDeco = Decoration.line({
  class: "cm-gl-code-fence cm-gl-code-fence-delim",
});
const fenceBodyDeco = Decoration.line({
  class: "cm-gl-code-fence cm-gl-code-fence-body",
});
const placeholderMarkDeco = Decoration.mark({
  class: "cm-gl-placeholder",
});

function buildDecorations(view: EditorView, placeholderToken?: string): DecorationSet {
  const text = view.state.doc.toString();
  const docLen = view.state.doc.length;
  const ranges: Range<Decoration>[] = [];

  for (const line of classifyMarkdownLines(text)) {
    if (line.from > docLen) {
      continue;
    }
    switch (line.kind) {
      case "frontmatter-delim":
        ranges.push(frontmatterDelimDeco.range(line.from));
        break;
      case "frontmatter":
        ranges.push(frontmatterBodyDeco.range(line.from));
        break;
      case "fence-delim":
        ranges.push(fenceDelimDeco.range(line.from));
        break;
      case "fence-body":
        ranges.push(fenceBodyDeco.range(line.from));
        break;
      case "prose":
        break;
    }
  }

  for (const placeholder of findPlaceholderRanges(text, placeholderToken)) {
    if (placeholder.from < placeholder.to && placeholder.to <= docLen) {
      ranges.push(placeholderMarkDeco.range(placeholder.from, placeholder.to));
    }
  }

  return Decoration.set(ranges, true);
}

/**
 * CodeMirror 6 extension adding Ghostless Markdown decorations for YAML
 * frontmatter, fenced code blocks (backticks and tildes), and writer
 * placeholders.
 */
export function markdownDecorationsExtension(options: MarkdownDecorOptions = {}): Extension {
  const token = options.placeholderToken;
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;

      constructor(view: EditorView) {
        this.decorations = buildDecorations(view, token);
      }

      update(update: ViewUpdate): void {
        if (update.docChanged) {
          this.decorations = buildDecorations(update.view, token);
        }
      }
    },
    {
      decorations: (plugin) => plugin.decorations,
    },
  );
}
