import { afterEach, describe, expect, it } from "vitest";
import { createMarkdownEditor } from "../editor/markdown-editor.ts";
import {
  computeVoiceLensMarks,
  findExcerptRanges,
  findWordRanges,
  voiceLensField,
} from "../editor/voice-lens.ts";
import type { JudgeTextResult } from "../ipc.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

function sampleReport(): JudgeTextResult {
  return {
    ok: false,
    score: 42,
    section: "all",
    banned: [{ tell: "delve", count: 1 }],
    confirmedRules: [
      { id: "cut:elevate", word: "elevate", scope: "confirmed", count: 1 },
    ],
    structure: [
      { kind: "not-x-its-y", excerpt: "not a draft, it's a letter" },
      { kind: "em-dash", excerpt: "1.5 per 1k vs target 2" },
    ],
  };
}

describe("Voice Lens underline mapping (ported from editor/src/voice_lens.rs)", () => {
  it("underlines whole words and skips non-prose ranges and em-dash summaries", () => {
    const text = [
      "---",
      "tell: delve",
      "---",
      "",
      "Please delve, then delved, and elevate.",
      "",
      "```",
      "delve",
      "```",
      "",
      "~~~",
      "elevate",
      "~~~",
      "",
      "<!-- delve and not a draft, it's a letter -->",
      "",
      "Use `elevate` in code. not a draft, it's a letter — ✨",
      "The rate is 1.5 per 1k vs target 2.",
      "",
    ].join("\n");

    const marks = computeVoiceLensMarks(text, sampleReport());

    const marked = (start: number, needle: string, kind?: string) =>
      marks.some(
        (m) =>
          m.from === start &&
          m.to === start + needle.length &&
          (kind === undefined || m.kind === kind),
      );

    const proseDelve = text.indexOf("Please delve") + "Please ".length;
    expect(marked(proseDelve, "delve", "banned")).toBe(true);

    const proseElevate = text.indexOf("and elevate") + "and ".length;
    expect(marked(proseElevate, "elevate", "confirmed-rule")).toBe(true);

    const proseLetter = text.lastIndexOf("not a draft, it's a letter");
    expect(marked(proseLetter, "not a draft, it's a letter", "structure")).toBe(
      true,
    );

    // Partial word match (`delved`) is never underlined.
    expect(marks.some((m) => m.from === text.indexOf("delved"))).toBe(false);

    // Frontmatter `tell: delve` is skipped.
    const fmDelve = text.indexOf("tell: delve") + "tell: ".length;
    expect(marks.some((m) => m.from === fmDelve)).toBe(false);

    // Backtick and tilde fenced code blocks are skipped.
    const fencedDelve = text.indexOf("```\ndelve") + 4;
    expect(marks.some((m) => m.from === fencedDelve)).toBe(false);
    const tildeElevate = text.indexOf("~~~\nelevate") + 4;
    expect(marks.some((m) => m.from === tildeElevate)).toBe(false);

    // HTML comments are skipped for both words and structural excerpts.
    const commentDelve = text.indexOf("<!-- delve") + "<!-- ".length;
    expect(marks.some((m) => m.from === commentDelve)).toBe(false);
    const commentLetter = text.indexOf("not a draft, it's a letter");
    expect(marks.some((m) => m.from === commentLetter)).toBe(false);

    // Inline code is skipped.
    const codedElevate = text.indexOf("`elevate`") + 1;
    expect(marks.some((m) => m.from === codedElevate)).toBe(false);

    // Em-dash summary hit is never underlined in prose.
    const summaryOffset = text.indexOf("1.5 per 1k vs target 2");
    expect(marks.some((m) => m.from === summaryOffset)).toBe(false);

    // Exact total mark count: 1 banned + 1 confirmed-rule + 1 structure.
    expect(marks).toHaveLength(3);
  });

  it("handles CRLF frontmatter, case-insensitive words, multi-word phrases, and emoji/UTF-16 offsets cleanly", () => {
    const text =
      "---\r\ntell: delve\r\n---\r\n🦀 Café — ✨Delve✨ and it's worth noting, こんにちは DELVE!\r\n";
    const report: JudgeTextResult = {
      ok: false,
      score: 50,
      banned: [
        { tell: "delve", count: 2 },
        { tell: "it's worth noting", count: 1 },
      ],
      confirmedRules: [],
      structure: [],
    };

    const marks = computeVoiceLensMarks(text, report);
    expect(marks).toHaveLength(3);
    expect(marks.map((m) => text.slice(m.from, m.to))).toEqual([
      "Delve",
      "DELVE",
      "it's worth noting",
    ]);

    // Never split UTF-16 surrogate pairs.
    for (const mark of marks) {
      const startCode = text.charCodeAt(mark.from);
      expect(startCode < 0xdc00 || startCode > 0xdfff).toBe(true);
      if (mark.to < text.length) {
        const endCode = text.charCodeAt(mark.to);
        expect(endCode < 0xdc00 || endCode > 0xdfff).toBe(true);
      }
    }
  });

  it("returns empty marks for null, needsBuild, or empty needles/excerpts", () => {
    expect(computeVoiceLensMarks("Please delve.", null)).toEqual([]);
    expect(
      computeVoiceLensMarks("Please delve.", {
        needsBuild: true,
        error: "No voice-stats.json yet.",
      }),
    ).toEqual([]);
    expect(findWordRanges("hello world", "", [])).toEqual([]);
    expect(findExcerptRanges("hello world", "", [])).toEqual([]);
  });

  it("renders CodeMirror StateField underline decorations, toggles off/on, and updates live on edits", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const doc = [
      "---",
      "title: delve",
      "---",
      "We delve to elevate. not a draft, it's a letter.",
    ].join("\n");

    const editor = createMarkdownEditor({
      parent: host,
      doc,
    });

    // No report initially -> no lens underlines.
    expect(host.querySelectorAll(".cm-gl-lens")).toHaveLength(0);

    // Dispatch report via StateEffect -> StateField emits danger + warning underlines.
    const report = sampleReport();
    editor.setVoiceLens({ enabled: true, report });

    const dangerMarks = Array.from(host.querySelectorAll(".cm-gl-lens-danger"));
    const warningMarks = Array.from(host.querySelectorAll(".cm-gl-lens-warning"));
    expect(dangerMarks.map((el) => el.textContent)).toEqual(["delve"]);
    expect(warningMarks.map((el) => el.textContent)).toEqual([
      "elevate",
      "not a draft, it's a letter",
    ]);
    expect(dangerMarks[0]?.getAttribute("data-lens-kind")).toBe("banned");

    // Verify StateField state directly.
    const fieldState = editor.view.state.field(voiceLensField);
    expect(fieldState.enabled).toBe(true);
    expect(fieldState.report).toBe(report);

    // Toggling Voice Lens off clears all underline decorations immediately.
    editor.setVoiceLens({ enabled: false, report });
    expect(host.querySelectorAll(".cm-gl-lens")).toHaveLength(0);

    // Re-enabling restores them.
    editor.setVoiceLens({ enabled: true, report });
    expect(host.querySelectorAll(".cm-gl-lens")).toHaveLength(3);

    // Wrapping `delve` in inline code immediately removes its underline via StateField update.
    const delvePos = editor.getValue().indexOf("We delve") + 3;
    editor.view.dispatch({
      changes: { from: delvePos, to: delvePos + "delve".length, insert: "`delve`" },
    });
    expect(host.querySelectorAll(".cm-gl-lens-danger")).toHaveLength(0);
    expect(host.querySelectorAll(".cm-gl-lens-warning")).toHaveLength(2);

    editor.destroy();
  });
});
