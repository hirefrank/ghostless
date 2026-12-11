import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import { locateFolderMatch } from "../folder-search-dialog.ts";
import {
  createIpcClient,
  IPC_COMMANDS,
  type FolderSearchMatch,
  type FolderSearchResult,
} from "../ipc.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

function setInputValue(input: HTMLInputElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

function createWorkspaceMockIpc(overrides: {
  searchHandler?: (request: Record<string, unknown>) => Promise<FolderSearchResult>;
  files?: Record<string, { content: string; name: string; relPath?: string; readOnly?: boolean }>;
} = {}) {
  const files: Record<string, { content: string; name: string; relPath?: string; readOnly?: boolean }> = {
    "/ws/drafts/a.md": {
      name: "a.md",
      relPath: "drafts/a.md",
      content: "🚀 first\r\nCafé and café\r\n",
    },
    "/ws/seeds/update-your-story/answers.md": {
      name: "answers.md",
      relPath: "seeds/update-your-story/answers.md",
      content: "# Answers\n\nSome notes here.\n",
    },
    "/ws/legacy/ai_tells.md": {
      name: "ai_tells.md",
      relPath: "legacy/ai_tells.md",
      content: "# AI Tells\n\nDo not delve.\n",
    },
    "/ws/voice/sessions/2026-01-02-notes/after.md": {
      name: "after.md",
      content: "Café final draft [WRITER: add detail]\n",
    },
    "/ws/voice/sessions/2026-01-02-notes/before.md": {
      name: "before.md",
      content: "Café original draft\n",
    },
    "/ws/voice/voice-guide.md": {
      name: "voice-guide.md",
      content: "# Voice Guide\n",
      readOnly: true,
    },
    ...overrides.files,
  };

  const cancelSearch = vi.fn();
  const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
    switch (cmd) {
      case IPC_COMMANDS.resolveProject:
        return { project: "/ws/voice", source: "workspace", name: "Demo Voice" };
      case IPC_COMMANDS.scanWorkspace:
        return {
          root: "/ws",
          voiceProject: "/ws/voice",
          defaultExpanded: ["drafts", "seeds"],
          nodes: [
            {
              name: "drafts",
              relPath: "drafts",
              absPath: "/ws/drafts",
              dir: true,
              readOnly: false,
              children: [
                {
                  name: "a.md",
                  relPath: "drafts/a.md",
                  absPath: "/ws/drafts/a.md",
                  dir: false,
                  kind: "writing",
                  readOnly: false,
                },
              ],
            },
            {
              name: "seeds",
              relPath: "seeds",
              absPath: "/ws/seeds",
              dir: true,
              readOnly: false,
              children: [
                {
                  name: "update-your-story",
                  relPath: "seeds/update-your-story",
                  absPath: "/ws/seeds/update-your-story",
                  dir: true,
                  readOnly: false,
                  children: [
                    {
                      name: "answers.md",
                      relPath: "seeds/update-your-story/answers.md",
                      absPath: "/ws/seeds/update-your-story/answers.md",
                      dir: false,
                      kind: "writing",
                      readOnly: false,
                    },
                  ],
                },
              ],
            },
            {
              name: "legacy",
              relPath: "legacy",
              absPath: "/ws/legacy",
              dir: true,
              readOnly: false,
              children: [
                {
                  name: "ai_tells.md",
                  relPath: "legacy/ai_tells.md",
                  absPath: "/ws/legacy/ai_tells.md",
                  dir: false,
                  kind: "writing",
                  readOnly: false,
                },
              ],
            },
          ],
        };
      case IPC_COMMANDS.sessionsList:
        return [
          {
            id: "2026-01-02-notes",
            status: "editing",
            path: "sessions/2026-01-02-notes",
            afterPath: "/ws/voice/sessions/2026-01-02-notes/after.md",
            beforePath: "/ws/voice/sessions/2026-01-02-notes/before.md",
            sourceDraftName: "draft.md",
            origin: "ai-first",
            section: "notes",
          },
        ];
      case IPC_COMMANDS.openFile: {
        const path = String(args?.["path"] ?? "");
        const entry = files[path];
        if (!entry) {
          throw { code: "notFound", message: `Not found: ${path}` };
        }
        return {
          path,
          ...(entry.relPath ? { relPath: entry.relPath } : {}),
          name: entry.name,
          content: entry.content,
          sha256: "sha-demo",
          readOnly: entry.readOnly ?? false,
          kind: "writing",
        };
      }
      case IPC_COMMANDS.searchWorkspace: {
        const req = (args?.["request"] ?? {}) as Record<string, unknown>;
        if (overrides.searchHandler) {
          return overrides.searchHandler(req);
        }
        return {
          requestId: Number(req["requestId"] ?? 1),
          query: String(req["query"] ?? ""),
          matches: [],
          cancelled: false,
          truncated: false,
        } satisfies FolderSearchResult;
      }
      case IPC_COMMANDS.cancelWorkspaceSearch:
        cancelSearch();
        return 1;
      case IPC_COMMANDS.rulesList:
        return { minimumSupport: 2, confirmed: [], hypotheses: [], rejected: [], retired: [] };
      case IPC_COMMANDS.checksList:
        return { confirmed: [], pending: [], rejected: [] };
      case IPC_COMMANDS.judgeText:
        return { ok: true, score: 90, checks: [], banned: [], confirmedRules: [], structure: [], placeholders: [] };
      case IPC_COMMANDS.startWatching:
        return 1;
      case IPC_COMMANDS.stopWatching:
      case IPC_COMMANDS.registerDocument:
      case IPC_COMMANDS.unregisterDocument:
      case IPC_COMMANDS.checkRecovery:
      case IPC_COMMANDS.documentChanged:
        return null;
      default:
        return {};
    }
  });

  return {
    ipc: createIpcClient(invoker, async () => () => {}),
    invoker,
    cancelSearch,
    files,
  };
}

