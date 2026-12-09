import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import { createIpcClient, IPC_COMMANDS } from "../ipc.ts";
import {
  clampFontSize,
  DEFAULT_FONT_SIZE,
  DEFAULT_UI_PREFS,
  measureMaxWidthPx,
  type EditorStateStore,
  type UiPrefsPatch,
} from "../prefs.ts";

afterEach(() => {
  document.body.innerHTML = "";
  delete document.documentElement.dataset["theme"];
  delete document.documentElement.dataset["font"];
  delete document.documentElement.dataset["measure"];
  document.documentElement.style.removeProperty("--gl-font-size-editor");
  document.documentElement.style.removeProperty("--gl-editor-measure");
});

function createPrefsMockIpc(initialState?: Partial<EditorStateStore>) {
  let state: EditorStateStore = {
    recent_workspaces: [],
    last_workspace: null,
    last_open_files: {},
    session_links: {},
    ui: { ...DEFAULT_UI_PREFS },
    ...initialState,
    ...(initialState?.ui ? { ui: { ...DEFAULT_UI_PREFS, ...initialState.ui } } : {}),
  };

  const patches: UiPrefsPatch[] = [];
  const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
    switch (cmd) {
      case IPC_COMMANDS.loadEditorState:
        return state;
      case IPC_COMMANDS.updateUiPrefs: {
        const patch = (args?.["patch"] ?? {}) as UiPrefsPatch;
        patches.push(patch);
        state = {
          ...state,
          ui: {
            ...state.ui,
            ...patch,
          },
        };
        return state;
      }
      case IPC_COMMANDS.recordWorkspace: {
        const path = String(args?.["path"] ?? "");
        state = {
          ...state,
          last_workspace: path,
          recent_workspaces: [
            path,
            ...state.recent_workspaces.filter((entry) => entry !== path),
          ].slice(0, 10),
        };
        return state;
      }
      case IPC_COMMANDS.getLaunchOptions:
        return { project: null, target: { kind: "default" } };
      case IPC_COMMANDS.resolveProject:
        return { project: null, source: null };
      case IPC_COMMANDS.scanWorkspace:
        return {
          root: String(args?.["root"] ?? "/writing"),
          voiceProject: null,
          defaultExpanded: [],
          nodes: [
            {
              name: "essay.md",
              relPath: "essay.md",
              absPath: `${String(args?.["root"] ?? "/writing")}/essay.md`,
              dir: false,
              kind: "writing",
              readOnly: false,
            },
          ],
        };
      case IPC_COMMANDS.setAutosaveEnabled:
        return Boolean(args?.["enabled"]);
      case IPC_COMMANDS.startWatching:
        return 1;
      case IPC_COMMANDS.stopWatching:
        return null;
      default:
        return {};
    }
  });

  return {
    ipc: createIpcClient(invoker, async () => () => {}),
    invoker,
    patches,
    getState: () => state,
  };
}

