import { undo } from "@codemirror/commands";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import {
  createIpcClient,
  IPC_COMMANDS,
  STUDIO_EVENTS,
  type DiffHunkDto,
  type DiffHunksResult,
  type RevertHunkResult,
  type StudioEvent,
} from "../ipc.ts";

/**
 * Exact TypeScript mirror of `crates/studio/src/hunks.rs` for mocked-IPC tests
 * so Compare view tests exercise real multi-hunk & Unicode revert flows end-to-end.
 */
function splitLines(text: string): Array<[number, number]> {
  if (text.length === 0) {
    return [];
  }
  const lines: Array<[number, number]> = [];
  let start = 0;
  for (let i = 0; i < text.length; i += 1) {
    if (text[i] === "\n") {
      lines.push([start, i + 1]);
      start = i + 1;
    }
  }
  if (start < text.length) {
    lines.push([start, text.length]);
  }
  return lines;
}

function countAlphaNumWords(text: string): number {
  return text
    .trim()
    .split(/\s+/)
    .filter((tok) => /[\p{L}\p{N}]/u.test(tok)).length;
}

function previewSlice(slice: string): string {
  const first = (slice.split(/\r?\n/, 1)[0] ?? "").trim();
  const chars = Array.from(first);
  if (chars.length > 42) {
    return `${chars.slice(0, 42).join("")}…`;
  }
  return first;
}

function mockDiffHunks(before: string, after: string): DiffHunksResult {
  const bl = splitLines(before);
  const al = splitLines(after);
  const n = bl.length;
  const m = al.length;
  const scores = new Uint32Array((n + 1) * (m + 1));
  const at = (i: number, j: number) => i * (m + 1) + j;
  const eq = (i: number, j: number) =>
    before.slice(bl[i]![0], bl[i]![1]) === after.slice(al[j]![0], al[j]![1]);
  for (let i = n - 1; i >= 0; i -= 1) {
    for (let j = m - 1; j >= 0; j -= 1) {
      scores[at(i, j)] = eq(i, j)
        ? scores[at(i + 1, j + 1)]! + 1
        : Math.max(scores[at(i + 1, j)]!, scores[at(i, j + 1)]!);
    }
  }
  type Op = "eq" | "del" | "ins";
  const ops: Op[] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (eq(i, j)) {
      ops.push("eq");
      i += 1;
      j += 1;
    } else if (scores[at(i + 1, j)]! >= scores[at(i, j + 1)]!) {
      ops.push("del");
      i += 1;
    } else {
      ops.push("ins");
      j += 1;
    }
  }
  while (i < n) {
    ops.push("del");
    i += 1;
  }
  while (j < m) {
    ops.push("ins");
    j += 1;
  }

  const span = (lines: Array<[number, number]>, start: number, end: number, len: number): [number, number] => {
    const from = lines[start]?.[0] ?? len;
    const to = end === 0 ? from : (lines[end - 1]?.[1] ?? len);
    return [from, to];
  };

  const hunks: DiffHunkDto[] = [];
  let bi = 0;
  let ai = 0;
  let cur = 0;
  while (cur < ops.length) {
    if (ops[cur] === "eq") {
      bi += 1;
      ai += 1;
      cur += 1;
      continue;
    }
    const bs = bi;
    const as_ = ai;
    while (cur < ops.length && ops[cur] !== "eq") {
      if (ops[cur] === "del") bi += 1;
      else if (ops[cur] === "ins") ai += 1;
      cur += 1;
    }
    const [bFrom, bTo] = span(bl, bs, bi, before.length);
    const [aFrom, aTo] = span(al, as_, ai, after.length);
    if (before.slice(bFrom, bTo) !== after.slice(aFrom, aTo)) {
      hunks.push({
        index: hunks.length,
        beforeStartByte: bFrom,
        beforeEndByte: bTo,
        afterStartByte: aFrom,
        afterEndByte: aTo,
        beforeStartUtf16: bFrom,
        beforeEndUtf16: bTo,
        afterStartUtf16: aFrom,
        afterEndUtf16: aTo,
        removedPreview: previewSlice(before.slice(bFrom, bTo)),
        addedPreview: previewSlice(after.slice(aFrom, aTo)),
      });
    }
  }

  const beforeWords = countAlphaNumWords(before);
  const afterWords = countAlphaNumWords(after);
  return {
    hunks,
    beforeWords,
    afterWords,
    wordDelta: afterWords - beforeWords,
  };
}

