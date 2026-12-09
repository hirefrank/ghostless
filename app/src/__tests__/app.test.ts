import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import { createIpcClient, IPC_COMMANDS } from "../ipc.ts";
import { verifyTabInvariants } from "../tabs-state.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Ghostless Studio app frame", () => {
  it("mounts sidebar, tab strip, toolbar, Markdown editor, and status bar", () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const app = mountApp(root);

    expect(root.querySelector('[data-testid="app-shell"]')).not.toBeNull();
    expect(root.querySelector('[data-testid="sidebar"]')).not.toBeNull();
    expect(root.querySelector("ui-scroll-area")).not.toBeNull();
    expect(root.querySelector("ui-tree")).not.toBeNull();
    expect(root.querySelector("ui-toolbar")).not.toBeNull();
    expect(root.querySelector("ui-tabs")).not.toBeNull();
    expect(root.querySelector('[data-testid="editor-pane"] .cm-editor')).not.toBeNull();
    expect(root.querySelector('[data-testid="status-bar"]')).not.toBeNull();

    expect(app.getActiveTabId()).toBe("draft.md");
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "drafts/draft.md · Write",
    );

    app.selectTab("voice-guide.md");
    expect(app.getActiveTabId()).toBe("voice-guide.md");
    expect(app.editor.view.state.readOnly).toBe(true);
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "voice/voice-guide.md · Read-only",
    );

    app.setSidebarVisible(false);
    expect(app.isSidebarVisible()).toBe(false);
    expect(root.querySelector<HTMLElement>('[data-testid="sidebar"]')?.hidden).toBe(true);

    app.destroy();
    expect(root.querySelector('[data-testid="app-shell"]')).toBeNull();
  });

  it("pings core via the injected IPC client from the toolbar", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const invoker = vi.fn(async () => ({ version: "0.1.0" }));
    const app = mountApp(root, { ipc: createIpcClient(invoker) });

    const pingBtn = root.querySelector<HTMLButtonElement>('[data-toolbar-item="ping"]');
    expect(pingBtn).not.toBeNull();
    pingBtn?.click();

    await vi.waitFor(() => {
      expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
        "Core v0.1.0",
      );
    });
    expect(invoker).toHaveBeenCalledWith("ping");

    app.destroy();
  });

  it("loads workspace tree + sessions via IPC, opens files, and saves with SHA-256 conflict handling", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    let saveShouldConflict = false;
    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case IPC_COMMANDS.resolveProject:
          return {
            project: "/writing/voice",
            source: "--project",
            name: "Essay Voice",
          };
        case IPC_COMMANDS.scanWorkspace:
          return {
            root: "/writing",
            voiceProject: "/writing/voice",
            defaultExpanded: ["drafts"],
            nodes: [
              {
                name: "drafts",
                relPath: "drafts",
                absPath: "/writing/drafts",
                dir: true,
                readOnly: false,
                children: [
                  {
                    name: "essay.md",
                    relPath: "drafts/essay.md",
                    absPath: "/writing/drafts/essay.md",
                    dir: false,
                    kind: "writing",
                    readOnly: false,
                    children: [],
                  },
                ],
              },
            ],
          };
        case IPC_COMMANDS.sessionsList:
          return [
            {
              id: "2026-12-09-essay",
              status: "editing",
              path: "sessions/2026-12-09-essay",
              afterPath: "/writing/voice/sessions/2026-12-09-essay/after.md",
              beforePath: "/writing/voice/sessions/2026-12-09-essay/before.md",
              sourceDraftName: "essay.md",
              section: "essays",
              origin: "writer-first",
            },
          ];
        case IPC_COMMANDS.openFile: {
          const path = String(args?.["path"] ?? "");
          if (path.endsWith("voice-guide.md")) {
            return {
              path: "/writing/voice/voice-guide.md",
              relPath: "voice/voice-guide.md",
              name: "voice-guide.md",
              content: "# Voice Guide\n",
              sha256: "sha-guide",
              readOnly: true,
              kind: "readOnlyImmutable",
            };
          }
          if (path.endsWith("after.md")) {
            return {
              path: "/writing/voice/sessions/2026-12-09-essay/after.md",
              name: "after.md",
              content: "Session draft body.\n",
              sha256: "sha-session",
              readOnly: false,
              kind: "writing",
            };
          }
          return {
            path: "/writing/drafts/essay.md",
            relPath: "drafts/essay.md",
            name: "essay.md",
            content: "Initial essay.\n",
            sha256: "sha-initial",
            readOnly: false,
            kind: "writing",
          };
        }
        case IPC_COMMANDS.saveFile: {
          if (saveShouldConflict && !args?.["force"]) {
            throw {
              code: "conflict",
              message: "File changed on disk",
              expectedSha256: args?.["expectedSha256"],
              actualSha256: "sha-external",
            };
          }
          return {
            path: String(args?.["path"]),
            sha256: "sha-saved",
            bytesWritten: String(args?.["content"] ?? "").length,
          };
        }
        default:
          return {};
      }
    });

    const app = mountApp(root, { ipc: createIpcClient(invoker) });
    await app.loadWorkspace("/writing");

    expect(invoker).toHaveBeenCalledWith("resolve_project", { path: "/writing" });
    expect(invoker).toHaveBeenCalledWith("scan_workspace", {
      root: "/writing",
      voiceProject: "/writing/voice",
    });
    expect(invoker).toHaveBeenCalledWith("sessions_list", {
      project: "/writing/voice",
    });

    // Sidebar tree contains workspace file, session, and voice guide inside ScrollArea.
    expect(root.querySelector('[data-testid="sidebar-header"]')?.textContent).toBe(
      "writing · Essay Voice",
    );
    expect(
      root.querySelector('ui-tree-item[value="file:/writing/drafts/essay.md"]'),
    ).not.toBeNull();
    expect(
      root.querySelector('ui-tree-item[value="session:/writing/voice::2026-12-09-essay"]'),
    ).not.toBeNull();
    expect(
      root.querySelector('ui-tree-item[value="file:/writing/voice/voice-guide.md"]'),
    ).not.toBeNull();

    // Open file via IPC and edit it.
    const opened = await app.openFile("/writing/drafts/essay.md");
    expect(opened?.action).toBe("opened");
    expect(app.editor.getValue()).toBe("Initial essay.\n");
    expect(app.getActiveTab()?.diskSha256).toBe("sha-initial");

    // Simulate user editing through CodeMirror dispatch.
    app.editor.view.dispatch({
      changes: { from: 0, to: app.editor.getValue().length, insert: "Revised essay.\n" },
    });
    expect(app.getActiveTab()?.dirty).toBe(true);
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "drafts/essay.md · Modified",
    );

    // Save fails on SHA-256 conflict: dirty buffer is preserved and error is visible.
    saveShouldConflict = true;
    const failedSave = await app.saveActiveTab();
    expect(failedSave).toBe(false);
    expect(app.getActiveTab()?.dirty).toBe(true);
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toContain(
      "Conflict: essay.md changed on disk",
    );

    // Retry with force: true succeeds and clears dirty flag.
    const forcedSave = await app.saveActiveTab({ force: true });
    expect(forcedSave).toBe(true);
    expect(app.getActiveTab()?.dirty).toBe(false);
    expect(app.getActiveTab()?.diskSha256).toBe("sha-saved");
    expect(invoker).toHaveBeenLastCalledWith("save_file", {
      path: "/writing/drafts/essay.md",
      content: "Revised essay.\n",
      expectedSha256: "sha-initial",
      workspaceRoot: "/writing",
      force: true,
    });
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Saved essay.md",
    );

    // Opening a session linked to the already-open essay.md stays session-local.
    const sessionOutcome = await app.openSession({
      voiceProject: "/writing/voice",
      sessionId: "2026-12-09-essay",
      afterPath: "/writing/voice/sessions/2026-12-09-essay/after.md",
      title: "essay.md",
      readOnly: false,
      mirrorPath: "/writing/drafts/essay.md",
    });
    expect(sessionOutcome?.action).toBe("opened");
    expect(sessionOutcome?.tab.mirrorPath).toBeNull();
    expect(sessionOutcome?.tab.sessionLocalOnly).toBe(true);
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toContain(
      "session copy",
    );

    // Reopening the same (voiceProject, sessionId) focuses the existing tab without re-fetching.
    const openCallsBefore = invoker.mock.calls.filter(
      ([c]) => c === IPC_COMMANDS.openFile,
    ).length;
    const focused = await app.openSession({
      voiceProject: "/writing/voice",
      sessionId: "2026-12-09-essay",
      afterPath: "/writing/voice/sessions/2026-12-09-essay/after.md",
    });
    expect(focused?.action).toBe("focused");
    expect(focused?.tab.id).toBe(sessionOutcome?.tab.id);
    expect(
      invoker.mock.calls.filter(([c]) => c === IPC_COMMANDS.openFile).length,
    ).toBe(openCallsBefore);

    // Opening read-only voice-guide.md blocks saveFile in state and UI.
    await app.openFile("/writing/voice/voice-guide.md");
    expect(app.getActiveTab()?.readOnly).toBe(true);
    const saveCallsBefore = invoker.mock.calls.filter(
      ([c]) => c === IPC_COMMANDS.saveFile,
    ).length;
    expect(await app.saveActiveTab()).toBe(false);
    expect(
      invoker.mock.calls.filter(([c]) => c === IPC_COMMANDS.saveFile).length,
    ).toBe(saveCallsBefore);
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Read-only file cannot be saved",
    );

    expect(verifyTabInvariants(app.getTabs())).toEqual([]);
    app.destroy();
  });

  it("opens files from sidebar tree selection, switches/closes tabs, and saves via Ctrl+S", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case IPC_COMMANDS.resolveProject:
          return { project: null, source: null };
        case IPC_COMMANDS.scanWorkspace:
          return {
            root: "/notes",
            voiceProject: null,
            defaultExpanded: [],
            nodes: [
              {
                name: "intro.md",
                relPath: "intro.md",
                absPath: "/notes/intro.md",
                dir: false,
                kind: "writing",
                readOnly: false,
                children: [],
              },
            ],
          };
        case IPC_COMMANDS.openFile:
          return {
            path: "/notes/intro.md",
            relPath: "intro.md",
            name: "intro.md",
            content: "Hello\n",
            sha256: "sha-hello",
            readOnly: false,
            kind: "writing",
          };
        case IPC_COMMANDS.saveFile:
          return {
            path: String(args?.["path"]),
            sha256: "sha-hello-2",
            bytesWritten: String(args?.["content"] ?? "").length,
          };
        default:
          return {};
      }
    });

    const app = mountApp(root, { ipc: createIpcClient(invoker) });
    await app.loadWorkspace("/notes");

    // Dispatch UI SDK tree selection event for the scanned file.
    const treeEl = root.querySelector("ui-tree");
    expect(treeEl).not.toBeNull();
    treeEl?.dispatchEvent(
      new CustomEvent("valuechange", {
        detail: { value: "file:/notes/intro.md" },
      }),
    );

    await vi.waitFor(() => {
      expect(app.getActiveTab()?.path).toBe("/notes/intro.md");
    });

    // Edit content and save via Ctrl+S keyboard shortcut.
    app.editor.view.dispatch({
      changes: { from: 0, to: app.editor.getValue().length, insert: "Hello world\n" },
    });
    expect(app.getActiveTab()?.dirty).toBe(true);

    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "s", ctrlKey: true, bubbles: true }),
    );

    await vi.waitFor(() => {
      expect(app.getActiveTab()?.dirty).toBe(false);
    });
    expect(invoker).toHaveBeenCalledWith("save_file", {
      path: "/notes/intro.md",
      content: "Hello world\n",
      expectedSha256: "sha-hello",
      workspaceRoot: "/notes",
    });

    // Closing the clean tab removes it and activates a remaining tab.
    const tabId = app.getActiveTabId();
    expect(tabId).not.toBeNull();
    expect(app.closeTab(tabId!)).toBe(true);
    expect(app.getTabs().some((t) => t.id === tabId)).toBe(false);

    app.destroy();
  });

  it("toggles Markdown Preview via toolbar button and Cmd/Ctrl+Shift+V and syncs across tabs", () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const app = mountApp(root, {
      initialTabs: [
        {
          id: "essay.md",
          title: "essay.md",
          path: "drafts/essay.md",
          content: "---\nstage: draft\n---\n# Essay Title\n\nBody text.",
        },
        {
          id: "guide.md",
          title: "guide.md",
          path: "voice/voice-guide.md",
          readOnly: true,
          content: "# Voice Guide\n\nRead-only notes.",
        },
      ],
    });

    const editorPane = root.querySelector<HTMLElement>('[data-testid="editor-pane"]');
    const previewPane = root.querySelector<HTMLElement>('[data-testid="preview-pane"]');
    const previewBtn = root.querySelector<HTMLButtonElement>(
      '[data-toolbar-item="toggle-preview"]',
    );

    expect(app.getViewMode()).toBe("write");
    expect(editorPane?.hidden).toBe(false);
    expect(previewPane?.hidden).toBe(true);

    // Toggle to Preview via toolbar button.
    previewBtn?.click();
    expect(app.getViewMode()).toBe("preview");
    expect(editorPane?.hidden).toBe(true);
    expect(previewPane?.hidden).toBe(false);
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "drafts/essay.md · Preview",
    );
    expect(previewPane?.querySelector("h1")?.textContent).toBe("Essay Title");
    expect(previewPane?.querySelector(".gl-preview-pill")?.textContent).toBe(
      "stage: draft",
    );

    // Switching tabs while in Preview updates rendered preview content.
    app.selectTab("guide.md");
    expect(previewPane?.querySelector("h1")?.textContent).toBe("Voice Guide");
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "voice/voice-guide.md · Preview",
    );

    // Toggle back to Write via Ctrl+Shift+V.
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "V",
        ctrlKey: true,
        shiftKey: true,
        bubbles: true,
      }),
    );
    expect(app.getViewMode()).toBe("write");
    expect(editorPane?.hidden).toBe(false);
    expect(previewPane?.hidden).toBe(true);
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "voice/voice-guide.md · Read-only",
    );

    app.destroy();
  });
});
