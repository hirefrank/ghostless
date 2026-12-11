import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import {
  createIpcClient,
  IPC_COMMANDS,
  STUDIO_EVENTS,
  type FlushReason,
  type FlushReport,
  type RecoveryEntry,
  type StudioEvent,
} from "../ipc.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

function createEventBus() {
  const listeners = new Map<string, Set<(payload: unknown) => void>>();
  const subscribe = vi.fn(
    async (eventName: string, handler: (payload: unknown) => void) => {
      let set = listeners.get(eventName);
      if (!set) {
        set = new Set();
        listeners.set(eventName, set);
      }
      set.add(handler);
      return () => {
        set?.delete(handler);
      };
    },
  );
  const emit = (eventName: string, payload: unknown) => {
    for (const handler of listeners.get(eventName) ?? []) {
      handler(payload);
    }
  };
  return { subscribe, emit };
}

describe("Autosave, watcher, recovery, and External Conflict UI SDK Dialog wiring", () => {
  it("wires registerDocument, recovery restore, documentChanged, focus-loss/close flush, and Saved events", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const bus = createEventBus();
    let recoveryCopy: RecoveryEntry | null = {
      path: "/writing/drafts/essay.md",
      recoveryPath: "/home/.ghostless/recovery/abc.md",
      isSession: false,
      content: "Recovered unsaved draft.\n",
      sha256: "sha-recovered",
    };

    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case IPC_COMMANDS.resolveProject:
          return { project: "/writing/voice", source: "--project", name: "Voice" };
        case IPC_COMMANDS.scanWorkspace:
          return {
            root: "/writing",
            voiceProject: "/writing/voice",
            defaultExpanded: [],
            nodes: [],
          };
        case IPC_COMMANDS.sessionsList:
          return [];
        case IPC_COMMANDS.startWatching:
          return 1;
        case IPC_COMMANDS.openFile:
          return {
            path: "/writing/drafts/essay.md",
            relPath: "drafts/essay.md",
            name: "essay.md",
            content: "Original disk draft.\n",
            sha256: "sha-original",
            readOnly: false,
            kind: "writing",
          };
        case IPC_COMMANDS.checkRecovery:
          return recoveryCopy;
        case IPC_COMMANDS.documentChanged:
          return {
            docId: String(args?.["docId"]),
            accepted: true,
            generation: 1,
            dirty: true,
            autosaveDelayMs: 1500,
          };
        case IPC_COMMANDS.flushAutosave:
          return {
            reason: (args?.["reason"] as FlushReason | undefined) ?? "manual",
            savedDocIds: ["file:/writing/drafts/essay.md"],
            recoveryDocIds: [],
            failedDocIds: [],
            blockedClose: false,
            events: [],
          } satisfies FlushReport;
        default:
          return {};
      }
    });

    const app = mountApp(root, { ipc: createIpcClient(invoker, bus.subscribe) });
    await app.loadWorkspace("/writing");
    expect(invoker).toHaveBeenCalledWith("start_watching", {
      workspaceRoot: "/writing",
      voiceProject: "/writing/voice",
    });

    // Opening file registers it in Rust and applies the crash-recovery copy.
    await app.openFile("/writing/drafts/essay.md");
    expect(invoker).toHaveBeenCalledWith("register_document", {
      registration: expect.objectContaining({
        docId: "file:/writing/drafts/essay.md",
        path: "/writing/drafts/essay.md",
        sha256: "sha-original",
      }),
    });
    expect(app.editor.getValue()).toBe("Recovered unsaved draft.\n");
    expect(app.getActiveTab()?.dirty).toBe(true);
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Recovered unsaved copy for essay.md",
    );

    // Editing through CodeMirror forwards document_changed to Rust autosave.
    recoveryCopy = null;
    app.editor.view.dispatch({
      changes: {
        from: 0,
        to: app.editor.getValue().length,
        insert: "Fresh edit for autosave.\n",
      },
    });
    expect(invoker).toHaveBeenCalledWith("document_changed", {
      docId: "file:/writing/drafts/essay.md",
      content: "Fresh edit for autosave.\n",
    });

    // Window blur triggers focusLoss flush.
    window.dispatchEvent(new Event("blur"));
    expect(invoker).toHaveBeenCalledWith("flush_autosave", { reason: "focusLoss" });

    // beforeunload triggers closeRequested flush.
    window.dispatchEvent(new Event("beforeunload"));
    expect(invoker).toHaveBeenCalledWith("flush_autosave", {
      reason: "closeRequested",
    });

    // Incoming Saved event from Rust clears dirty state and updates status bar.
    bus.emit(STUDIO_EVENTS.event, {
      kind: "saved",
      docId: "file:/writing/drafts/essay.md",
      path: "/writing/drafts/essay.md",
      generation: 1,
      sha256: "sha-autosaved",
      bytesWritten: 25,
      mirrored: false,
    } satisfies StudioEvent);
    expect(app.getActiveTab()?.dirty).toBe(false);
    expect(app.getActiveTab()?.diskSha256).toBe("sha-autosaved");
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Saved essay.md",
    );

    // Close-blocked event from Rust WindowEvent::CloseRequested surfaces visibly.
    bus.emit(STUDIO_EVENTS.closeBlocked, {
      reason: "closeRequested",
      savedDocIds: [],
      recoveryDocIds: ["file:/writing/drafts/essay.md"],
      failedDocIds: ["file:/writing/drafts/essay.md"],
      blockedClose: true,
      events: [],
    } satisfies FlushReport);
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toContain(
      "Could not close",
    );

    // The blocked close must offer an escape hatch: the toast action closes the
    // window after Rust has written quit-recovery copies.
    await vi.waitFor(() => {
      expect(
        root.querySelector<HTMLButtonElement>(
          '[data-testid="toast-region"] ui-toast-action button',
        )?.textContent,
      ).toBe("Quit anyway");
    });
    root
      .querySelector<HTMLButtonElement>('[data-testid="toast-region"] ui-toast-action button')
      ?.click();
    await vi.waitFor(() => {
      expect(invoker).toHaveBeenCalledWith(IPC_COMMANDS.closeWindow);
    });

    app.destroy();
    expect(invoker).toHaveBeenCalledWith("stop_watching");
  });

  it("opens UI SDK External Conflict Dialog and handles Compare, Keep Mine, Reload from Disk, CleanReload, and Escape focus restore", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const bus = createEventBus();
    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case IPC_COMMANDS.openFile:
          return {
            path: "/writing/drafts/essay.md",
            relPath: "drafts/essay.md",
            name: "essay.md",
            content: "Baseline.\n",
            sha256: "sha-base",
            readOnly: false,
            kind: "writing",
          };
        case IPC_COMMANDS.checkRecovery:
          return null;
        case IPC_COMMANDS.resolveExternalConflict: {
          const resolution = String(args?.["resolution"]);
          if (resolution === "compare") {
            return {
              docId: "file:/writing/drafts/essay.md",
              resolution: "compare",
              content: "My unsaved edits.\n",
              sha256: "sha-base",
              localContent: "My unsaved edits.\n",
              diskContent: "External CLI revision.\n",
              dirty: true,
              saved: false,
            };
          }
          if (resolution === "keepMine") {
            return {
              docId: "file:/writing/drafts/essay.md",
              resolution: "keepMine",
              content: "My unsaved edits.\n",
              sha256: "sha-kept",
              dirty: false,
              saved: true,
            };
          }
          return {
            docId: "file:/writing/drafts/essay.md",
            resolution: "reloadFromDisk",
            content: "Second external disk version.\n",
            sha256: "sha-disk-2",
            dirty: false,
            saved: false,
          };
        }
        default:
          return {};
      }
    });

    const app = mountApp(root, { ipc: createIpcClient(invoker, bus.subscribe) });
    await app.openFile("/writing/drafts/essay.md");

    // 1. Clean external reload updates editor without opening conflict dialog.
    bus.emit(STUDIO_EVENTS.event, {
      kind: "cleanReload",
      docId: "file:/writing/drafts/essay.md",
      path: "/writing/drafts/essay.md",
      content: "Cleanly updated on disk.\n",
      sha256: "sha-clean",
      previousContent: "Baseline.\n",
    } satisfies StudioEvent);
    expect(app.editor.getValue()).toBe("Cleanly updated on disk.\n");
    expect(app.getActiveTab()?.dirty).toBe(false);
    expect(app.conflictDialog.isOpen()).toBe(false);
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "essay.md updated on disk",
    );

    // 2. Make local edits, then receive ExternalConflict event -> UI SDK Dialog opens.
    app.editor.view.dispatch({
      changes: {
        from: 0,
        to: app.editor.getValue().length,
        insert: "My unsaved edits.\n",
      },
    });
    expect(app.getActiveTab()?.dirty).toBe(true);

    bus.emit(STUDIO_EVENTS.event, {
      kind: "externalConflict",
      conflict: {
        docId: "file:/writing/drafts/essay.md",
        path: "/writing/drafts/essay.md",
        title: "essay.md",
        localContent: "My unsaved edits.\n",
        diskContent: "External CLI revision.\n",
        expectedSha256: "sha-clean",
        diskSha256: "sha-ext-1",
      },
    } satisfies StudioEvent);

    expect(app.conflictDialog.isOpen()).toBe(true);
    const dialogEl = root.querySelector("ui-dialog");
    expect(dialogEl).not.toBeNull();
    expect(
      document.querySelector('[data-testid="external-conflict-dialog"]')?.textContent,
    ).toContain("essay.md was modified on disk while you have unsaved changes.");

    // 3. Compare reveals side-by-side local vs disk versions while keeping dialog open.
    const compareBtn = document.querySelector<HTMLButtonElement>(
      '[data-testid="conflict-compare"]',
    );
    expect(compareBtn).not.toBeNull();
    compareBtn?.click();

    await vi.waitFor(() => {
      expect(app.conflictDialog.isCompareVisible()).toBe(true);
    });
    expect(invoker).toHaveBeenCalledWith("resolve_external_conflict", {
      docId: "file:/writing/drafts/essay.md",
      resolution: "compare",
    });
    expect(
      document.querySelector('[data-testid="conflict-local-content"]')?.textContent,
    ).toBe("My unsaved edits.\n");
    expect(
      document.querySelector('[data-testid="conflict-disk-content"]')?.textContent,
    ).toBe("External CLI revision.\n");

    // 4. Keep Mine invokes resolve_external_conflict("keepMine"), saves, closes dialog.
    const keepBtn = document.querySelector<HTMLButtonElement>(
      '[data-testid="conflict-keep-mine"]',
    );
    keepBtn?.click();

    await vi.waitFor(() => {
      expect(app.conflictDialog.isOpen()).toBe(false);
    });
    expect(invoker).toHaveBeenCalledWith("resolve_external_conflict", {
      docId: "file:/writing/drafts/essay.md",
      resolution: "keepMine",
    });
    expect(app.getActiveTab()?.dirty).toBe(false);
    expect(app.getActiveTab()?.diskSha256).toBe("sha-kept");
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Saved essay.md",
    );

    // 5. Second conflict -> Reload from Disk replaces buffer and clears dirty state.
    app.editor.view.dispatch({
      changes: {
        from: 0,
        to: app.editor.getValue().length,
        insert: "Discardable local edit.\n",
      },
    });
    bus.emit(STUDIO_EVENTS.event, {
      kind: "externalConflict",
      conflict: {
        docId: "file:/writing/drafts/essay.md",
        path: "/writing/drafts/essay.md",
        title: "essay.md",
        localContent: "Discardable local edit.\n",
        diskContent: "Second external disk version.\n",
        expectedSha256: "sha-kept",
        diskSha256: "sha-disk-2",
      },
    } satisfies StudioEvent);
    expect(app.conflictDialog.isOpen()).toBe(true);

    const reloadBtn = document.querySelector<HTMLButtonElement>(
      '[data-testid="conflict-reload-disk"]',
    );
    reloadBtn?.click();

    await vi.waitFor(() => {
      expect(app.conflictDialog.isOpen()).toBe(false);
    });
    expect(invoker).toHaveBeenCalledWith("resolve_external_conflict", {
      docId: "file:/writing/drafts/essay.md",
      resolution: "reloadFromDisk",
    });
    expect(app.editor.getValue()).toBe("Second external disk version.\n");
    expect(app.getActiveTab()?.dirty).toBe(false);
    expect(app.getActiveTab()?.diskSha256).toBe("sha-disk-2");
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Reloaded essay.md from disk",
    );

    // 6. Escape dismissal preserves edits and routes focus back to active document pane.
    const focusSpy = vi.spyOn(app.editor, "focus");
    bus.emit(STUDIO_EVENTS.event, {
      kind: "externalConflict",
      conflict: {
        docId: "file:/writing/drafts/essay.md",
        path: "/writing/drafts/essay.md",
        title: "essay.md",
        localContent: "Second external disk version.\n",
        diskContent: "Third external disk version.\n",
        expectedSha256: "sha-disk-2",
        diskSha256: "sha-disk-3",
      },
    } satisfies StudioEvent);
    expect(app.conflictDialog.isOpen()).toBe(true);
    app.conflictDialog.dialog.content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    expect(app.conflictDialog.isOpen()).toBe(false);
    expect(focusSpy).toHaveBeenCalled();

    app.destroy();
  });
});