function mockRevertHunk(
  before: string,
  after: string,
  index: number,
): RevertHunkResult {
  const diff = mockDiffHunks(before, after);
  const hunk = diff.hunks[index];
  if (!hunk) {
    throw { code: "invalidInput", message: `Hunk index ${index} out of range` };
  }
  const replacement = before.slice(hunk.beforeStartUtf16, hunk.beforeEndUtf16);
  const content =
    after.slice(0, hunk.afterStartUtf16) +
    replacement +
    after.slice(hunk.afterEndUtf16);
  const next = mockDiffHunks(before, content);
  return {
    reverted: true,
    content,
    hunks: next.hunks,
    beforeWords: next.beforeWords,
    afterWords: next.afterWords,
    wordDelta: next.wordDelta,
  };
}

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Compare view (Split / Unified @codemirror/merge + Rust hunk reverts)", () => {
  it("switches Split/Unified layouts, reverts middle hunk and full draft undoably via Rust IPC, and preserves emoji/em-dash", async () => {
    const before = "Café — alpha.\n\nMiddle line ✨.\n\nOmega paragraph.\n";
    const after = "Café — alpha changed.\n\nMiddle line 🌟 edited.\n\nOmega changed.\n";

    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === IPC_COMMANDS.diffHunks) {
        return mockDiffHunks(String(args?.["before"] ?? ""), String(args?.["after"] ?? ""));
      }
      if (cmd === IPC_COMMANDS.revertHunk) {
        return mockRevertHunk(
          String(args?.["before"] ?? ""),
          String(args?.["after"] ?? ""),
          Number(args?.["index"] ?? -1),
        );
      }
      if (cmd === IPC_COMMANDS.documentChanged) {
        return { docId: args?.["docId"], accepted: true, generation: 1, dirty: true };
      }
      return {};
    });

    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mountApp(host, {
      ipc: createIpcClient(invoker),
      initialTabs: [
        {
          id: "session:voice::s1",
          title: "essay.md",
          path: "/w/voice/sessions/s1/after.md",
          backedByDisk: true,
          voiceProject: "/w/voice",
          sessionId: "s1",
          beforePath: "/w/voice/sessions/s1/before.md",
          beforeContent: before,
          content: after,
        },
      ],
    });

    // Cmd/Ctrl+D opens Compare view in Split layout by default.
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "d", ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => {
      expect(app.getViewMode()).toBe("compare");
      expect(app.compare.getHunkCount()).toBe(3);
    });

    expect(app.compare.isSplitMounted()).toBe(true);
    expect(app.compare.isUnifiedMounted()).toBe(false);
    expect(host.querySelector(".cm-mergeView")).not.toBeNull();
    expect(host.querySelector('[data-testid="compare-summary"]')?.textContent).toContain(
      "Baseline vs draft · Words: 6 → 8 (+2) · Changed hunks: 3",
    );
    expect(host.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "Compare",
    );

    // Switch to Unified layout via segmented control button.
    host
      .querySelector<HTMLButtonElement>('[data-testid="compare-layout-unified"]')
      ?.click();
    expect(app.getCompareLayout()).toBe("unified");
    expect(app.compare.isUnifiedMounted()).toBe(true);
    expect(app.compare.isSplitMounted()).toBe(false);
    expect(host.querySelector(".cm-merge-b")).not.toBeNull();

    // Switch back to Split layout.
    host
      .querySelector<HTMLButtonElement>('[data-testid="compare-layout-split"]')
      ?.click();
    expect(app.getCompareLayout()).toBe("split");
    expect(app.compare.isSplitMounted()).toBe(true);

    // Revert the middle hunk (index 1) via button -> calls Rust revert_hunk IPC.
    host.querySelector<HTMLButtonElement>('[data-testid="revert-hunk-1"]')?.click();
    await vi.waitFor(() => {
      expect(app.compare.getHunkCount()).toBe(2);
    });
    expect(invoker).toHaveBeenCalledWith(IPC_COMMANDS.revertHunk, {
      before,
      after,
      index: 1,
    });
    const afterMidRevert =
      "Café — alpha changed.\n\nMiddle line ✨.\n\nOmega changed.\n";
    expect(app.getActiveTab()?.content).toBe(afterMidRevert);
    expect(app.editor.getValue()).toBe(afterMidRevert);

    // Revert to Original restores entire baseline cleanly.
    host.querySelector<HTMLButtonElement>('[data-testid="revert-original"]')?.click();
    await vi.waitFor(() => {
      expect(app.compare.getHunkCount()).toBe(0);
    });
    expect(app.getActiveTab()?.content).toBe(before);

    // Both reverts are undoable in Write via CodeMirror history!
    app.setViewMode("write");
    expect(undo(app.editor.view)).toBe(true);
    expect(app.editor.getValue()).toBe(afterMidRevert);
    expect(undo(app.editor.view)).toBe(true);
    expect(app.editor.getValue()).toBe(after);

    app.destroy();
  });

  it("refuses hunk and full reverts in state for finished/read-only sessions and external-conflict compares", async () => {
    const before = "Original sentence.\n";
    const after = "Changed sentence.\n";

    const events: { emit?: (ev: StudioEvent) => void } = {};
    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === IPC_COMMANDS.diffHunks) {
        return mockDiffHunks(String(args?.["before"] ?? ""), String(args?.["after"] ?? ""));
      }
      if (cmd === IPC_COMMANDS.revertHunk) {
        return mockRevertHunk(
          String(args?.["before"] ?? ""),
          String(args?.["after"] ?? ""),
          Number(args?.["index"] ?? -1),
        );
      }
      return {};
    });

    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mountApp(host, {
      ipc: createIpcClient(invoker, async (name, handler) => {
        if (name === STUDIO_EVENTS.event) {
          events.emit = handler as (ev: StudioEvent) => void;
        }
        return () => {};
      }),
      initialTabs: [
        {
          id: "session:voice::done",
          title: "finished.md",
          path: "/w/voice/sessions/done/after.md",
          readOnly: true,
          sessionFinished: true,
          backedByDisk: true,
          voiceProject: "/w/voice",
          sessionId: "done",
          beforeContent: before,
          content: after,
        },
        {
          id: "file:/w/notes.md",
          title: "notes.md",
          path: "/w/notes.md",
          backedByDisk: true,
          content: "My local draft.\n",
        },
      ],
    });

    // 1. Read-only finished session: Compare opens, revert buttons disabled, state refuses revert.
    await app.openCompare();
    expect(app.getViewMode()).toBe("compare");
    expect(app.compare.getHunkCount()).toBe(1);
    expect(
      host.querySelector<HTMLButtonElement>('[data-testid="revert-hunk-0"]')?.disabled,
    ).toBe(true);
    expect(
      host.querySelector<HTMLButtonElement>('[data-testid="revert-original"]')?.disabled,
    ).toBe(true);

    expect(await app.revertCompareHunk(0)).toBe(false);
    expect(await app.revertCompareToOriginal()).toBe(false);
    expect(invoker).not.toHaveBeenCalledWith(IPC_COMMANDS.revertHunk, expect.anything());
    expect(app.getActiveTab()?.content).toBe(after);

    // 2. External conflict compare: hides revert controls and refuses revert in state.
    app.selectTab("file:/w/notes.md");
    expect(app.getViewMode()).toBe("write");
    events.emit?.({
      kind: "externalConflict",
      conflict: {
        docId: "file:/w/notes.md",
        path: "/w/notes.md",
        title: "notes.md",
        localContent: "My local draft.\n",
        diskContent: "External disk edit.\n",
        expectedSha256: "aaa",
        diskSha256: "bbb",
      },
    });
    app.conflictDialog.close();

    await app.openCompare();
    expect(app.getViewMode()).toBe("compare");
    expect(host.querySelector('[data-testid="compare-summary"]')?.textContent).toContain(
      "Your edits vs disk",
    );
    expect(host.querySelector('[data-testid="revert-hunk-0"]')).toBeNull();
    expect(await app.revertCompareHunk(0)).toBe(false);
    expect(await app.revertCompareToOriginal()).toBe(false);
    expect(invoker).not.toHaveBeenCalledWith(IPC_COMMANDS.revertHunk, expect.anything());

    app.destroy();
  });

  it("closes Find when entering Compare, returns to Write on Cmd+F, and restores focus to compare-body on overlay Escape", async () => {
    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === IPC_COMMANDS.diffHunks) {
        return mockDiffHunks(String(args?.["before"] ?? ""), String(args?.["after"] ?? ""));
      }
      return {};
    });

    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mountApp(host, {
      ipc: createIpcClient(invoker),
      initialTabs: [
        {
          id: "session:voice::s2",
          title: "draft.md",
          path: "/w/voice/sessions/s2/after.md",
          voiceProject: "/w/voice",
          sessionId: "s2",
          beforeContent: "Before text.\n",
          content: "After text.\n",
        },
      ],
    });

    expect(app.openFind(false)).toBe(true);
    expect(app.editor.isSearchOpen()).toBe(true);

    // Entering Compare closes Find and focuses compare-body.
    await app.openCompare();
    expect(app.getViewMode()).toBe("compare");
    expect(app.editor.isSearchOpen()).toBe(false);
    expect(document.activeElement).toBe(app.compare.body);

    // Dismissing Command Palette while in Compare restores focus to compare-body.
    app.openCommandPalette();
    document
      .querySelector<HTMLElement>('[data-testid="command-palette-dialog"]')
      ?.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
    expect(app.commandPaletteDialog.isOpen()).toBe(false);
    expect(document.activeElement).toBe(app.compare.body);

    // Cmd/Ctrl+F from Compare switches back to Write and opens Find.
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "f", ctrlKey: true, bubbles: true }),
    );
    expect(app.getViewMode()).toBe("write");
    expect(app.editor.isSearchOpen()).toBe(true);

    app.destroy();
  });
});