describe("Themes, fonts, measure CSS tokens, persistence, and Focus Mode", () => {
  it("clamps font sizes and maps measure presets identically to editor/src/theme.rs", () => {
    expect(DEFAULT_FONT_SIZE).toBe(16.5);
    expect(clampFontSize(4)).toBe(13);
    expect(clampFontSize(99)).toBe(24);
    expect(clampFontSize(Number.NaN)).toBe(16.5);
    expect(clampFontSize(17.5)).toBe(17.5);

    expect(measureMaxWidthPx("narrow")).toBe(620);
    expect(measureMaxWidthPx("medium")).toBe(720);
    expect(measureMaxWidthPx("wide")).toBe(860);
    expect(measureMaxWidthPx("full")).toBeNull();
  });

  it("applies theme, font, font size, measure, and spellcheck as CSS tokens and persists Rune-compatible keys", async () => {
    const mock = createPrefsMockIpc();
    const container = document.createElement("div");
    document.body.appendChild(container);
    const app = mountApp(container, { ipc: mock.ipc });

    // Initial defaults
    expect(app.root.dataset["theme"]).toBe("system");
    expect(app.root.dataset["font"]).toBe("sans");
    expect(app.root.dataset["measure"]).toBe("medium");
    expect(app.root.style.getPropertyValue("--gl-font-size-editor")).toBe("16.5px");
    expect(app.root.style.getPropertyValue("--gl-editor-measure")).toBe("720px");
    expect(document.documentElement.dataset["theme"]).toBe("system");

    // Open View Settings via Aa toolbar button
    const aaBtn = container.querySelector<HTMLButtonElement>('[data-toolbar-item="view-settings"]');
    expect(aaBtn).not.toBeNull();
    aaBtn?.click();
    expect(app.viewSettingsDialog.isOpen()).toBe(true);

    // Switch theme to Paper
    document.querySelector<HTMLElement>('[data-testid="pref-theme-paper"]')!.click();
    expect(app.root.dataset["theme"]).toBe("paper");
    expect(document.documentElement.dataset["theme"]).toBe("paper");

    // Switch font to Serif
    document.querySelector<HTMLElement>('[data-testid="pref-font-serif"]')!.click();
    expect(app.root.dataset["font"]).toBe("serif");
    expect(document.documentElement.dataset["font"]).toBe("serif");

    // Switch measure to Wide, then Full
    document.querySelector<HTMLElement>('[data-testid="pref-measure-wide"]')!.click();
    expect(app.root.dataset["measure"]).toBe("wide");
    expect(app.root.style.getPropertyValue("--gl-editor-measure")).toBe("860px");

    document.querySelector<HTMLElement>('[data-testid="pref-measure-full"]')!.click();
    expect(app.root.dataset["measure"]).toBe("full");
    expect(app.root.style.getPropertyValue("--gl-editor-measure")).toBe("none");

    // Font size controls (+, -, Reset) and clamping
    document.querySelector<HTMLButtonElement>('[data-testid="pref-font-size-up"]')!.click();
    expect(app.getEditorFontSize()).toBe(17.5);
    expect(app.root.style.getPropertyValue("--gl-font-size-editor")).toBe("17.5px");
    expect(
      document.querySelector('[data-testid="pref-font-size-value"]')?.textContent,
    ).toBe("17.5 px");

    app.adjustEditorFontSize(50);
    expect(app.getEditorFontSize()).toBe(24);
    app.adjustEditorFontSize(-50);
    expect(app.getEditorFontSize()).toBe(13);

    document.querySelector<HTMLButtonElement>('[data-testid="pref-font-size-reset"]')!.click();
    expect(app.getEditorFontSize()).toBe(16.5);

    // Spellcheck toggle updates CodeMirror content attribute
    const spellToggle = document.querySelector<HTMLInputElement>(
      '[data-testid="pref-spellcheck-toggle"]',
    )!;
    expect(
      app.editor.view.contentDOM.getAttribute("spellcheck"),
    ).toBe("false");
    spellToggle.checked = true;
    spellToggle.dispatchEvent(new Event("change", { bubbles: true }));
    expect(
      app.editor.view.contentDOM.getAttribute("spellcheck"),
    ).toBe("true");

    // Auto-save toggle updates both AutosaveManager and persisted prefs
    const autosaveToggle = document.querySelector<HTMLInputElement>(
      '[data-testid="pref-autosave-toggle"]',
    )!;
    autosaveToggle.checked = false;
    autosaveToggle.dispatchEvent(new Event("change", { bubbles: true }));
    await vi.waitFor(() => {
      expect(mock.getState().ui.autosave_workspace_files).toBe(false);
    });

    // Dismissing View Settings via Done restores focus to the active editor
    document.querySelector<HTMLButtonElement>('[data-testid="view-settings-done"]')!.click();
    expect(app.viewSettingsDialog.isOpen()).toBe(false);
    expect(app.editor.view.hasFocus).toBe(true);

    // Persisted store matches Rune snake_case keys verbatim
    expect(mock.getState().ui).toMatchObject({
      theme: "paper",
      font_family: "serif",
      font_size: 16.5,
      measure: "full",
      spellcheck: true,
      autosave_workspace_files: false,
    });

    app.destroy();
    // Cleanup removes document-level attributes
    expect(document.documentElement.dataset["theme"]).toBeUndefined();
  });

  it("switches themes, fonts, and column widths via Command Palette", () => {
    const mock = createPrefsMockIpc();
    const container = document.createElement("div");
    document.body.appendChild(container);
    const app = mountApp(container, { ipc: mock.ipc });

    const runPalette = (query: string) => {
      app.openCommandPalette();
      const input = document.querySelector<HTMLInputElement>(
        '[data-testid="command-palette-input"]',
      )!;
      input.value = query;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    };

    runPalette("switch theme to dark");
    expect(app.getUiPrefs().theme).toBe("dark");
    expect(app.root.dataset["theme"]).toBe("dark");

    runPalette("switch font to mono");
    expect(app.getUiPrefs().font_family).toBe("mono");
    expect(app.root.dataset["font"]).toBe("mono");

    runPalette("column width: narrow");
    expect(app.getUiPrefs().measure).toBe("narrow");
    expect(app.root.style.getPropertyValue("--gl-editor-measure")).toBe("620px");

    runPalette("open view settings");
    expect(app.viewSettingsDialog.isOpen()).toBe(true);

    app.destroy();
  });

  it("hydrates persisted Rune editor-state.json prefs and restores last_workspace on bootstrap", async () => {
    const mock = createPrefsMockIpc({
      last_workspace: "/saved-writing",
      recent_workspaces: ["/saved-writing"],
      ui: {
        sidebar_open: false,
        sidebar_width: 270,
        inspector_open: false,
        inspector_width: 320,
        autosave_workspace_files: false,
        theme: "paper",
        font_family: "serif",
        font_size: 19,
        measure: "wide",
        show_all_files: true,
        voice_lens: false,
        spellcheck: true,
      },
    });

    const container = document.createElement("div");
    document.body.appendChild(container);
    const app = mountApp(container, { ipc: mock.ipc });

    await app.bootstrapFromLaunch();

    expect(app.root.dataset["theme"]).toBe("paper");
    expect(app.root.dataset["font"]).toBe("serif");
    expect(app.root.dataset["measure"]).toBe("wide");
    expect(app.root.style.getPropertyValue("--gl-font-size-editor")).toBe("19px");
    expect(app.root.style.getPropertyValue("--gl-editor-measure")).toBe("860px");
    expect(app.isSidebarVisible()).toBe(false);
    expect(app.isInspectorVisible()).toBe(false);
    expect(app.isVoiceLensEnabled()).toBe(false);
    expect(app.editor.view.contentDOM.getAttribute("spellcheck")).toBe("true");

    // Restores last_workspace on default launch with persisted show_all_files=true
    expect(mock.invoker).toHaveBeenCalledWith("scan_workspace", {
      root: "/saved-writing",
      showAllFiles: true,
    });
    expect(mock.invoker).toHaveBeenCalledWith("set_autosave_enabled", {
      enabled: false,
    });
    // Hydration itself must not emit spurious update_ui_prefs writes
    expect(mock.patches).toHaveLength(0);

    app.destroy();
  });

  it("manages Focus Mode chrome, Escape dismissal, overlay guards, and does not overwrite persisted pane prefs", () => {
    const mock = createPrefsMockIpc();
    const container = document.createElement("div");
    document.body.appendChild(container);
    const app = mountApp(container, {
      ipc: mock.ipc,
      initialTabs: [
        {
          id: "draft.md",
          title: "draft.md",
          path: "drafts/draft.md",
          content: "One two three four five.",
        },
      ],
    });

    expect(app.isFocusMode()).toBe(false);
    expect(app.isSidebarVisible()).toBe(true);
    expect(app.isInspectorVisible()).toBe(true);
    expect(app.root.dataset["focusMode"]).toBe("false");

    const focusFooter = container.querySelector<HTMLElement>('[data-testid="focus-footer"]')!;
    const statusBar = container.querySelector<HTMLElement>('[data-testid="status-bar"]')!;
    expect(focusFooter.hidden).toBe(true);
    expect(statusBar.hidden).toBe(false);

    // Enter Focus Mode with F11
    app.root.dispatchEvent(new KeyboardEvent("keydown", { key: "F11", bubbles: true }));
    expect(app.isFocusMode()).toBe(true);
    expect(app.root.dataset["focusMode"]).toBe("true");
    expect(app.isSidebarVisible()).toBe(false);
    expect(app.isInspectorVisible()).toBe(false);
    expect(focusFooter.hidden).toBe(false);
    expect(statusBar.hidden).toBe(true);
    expect(container.querySelector('[data-testid="focus-words"]')?.textContent).toBe("5 words");

    // Entering Focus Mode MUST NOT persist sidebar_open: false / inspector_open: false
    expect(mock.patches).toHaveLength(0);
    expect(app.getUiPrefs().sidebar_open).toBe(true);
    expect(app.getUiPrefs().inspector_open).toBe(true);

    // While View Settings is open in Focus Mode, Escape closes View Settings, NOT Focus Mode
    app.openViewSettings();
    expect(app.viewSettingsDialog.isOpen()).toBe(true);
    document
      .querySelector<HTMLElement>('[data-testid="view-settings-dialog"]')!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(app.viewSettingsDialog.isOpen()).toBe(false);
    expect(app.isFocusMode()).toBe(true);

    // Plain Escape with no overlays exits Focus Mode and restores sidebar, inspector, and editor focus
    app.root.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(app.isFocusMode()).toBe(false);
    expect(app.root.dataset["focusMode"]).toBe("false");
    expect(app.isSidebarVisible()).toBe(true);
    expect(app.isInspectorVisible()).toBe(true);
    expect(focusFooter.hidden).toBe(true);
    expect(statusBar.hidden).toBe(false);
    expect(app.editor.view.hasFocus).toBe(true);
    expect(mock.patches).toHaveLength(0);

    // Enter via Cmd/Ctrl+Shift+Enter and exit via Exit Focus button
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        ctrlKey: true,
        shiftKey: true,
        bubbles: true,
      }),
    );
    expect(app.isFocusMode()).toBe(true);
    container.querySelector<HTMLButtonElement>('[data-testid="exit-focus-btn"]')?.click();
    expect(app.isFocusMode()).toBe(false);

    app.destroy();
  });
});