describe("Folder Search, Quick Switcher, and Command Palette overlays", () => {
  it("runs cancellable Rust folder search, drops stale superseded replies, and jumps to exact UTF-16 match", async () => {
    let resolveFirst!: (result: FolderSearchResult) => void;
    let searchCalls = 0;

    const hit: FolderSearchMatch = {
      relPath: "drafts/a.md",
      absPath: "/ws/drafts/a.md",
      lineNo: 2,
      byteOffset: 11, // "🚀 first\r\n" is 11 UTF-8 bytes
      utf16Offset: 10, // "🚀 first\r\n" is 10 UTF-16 code units
      utf16End: 14,
      byteColumn: 0,
      preview: "Café and café",
      sourceLine: "Café and café",
    };

    const { ipc, invoker, cancelSearch } = createWorkspaceMockIpc({
      searchHandler: async (req) => {
        searchCalls += 1;
        const requestId = Number(req["requestId"]);
        const query = String(req["query"]);
        if (searchCalls === 1) {
          return new Promise<FolderSearchResult>((resolve) => {
            resolveFirst = resolve;
          });
        }
        return {
          requestId,
          query,
          matches: [hit],
          cancelled: false,
          truncated: false,
        };
      },
    });

    const container = document.createElement("div");
    document.body.appendChild(container);
    const app = mountApp(container, {
      ipc,
      folderSearchDelayMs: 0,
      judgeDelayMs: 60_000,
    });
    await app.loadWorkspace("/ws");

    // Open via Cmd/Ctrl+Shift+F
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "F", ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    expect(app.folderSearchDialog.isOpen()).toBe(true);
    expect(app.folderSearchDialog.getStatusText()).toBe("Type at least two characters");

    const input = document.querySelector<HTMLInputElement>('[data-testid="folder-search-input"]')!;
    // First query hangs in-flight
    setInputValue(input, "old");
    expect(app.folderSearchDialog.getStatusText()).toBe("Searching…");

    // Superseding query cancels first search and runs second search
    setInputValue(input, "café");
    expect(cancelSearch).toHaveBeenCalled();

    await vi.waitFor(() => {
      expect(app.folderSearchDialog.getMatches()).toHaveLength(1);
    });

    // Late resolution of first (stale) request must be ignored unconditionally
    resolveFirst({
      requestId: 1,
      query: "old",
      matches: [
        {
          relPath: "legacy/ai_tells.md",
          absPath: "/ws/legacy/ai_tells.md",
          lineNo: 1,
          byteOffset: 0,
          utf16Offset: 0,
          utf16End: 3,
          byteColumn: 0,
          preview: "stale hit",
          sourceLine: "stale hit",
        },
      ],
      cancelled: false,
      truncated: false,
    });
    await Promise.resolve();
    expect(app.folderSearchDialog.getMatches()).toHaveLength(1);
    expect(app.folderSearchDialog.getMatches()[0]?.relPath).toBe("drafts/a.md");

    // Highlight marks rendered on preview line via matchSegments
    const mark = document.querySelector('[data-testid="folder-search-list"] mark.gl-match-mark');
    expect(mark?.textContent?.toLowerCase()).toBe("café");

    // Selecting the match opens the file, selects exact UTF-16 range, seeds Find bar, closes dialog
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));

    await vi.waitFor(() => {
      expect(app.folderSearchDialog.isOpen()).toBe(false);
      expect(app.getActiveTab()?.path).toBe("/ws/drafts/a.md");
      expect(app.editor.isSearchOpen()).toBe(true);
    });

    const sel = app.editor.view.state.selection.main;
    expect(app.editor.view.state.sliceDoc(sel.from, sel.to)).toBe("Café");
    expect(invoker).toHaveBeenCalledWith(
      IPC_COMMANDS.searchWorkspace,
      expect.objectContaining({
        request: expect.objectContaining({ workspaceRoot: "/ws", query: "café" }),
      }),
    );

    app.destroy();
  });

  it("relocates moved folder matches with notice and reports missing matches cleanly", () => {
    const hit: FolderSearchMatch = {
      relPath: "drafts/a.md",
      absPath: "/ws/drafts/a.md",
      lineNo: 2,
      byteOffset: 11,
      utf16Offset: 10,
      utf16End: 14,
      byteColumn: 0,
      preview: "Café and café",
      sourceLine: "Café and café",
    };

    // Exact line unchanged -> sameLine === true (CodeMirror normalizes \r\n to \n, so offset is 9..13)
    const exact = locateFolderMatch("🚀 first\r\nCafé and café\r\n", "café", hit);
    expect(exact).toEqual({ from: 9, to: 13, sameLine: true });

    // Line shifted down after edits -> sameLine === false
    const moved = locateFolderMatch("inserted\n🚀 first\r\nCafé and café\r\n", "café", hit);
    expect(moved).not.toBeNull();
    expect(moved?.sameLine).toBe(false);

    // Match deleted from file -> null
    expect(locateFolderMatch("completely different text\n", "café", hit)).toBeNull();
  });

  it("ranks Quick Switcher files & sessions with fuzzyScore + matchSegments and opens selected target", async () => {
    const { ipc } = createWorkspaceMockIpc();
    const container = document.createElement("div");
    document.body.appendChild(container);
    const app = mountApp(container, { ipc, judgeDelayMs: 60_000 });
    await app.loadWorkspace("/ws");

    // Open Quick Switcher with Cmd/Ctrl+P
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "p", ctrlKey: true, bubbles: true }),
    );
    expect(app.quickSwitcherDialog.isOpen()).toBe(true);

    // Should include both files and the editing session
    const allItems = app.quickSwitcherDialog.getVisibleItems();
    expect(allItems.some((item) => item.target.kind === "session")).toBe(true);
    expect(allItems.some((item) => item.id === "seeds/update-your-story/answers.md")).toBe(true);

    // Fuzzy query favors basename ("answers.md") over path-only matches
    const input = document.querySelector<HTMLInputElement>('[data-testid="quick-switcher-input"]')!;
    setInputValue(input, "ans");
    const ranked = app.quickSwitcherDialog.getVisibleItems();
    expect(ranked[0]?.id).toBe("seeds/update-your-story/answers.md");
    expect(
      document.querySelectorAll('[data-testid="quick-switcher-list"] mark.gl-match-mark').length,
    ).toBeGreaterThan(0);

    // Selecting file opens it and closes Quick Switcher
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await vi.waitFor(() => {
      expect(app.quickSwitcherDialog.isOpen()).toBe(false);
      expect(app.getActiveTab()?.path).toBe("/ws/seeds/update-your-story/answers.md");
    });

    // Reopen Quick Switcher and open the editing session
    app.openQuickSwitcher();
    setInputValue(input, "session");
    const sessionItems = app.quickSwitcherDialog.getVisibleItems();
    expect(sessionItems[0]?.target.kind).toBe("session");
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));

    await vi.waitFor(() => {
      expect(app.getActiveTab()?.sessionId).toBe("2026-01-02-notes");
    });

    app.destroy();
  });

  it("enforces Command Palette contextual enabled guards, opens from Preview, and restores focus on Escape", async () => {
    const { ipc } = createWorkspaceMockIpc();
    const container = document.createElement("div");
    document.body.appendChild(container);
    const app = mountApp(container, { ipc, judgeDelayMs: 60_000 });

    // Without a voice project or active session, Finish Edit Session and Rules & Checks are disabled
    app.openCommandPalette();
    app.commandPaletteDialog.setQuery("fin edt sess");
    let visible = app.commandPaletteDialog.getVisibleCommands();
    expect(visible[0]?.name).toBe("Finish Edit Session");
    expect(visible[0]?.enabled).toBe(false);
    expect(app.commandPaletteDialog.getHighlightedId()).toBeNull();

    // Load workspace + open active session -> Finish & Rules & Checks become enabled
    app.commandPaletteDialog.close();
    await app.loadWorkspace("/ws");
    await app.openSession({
      voiceProject: "/ws/voice",
      sessionId: "2026-01-02-notes",
      afterPath: "/ws/voice/sessions/2026-01-02-notes/after.md",
      beforePath: "/ws/voice/sessions/2026-01-02-notes/before.md",
      title: "draft.md",
    });

    // Switch to Preview, then open Command Palette with Cmd/Ctrl+Shift+P
    app.setViewMode("preview");
    expect(app.getViewMode()).toBe("preview");

    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "P", ctrlKey: true, shiftKey: true, bubbles: true }),
    );
    expect(app.commandPaletteDialog.isOpen()).toBe(true);

    const input = document.querySelector<HTMLInputElement>(
      '[data-testid="command-palette-input"]',
    )!;
    expect(document.activeElement).toBe(input);

    setInputValue(input, "fin edt sess");
    visible = app.commandPaletteDialog.getVisibleCommands();
    expect(visible[0]?.name).toBe("Finish Edit Session");
    expect(visible[0]?.enabled).toBe(true);
    expect(app.commandPaletteDialog.getHighlightedId()).toBe("finish-session");

    // Escape closes palette and restores focus to Preview body
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(app.commandPaletteDialog.isOpen()).toBe(false);
    expect(document.activeElement).toBe(
      app.preview.element.querySelector(".gl-preview-article"),
    );

    // Executing Focus Mode and Font Size Up from palette mutates state
    app.openCommandPalette();
    setInputValue(input, "focus mode");
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(app.isFocusMode()).toBe(true);
    expect(app.isSidebarVisible()).toBe(false);
    expect(app.isInspectorVisible()).toBe(false);

    app.openCommandPalette();
    setInputValue(input, "font size up");
    const beforeSize = app.getEditorFontSize();
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(app.getEditorFontSize()).toBe(beforeSize + 1);

    // Opening a read-only file disables "Find and Replace" and "Save Now" in Command Palette
    await app.openFile("/ws/voice/voice-guide.md");
    app.openCommandPalette();
    setInputValue(input, "find and replace");
    visible = app.commandPaletteDialog.getVisibleCommands();
    expect(visible[0]?.id).toBe("find-replace");
    expect(visible[0]?.enabled).toBe(false);

    app.destroy();
  });
});
