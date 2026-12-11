import { afterEach, describe, expect, it } from "vitest";
import {
  classifyMarkdownLines,
  extractHeadings,
  findFrontmatterEnd,
  findNonProseRanges,
  findPlaceholderRanges,
  parseFrontmatterFields,
} from "../editor/markdown-decor.ts";
import { createMarkdownEditor } from "../editor/markdown-editor.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Markdown decorations and structure analysis (ported from editor/src/markdown_decor.rs)", () => {
  it("parses frontmatter fields and extracts headings skipping code fences (frontmatter_and_headings)", () => {
    const text =
      "---\nstage: seeded\nowner: frank\n---\n# Title\n```\n# comment\n```\n## Café";
    expect(parseFrontmatterFields(text)).toEqual([
      { key: "stage", value: "seeded" },
      { key: "owner", value: "frank" },
    ]);
    expect(extractHeadings(text).map((h) => h.title)).toEqual(["Title", "Café"]);
  });

  it("finds placeholders while skipping inline/fenced code and matching custom token (placeholders_skip_code_and_match_custom)", () => {
    const text =
      "[WRITER: your take] [FRANK: add story] [frank: x] [see p. 3] `[WRITER: code]`\n```\n[TODO: code]\n```";
    const found = findPlaceholderRanges(text, "Frank").map((r) =>
      text.slice(r.from, r.to),
    );
    expect(found).toEqual([
      "[WRITER: your take]",
      "[FRANK: add story]",
      "[frank: x]",
    ]);
  });

  it("handles LF and CRLF frontmatter, closing at EOF, and ignores unclosed or non-leading ---", () => {
    const crlf = "---\r\nstage: Café\r\nowner: frank\r\n---\r\n# Body\r\n";
    const end = findFrontmatterEnd(crlf);
    expect(end).not.toBeNull();
    expect(crlf.slice(0, end!)).toBe("---\r\nstage: Café\r\nowner: frank\r\n---\r\n");
    expect(crlf.slice(end!)).toBe("# Body\r\n");
    expect(parseFrontmatterFields(crlf)).toEqual([
      { key: "stage", value: "Café" },
      { key: "owner", value: "frank" },
    ]);

    const eofClosed = "---\na: 1\n---";
    expect(findFrontmatterEnd(eofClosed)).toBe(eofClosed.length);

    expect(findFrontmatterEnd("---\na: 1\nno closing")).toBeNull();
    expect(findFrontmatterEnd("\n---\na: 1\n---\n")).toBeNull();
    expect(findFrontmatterEnd("---")).toBeNull();
  });

  it("classifies backtick and tilde code fences, nested mismatched fences, and unclosed fences", () => {
    const text = [
      "---",
      "title: Notes",
      "---",
      "Intro prose",
      "```ts",
      "~~~ not closing backtick",
      "const x = 1;",
      "```",
      "Middle prose",
      "~~~",
      "``` not closing tilde",
      "~~~",
      "```",
      "unclosed fence to EOF",
    ].join("\n");

    const lines = classifyMarkdownLines(text);
    expect(lines.map((l) => l.kind)).toEqual([
      "frontmatter-delim",
      "frontmatter",
      "frontmatter-delim",
      "prose",
      "fence-delim",
      "fence-body",
      "fence-body",
      "fence-delim",
      "prose",
      "fence-delim",
      "fence-body",
      "fence-delim",
      "fence-delim",
      "fence-body",
    ]);
  });

  it("keeps all offsets within valid UTF-16 codepoint boundaries across Unicode, smart quotes, and emoji (utf8_spans_are_on_boundaries)", () => {
    const text =
      "---\nstage: seeded\n---\n# Café — “smart quotes” 🦀\n> こんにちは ✨ **bold** `code` [WRITER: your take]\n```\n🦀 delve\n```\n";
    const nonProse = findNonProseRanges(text);
    const placeholders = findPlaceholderRanges(text);

    for (const range of [...nonProse, ...placeholders]) {
      expect(range.from).toBeGreaterThanOrEqual(0);
      expect(range.to).toBeGreaterThanOrEqual(range.from);
      expect(range.to).toBeLessThanOrEqual(text.length);
      // Never split a UTF-16 surrogate pair
      if (range.from > 0 && range.from < text.length) {
        const code = text.charCodeAt(range.from);
        expect(code < 0xdc00 || code > 0xdfff).toBe(true);
      }
      if (range.to > 0 && range.to < text.length) {
        const code = text.charCodeAt(range.to);
        expect(code < 0xdc00 || code > 0xdfff).toBe(true);
      }
    }

    expect(placeholders.map((r) => text.slice(r.from, r.to))).toEqual([
      "[WRITER: your take]",
    ]);
  });

  it("applies live CodeMirror line and mark decorations for frontmatter, code fences, and placeholders", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const doc = [
      "---",
      "stage: seeded",
      "---",
      "# Draft",
      "Lead with [WRITER: anecdote].",
      "```rust",
      "let x = 42;",
      "```",
    ].join("\n");

    const editor = createMarkdownEditor({
      parent: host,
      doc,
    });

    const lines = Array.from(host.querySelectorAll(".cm-line"));
    expect(lines).toHaveLength(8);
    expect(lines[0]?.classList.contains("cm-gl-frontmatter")).toBe(true);
    expect(lines[0]?.classList.contains("cm-gl-frontmatter-delim")).toBe(true);
    expect(lines[1]?.classList.contains("cm-gl-frontmatter")).toBe(true);
    expect(lines[1]?.classList.contains("cm-gl-frontmatter-delim")).toBe(false);
    expect(lines[2]?.classList.contains("cm-gl-frontmatter")).toBe(true);
    expect(lines[2]?.classList.contains("cm-gl-frontmatter-delim")).toBe(true);

    expect(lines[3]?.classList.contains("cm-gl-frontmatter")).toBe(false);
    expect(lines[3]?.classList.contains("cm-gl-code-fence")).toBe(false);

    expect(lines[5]?.classList.contains("cm-gl-code-fence-delim")).toBe(true);
    expect(lines[6]?.classList.contains("cm-gl-code-fence-body")).toBe(true);
    expect(lines[7]?.classList.contains("cm-gl-code-fence-delim")).toBe(true);

    const placeholderMarks = host.querySelectorAll(".cm-gl-placeholder");
    expect(placeholderMarks).toHaveLength(1);
    expect(placeholderMarks[0]?.textContent).toBe("[WRITER: anecdote]");

    // Editing to break frontmatter updates decorations dynamically.
    editor.setValue("Not frontmatter\n~~~\ncode\n~~~");
    const updatedLines = Array.from(host.querySelectorAll(".cm-line"));
    expect(updatedLines[0]?.classList.contains("cm-gl-frontmatter")).toBe(false);
    expect(updatedLines[1]?.classList.contains("cm-gl-code-fence-delim")).toBe(true);
    expect(updatedLines[2]?.classList.contains("cm-gl-code-fence-body")).toBe(true);
    expect(updatedLines[3]?.classList.contains("cm-gl-code-fence-delim")).toBe(true);

    editor.destroy();
  });
});
