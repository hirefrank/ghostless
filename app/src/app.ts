import {
  createCommandPaletteDialog,
  type CommandPaletteHandle,
  type PaletteCommandEntry,
} from "./command-palette-dialog.ts";
import {
  createCompareView,
  type CompareLayout,
  type CompareViewHandle,
} from "./editor/compare-view.ts";
import {
  findNonProseRanges,
  findPlaceholderRanges,
} from "./editor/markdown-decor.ts";
import {
  countWords,
  createMarkdownEditor,
  type CursorPosition,
  type MarkdownEditorHandle,
} from "./editor/markdown-editor.ts";
import {
  createMarkdownPreview,
  type MarkdownPreviewHandle,
} from "./editor/markdown-preview.ts";
import {
  basenameOf,
  buildReferenceChoices,
  createReferencePane,
  selectDefaultReferenceSource,
  type ReferencePaneHandle,
  type ReferenceRenderMode,
  type ReferenceSource,
} from "./editor/reference-pane.ts";
import { findExcerptRanges, findWordRanges } from "./editor/voice-lens.ts";
import {
  createExternalConflictDialog,
  type ExternalConflictDialogHandle,
} from "./external-conflict-dialog.ts";
import {
  createFinishSessionDialog,
  type FinishSessionDialogHandle,
} from "./finish-session-dialog.ts";
import {
  createFolderSearchDialog,
  locateFolderMatch,
  type FolderSearchDialogHandle,
} from "./folder-search-dialog.ts";
import {
  createIpcClient,
  isStudioIpcError,
  type ChecksSummaryResult,
  type DiffHunksResult,
  type EditorStateStore,
  type ExternalConflictInfo,
  type FlushReason,
  type FlushReport,
  type FontChoice,
  type IpcClient,
  type JudgeTextResult,
  type LaunchOptionsResult,
  type MeasurePreset,
  type PromoteResult,
  type RecoveryEntry,
  type RulesSummaryResult,
  type SaveNoteResult,
  type SessionSummary,
  type StudioEvent,
  type ThemeMode,
  type UiPrefs,
  type UiPrefsPatch,
  type WorkspaceTreeNode,
  type WorkspaceTreeResult,
} from "./ipc.ts";
import {
  applyAppearanceTokens,
  clampFontSize,
  clearDocumentAppearanceTokens,
  DEFAULT_FONT_SIZE,
  DEFAULT_INSPECTOR_WIDTH,
  DEFAULT_SIDEBAR_WIDTH,
  isValidEditorStateStore,
  sanitizeUiPrefs,
} from "./prefs.ts";
import {
  createQuickSwitcherDialog,
  type QuickSwitcherHandle,
  type QuickSwitcherItem,
} from "./quick-switcher-dialog.ts";
import {
  countPendingDecisions,
  createRulesChecksDialog,
  type RulesChecksDialogHandle,
} from "./rules-checks-dialog.ts";
import { createStatusBar, type StatusBarHandle } from "./status-bar.ts";
import {
  isJudgeTarget,
  normalizePathKey,
  sectionForDocument,
  TabManager,
  type DocumentTab,
  type InitialTabInput,
  type OpenTabOutcome,
} from "./tabs-state.ts";
import {
  createUiButton,
  createUiResizable,
  createUiScrollArea,
  createUiTabs,
  createUiToastRegion,
  createUiToolbar,
  createUiTree,
  isComposing,
  type UiResizableHandle,
  type UiTabSpec,
  type UiToastRegionHandle,
  type UiTreeNode,
} from "./ui/index.ts";
import {
  createVoiceInspector,
  type VoiceInspectorHandle,
} from "./voice-inspector.ts";
import {
  createViewSettingsDialog,
  type ViewSettingsDialogHandle,
} from "./view-settings-dialog.ts";

export type {
  EditorStateStore,
  FontChoice,
  MeasurePreset,
  ThemeMode,
  UiPrefs,
  UiPrefsPatch,
} from "./prefs.ts";
export type { ViewSettingsDialogHandle } from "./view-settings-dialog.ts";

export type {
  CompareLayout,
  CompareViewHandle,
} from "./editor/compare-view.ts";
export type {
  ReferencePaneHandle,
  ReferenceRenderMode,
  ReferenceSource,
} from "./editor/reference-pane.ts";
export type { DocumentTab, InitialTabInput, OpenTabOutcome } from "./tabs-state.ts";

export interface LoadWorkspaceOptions {
  readonly voiceProject?: string;
  readonly showAllFiles?: boolean;
}

export interface OpenSessionOptions {
  readonly voiceProject: string;
  readonly sessionId: string;
  readonly afterPath: string;
  readonly beforePath?: string | null;
  readonly origin?: string | null;
  readonly section?: string | null;
  readonly title?: string;
  readonly readOnly?: boolean;
  readonly mirrorPath?: string | null;
}

export interface SaveActiveTabOptions {
  readonly force?: boolean;
}

export interface MountAppOptions {
  ipc?: IpcClient;
  initialTabs?: readonly InitialTabInput[];
  initialUiPrefs?: UiPrefsPatch;
  workspaceRoot?: string;
  voiceProject?: string;
  inspectorVisible?: boolean;
  voiceLensEnabled?: boolean;
  judgeDelayMs?: number;
  folderSearchDelayMs?: number;
}

export type DocumentViewMode = "write" | "preview" | "compare";

export interface MountedApp {
  readonly root: HTMLElement;
  readonly editor: MarkdownEditorHandle;
  readonly preview: MarkdownPreviewHandle;
  readonly compare: CompareViewHandle;
  readonly reference: ReferencePaneHandle;
  readonly split: UiResizableHandle;
  readonly inspector: VoiceInspectorHandle;
  readonly conflictDialog: ExternalConflictDialogHandle;
  readonly rulesChecksDialog: RulesChecksDialogHandle;
  readonly finishDialog: FinishSessionDialogHandle;
  readonly folderSearchDialog: FolderSearchDialogHandle;
  readonly quickSwitcherDialog: QuickSwitcherHandle;
  readonly commandPaletteDialog: CommandPaletteHandle;
  readonly viewSettingsDialog: ViewSettingsDialogHandle;
  readonly toasts: UiToastRegionHandle;
  readonly statusBar: StatusBarHandle;
  getActiveTabId(): string | null;
  getActiveTab(): DocumentTab | null;
  getTabs(): readonly DocumentTab[];
  selectTab(tabId: string): void;
  closeTab(tabId: string, options?: { force?: boolean }): boolean;
  loadWorkspace(root: string, options?: LoadWorkspaceOptions): Promise<WorkspaceTreeResult>;
  openFile(path: string): Promise<OpenTabOutcome | null>;
  openSession(options: OpenSessionOptions): Promise<OpenTabOutcome | null>;
  saveActiveTab(options?: SaveActiveTabOptions): Promise<boolean>;
  flushAutosave(reason?: FlushReason): Promise<FlushReport | null>;
  setAutosaveEnabled(enabled: boolean): Promise<boolean>;
  judgeActiveTab(): Promise<JudgeTextResult | null>;
  jumpNextPlaceholder(): boolean;
  openFind(replace?: boolean): boolean;
  openFolderSearch(): boolean;
  openQuickSwitcher(): boolean;
  openCommandPalette(): void;
  openViewSettings(): void;
  openRulesChecks(): Promise<void>;
  openFinishSession(): Promise<boolean>;
  promoteLearned(slug: string, demote?: boolean): Promise<PromoteResult | null>;
  saveVoiceNote(kind: "style" | "audience", text: string): Promise<SaveNoteResult | null>;
  bootstrapFromLaunch(): Promise<void>;
  getViewMode(): DocumentViewMode;
  setViewMode(mode: DocumentViewMode): void;
  openCompare(): Promise<boolean>;
  getCompareLayout(): CompareLayout;
  setCompareLayout(layout: CompareLayout): void;
  revertCompareHunk(index: number): Promise<boolean>;
  revertCompareToOriginal(): Promise<boolean>;
  isReferenceOpen(): boolean;
  toggleReferenceSplit(open?: boolean): Promise<boolean>;
  setReferenceSource(source: ReferenceSource): Promise<boolean>;
  getReferenceMode(): ReferenceRenderMode;
  setReferenceMode(mode: ReferenceRenderMode): void;
  setSidebarVisible(visible: boolean): void;
  isSidebarVisible(): boolean;
  setInspectorVisible(visible: boolean): void;
  isInspectorVisible(): boolean;
  setVoiceLensEnabled(enabled: boolean): void;
  isVoiceLensEnabled(): boolean;
  isFocusMode(): boolean;
  setFocusMode(enabled: boolean): void;
  getUiPrefs(): UiPrefs;
  setThemeMode(theme: ThemeMode): void;
  setFontChoice(font: FontChoice): void;
  setMeasurePreset(measure: MeasurePreset): void;
  setSpellcheckEnabled(enabled: boolean): void;
  setShowAllFiles(enabled: boolean): Promise<void>;
  loadPersistedState(): Promise<EditorStateStore | null>;
  getEditorFontSize(): number;
  adjustEditorFontSize(delta: number): void;
  resetEditorFontSize(): void;
  destroy(): void;
}

type TreeNodeAction =
  | { readonly kind: "file"; readonly path: string }
  | { readonly kind: "rulesChecks" }
  | {
      readonly kind: "session";
      readonly voiceProject: string;
      readonly session: SessionSummary;
    };

const DEFAULT_TABS: readonly InitialTabInput[] = [
  {
    id: "draft.md",
    title: "draft.md",
    path: "drafts/draft.md",
    backedByDisk: false,
    content: [
      "# Untitled Draft",
      "",
      "Open a writing folder to scan drafts, edit sessions, and voice files.",
      "",
    ].join("\n"),
  },
  {
    id: "voice-guide.md",
    title: "voice-guide.md",
    path: "voice/voice-guide.md",
    readOnly: true,
    backedByDisk: false,
    content: [
      "# Voice Guide",
      "",
      "Generated voice guides open read-only.",
      "",
    ].join("\n"),
  },
];

const PLACEHOLDER_TREE: readonly UiTreeNode[] = [
  {
    id: "workspace",
    label: "Workspace",
    children: [{ id: "draft.md", label: "draft.md" }],
  },
  {
    id: "sessions",
    label: "Edit Sessions",
    children: [{ id: "sessions-empty", label: "No active sessions", disabled: true }],
  },
  {
    id: "voice",
    label: "Voice Project",
    children: [{ id: "voice-guide.md", label: "voice-guide.md", badge: "RO" }],
  },
];

const MAX_SEARCH_FILE_BYTES = 2 * 1024 * 1024;

function platformModLabel(): "Cmd" | "Ctrl" {
  const nav = typeof navigator !== "undefined" ? navigator.platform ?? "" : "";
  return /mac/i.test(nav) ? "Cmd" : "Ctrl";
}

function normalizeNewlines(text: string): string {
  return text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
}

function flattenWorkspaceFiles(
  nodes: readonly WorkspaceTreeNode[],
  out: WorkspaceTreeNode[] = [],
): WorkspaceTreeNode[] {
  for (const node of nodes) {
    if (node.dir) {
      if (node.children) {
        flattenWorkspaceFiles(node.children, out);
      }
    } else {
      out.push(node);
    }
  }
  return out;
}

function mapWorkspaceNodes(
  nodes: readonly WorkspaceTreeNode[],
  actions: Map<string, TreeNodeAction>,
): UiTreeNode[] {
  return nodes.map((node) => {
    if (node.dir) {
      const id = `dir:${node.relPath}`;
      return {
        id,
        label: node.name,
        children: node.children ? mapWorkspaceNodes(node.children, actions) : [],
      };
    }
    const id = `file:${node.absPath}`;
    actions.set(id, { kind: "file", path: node.absPath });
    return {
      id,
      label: node.name,
      ...(node.readOnly ? { badge: "RO" } : {}),
    };
  });
}

function buildSidebarTree(
  workspaceTree: WorkspaceTreeResult,
  sessions: readonly SessionSummary[],
  voiceProject: string | null,
  actions: Map<string, TreeNodeAction>,
  pendingDecisions = 0,
): { nodes: UiTreeNode[]; expanded: string[] } {
  actions.clear();

  const workspaceChildren = mapWorkspaceNodes(workspaceTree.nodes, actions);
  const sessionChildren: UiTreeNode[] =
    sessions.length > 0 && voiceProject !== null
      ? sessions.map((session) => {
          const id = `session:${voiceProject}::${session.id}`;
          actions.set(id, { kind: "session", voiceProject, session });
          return {
            id,
            label: session.sourceDraftName
              ? `${session.sourceDraftName} (${session.id})`
              : session.id,
            badge: session.status === "finished" ? "done" : "open",
          };
        })
      : [{ id: "sessions-empty", label: "No active sessions", disabled: true }];

  const sections: UiTreeNode[] = [
    {
      id: "section:workspace",
      label: "Workspace",
      children:
        workspaceChildren.length > 0
          ? workspaceChildren
          : [{ id: "workspace-empty", label: "No writing files", disabled: true }],
    },
    {
      id: "section:sessions",
      label: "Edit Sessions",
      children: sessionChildren,
    },
  ];

  if (voiceProject !== null) {
    const guidePath = `${voiceProject.replace(/\/+$/, "")}/voice-guide.md`;
    const guideId = `file:${guidePath}`;
    const rulesChecksId = "voice:rules-checks";
    actions.set(guideId, { kind: "file", path: guidePath });
    actions.set(rulesChecksId, { kind: "rulesChecks" });
    sections.push({
      id: "section:voice",
      label: "Voice Project",
      children: [
        {
          id: rulesChecksId,
          label: "Rules & Checks",
          ...(pendingDecisions > 0 ? { badge: String(pendingDecisions) } : {}),
        },
        { id: guideId, label: "voice-guide.md", badge: "RO" },
      ],
    });
  }

  const expanded = [
    "section:workspace",
    "section:sessions",
    ...(voiceProject !== null ? ["section:voice"] : []),
    ...workspaceTree.defaultExpanded.map((rel) => `dir:${rel}`),
  ];

  return { nodes: sections, expanded };
}

function formatIpcError(error: unknown, fallbackTitle: string): string {
  if (isStudioIpcError(error)) {
    if (error.code === "conflict") {
      return `Conflict: ${fallbackTitle} changed on disk`;
    }
    if (error.code === "protectedPath") {
      return `Protected voice file is read-only: ${fallbackTitle}`;
    }
    if (error.code === "outsideWorkspace") {
      return `Blocked outside workspace: ${fallbackTitle}`;
    }
    return error.message;
  }
  if (error instanceof Error) {
    return error.message;
  }
  return String(error);
}

function isValidRecoveryEntry(value: unknown): value is RecoveryEntry {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return (
    typeof record["content"] === "string" &&
    typeof record["recoveryPath"] === "string" &&
    typeof record["sha256"] === "string"
  );
}

function isValidFlushReport(value: unknown): value is FlushReport {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return (
    typeof record["reason"] === "string" &&
    Array.isArray(record["savedDocIds"]) &&
    typeof record["blockedClose"] === "boolean"
  );
}

function isValidJudgeResult(value: unknown): value is JudgeTextResult {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return (
    typeof record["score"] === "number" ||
    record["needsBuild"] === true ||
    typeof record["error"] === "string"
  );
}

function toUiTabSpecs(tabs: readonly DocumentTab[]): UiTabSpec[] {
  return tabs.map((tab) => ({
    id: tab.id,
    label: tab.title,
    title: tab.relPath ?? tab.path,
    dirty: tab.dirty,
    readOnly: tab.readOnly,
    closable: tabs.length > 1,
  }));
}

export function mountApp(
  container: HTMLElement,
  options: MountAppOptions = {},
): MountedApp {
  const client = options.ipc ?? createIpcClient();
  // Preview links open in the system browser instead of navigating the WebView
  // away from the app; a failed open leaves the click inert.
  const openExternalLink = (url: string): void => {
    void client.openExternal({ url }).catch(() => {});
  };
  const initialInputs = options.initialTabs ?? DEFAULT_TABS;
  if (initialInputs.length === 0) {
    throw new Error("mountApp requires at least one initial tab");
  }

  const tabManager = new TabManager(initialInputs);
  const firstTab = tabManager.getActiveTab();
  if (!firstTab) {
    throw new Error("mountApp failed to initialize active tab");
  }

  let workspaceRoot: string | null = options.workspaceRoot ?? null;
  let voiceProject: string | null = options.voiceProject ?? null;
  let workspaceFiles: WorkspaceTreeNode[] = [];
  let workspaceSessions: readonly SessionSummary[] = [];
  const initPrefs = options.initialUiPrefs;
  let sidebarVisible = initPrefs?.sidebar_open ?? true;
  let sidebarWidth = initPrefs?.sidebar_width ?? DEFAULT_SIDEBAR_WIDTH;
  let inspectorVisible = options.inspectorVisible ?? initPrefs?.inspector_open ?? true;
  let inspectorWidth = initPrefs?.inspector_width ?? DEFAULT_INSPECTOR_WIDTH;
  let focusMode = false;
  let preFocusSidebar = sidebarVisible;
  let preFocusInspector = inspectorVisible;
  let themeMode: ThemeMode = initPrefs?.theme ?? "system";
  let fontChoice: FontChoice = initPrefs?.font_family ?? "sans";
  let editorFontSize = clampFontSize(initPrefs?.font_size ?? DEFAULT_FONT_SIZE);
  let measurePreset: MeasurePreset = initPrefs?.measure ?? "medium";
  let showAllFiles = initPrefs?.show_all_files ?? false;
  let spellcheckEnabled = initPrefs?.spellcheck ?? false;
  let voiceLensEnabled = options.voiceLensEnabled ?? initPrefs?.voice_lens ?? true;
  const judgeDelayMs = options.judgeDelayMs ?? 1200;
  const folderSearchDelayMs = options.folderSearchDelayMs ?? 200;
  let viewMode: DocumentViewMode = "write";
  let compareLayout: CompareLayout = "split";
  let externalCompareDocId: string | null = null;
  let compareDiffSeq = 0;
  let compareBusy = false;
  let applyingCompareRevert = false;
  let referenceOpen = false;
  let referenceSource: ReferenceSource | null = null;
  let referenceMode: ReferenceRenderMode = "preview";
  let referenceTitle = "";
  let referenceContent = "";
  let referenceError: string | null = null;
  let referenceRequestSeq = 0;
  let statusMessage = "Ready";
  let autosaveEnabled = initPrefs?.autosave_workspace_files ?? true;
  let lastCursor: CursorPosition = { line: 1, col: 1, offset: 0 };
  let syncingEditor = false;
  let renderedDocumentId: string | null = null;
  let buildingVoice = false;
  let destroyed = false;
  let judgeRequestSeq = 0;
  let judgeTimer: ReturnType<typeof setTimeout> | null = null;
  let cachedRules: RulesSummaryResult | null = null;
  let cachedChecks: ChecksSummaryResult | null = null;
  let rulesNeedRebuild = false;
  let rulesDeciding = false;
  let rulesError: string | null = null;
  let rulesLoading = false;
  const treeActions = new Map<string, TreeNodeAction>();
  const lastSentContentByDoc = new Map<string, string>();
  const unlistenFns: Array<() => void> = [];

  const shell = document.createElement("div");
  shell.className = "gl-shell";
  shell.dataset["testid"] = "app-shell";
  shell.dataset["focusMode"] = "false";

  const getCurrentUiPrefs = (): UiPrefs => ({
    sidebar_open: focusMode ? preFocusSidebar : sidebarVisible,
    sidebar_width: sidebarWidth,
    inspector_open: focusMode ? preFocusInspector : inspectorVisible,
    inspector_width: inspectorWidth,
    autosave_workspace_files: autosaveEnabled,
    theme: themeMode,
    font_family: fontChoice,
    font_size: editorFontSize,
    measure: measurePreset,
    show_all_files: showAllFiles,
    voice_lens: voiceLensEnabled,
    spellcheck: spellcheckEnabled,
  });

  let viewSettingsDialogHandle: ViewSettingsDialogHandle | null = null;

  const syncAppearanceTokens = () => {
    const prefs = getCurrentUiPrefs();
    applyAppearanceTokens(shell, prefs, document.documentElement);
    viewSettingsDialogHandle?.update(prefs);
  };

  const persistUiPrefs = (patch: UiPrefsPatch) => {
    if (destroyed) {
      return;
    }
    void client.updateUiPrefs(patch).catch(() => {});
  };

  const toasts = createUiToastRegion({
    ariaLabel: "Ghostless notifications",
  });

  // Top toolbar bar
  const toolbarBar = document.createElement("header");
  toolbarBar.className = "gl-toolbar-bar";

  const brand = document.createElement("span");
  brand.className = "gl-brand";
  brand.textContent = "Ghostless";

  let statusBarHandle: StatusBarHandle | null = null;
  let rulesChecksDialogHandle: RulesChecksDialogHandle | null = null;
  let finishDialogHandle: FinishSessionDialogHandle | null = null;
  let focusWordsEl: HTMLSpanElement | null = null;

  const syncStatusBar = () => {
    const active = tabManager.getActiveTab();
    statusBarHandle?.update({
      activeTab: active,
      viewMode,
      statusMessage,
      cursor: lastCursor,
      voiceProject,
      judgeReport: tabManager.getActiveJudgeReport(voiceProject),
      autosaveEnabled,
    });
    if (focusWordsEl) {
      const words = active ? countWords(active.content) : 0;
      focusWordsEl.textContent = `${words} ${words === 1 ? "word" : "words"}`;
    }
  };

  const setStatus = (msg: string) => {
    statusMessage = msg;
    statusBarHandle?.setStatusMessage(statusMessage);
  };

  let editorHandle: MarkdownEditorHandle | null = null;

  const sidebar = document.createElement("aside");
  sidebar.className = "gl-sidebar";
  sidebar.dataset["testid"] = "sidebar";
  sidebar.setAttribute("aria-label", "Workspace sidebar");

  const toolbar = createUiToolbar({
    ariaLabel: "Editor actions",
    buttonClassName: "gl-toolbar-btn",
    items: [
      {
        kind: "button",
        id: "toggle-sidebar",
        label: "Sidebar",
        ariaLabel: "Toggle sidebar",
        active: sidebarVisible,
        onClick: () => setSidebarVisible(!sidebarVisible),
      },
      { kind: "separator" },
      {
        kind: "button",
        id: "toggle-preview",
        label: "Preview",
        ariaLabel: "Toggle Markdown Preview",
        active: false,
        onClick: () => setViewMode(viewMode === "preview" ? "write" : "preview"),
      },
      {
        kind: "button",
        id: "toggle-compare",
        label: "Compare",
        ariaLabel: "Toggle Compare",
        active: false,
        disabled: true,
        onClick: () => {
          if (viewMode === "compare") {
            setViewMode("write");
          } else {
            void openCompare();
          }
        },
      },
      {
        kind: "button",
        id: "toggle-reference",
        label: "Reference",
        ariaLabel: "Toggle Reference Split",
        active: false,
        onClick: () => {
          void toggleReferenceSplit();
        },
      },
      {
        kind: "button",
        id: "toggle-inspector",
        label: "Inspector",
        ariaLabel: "Toggle Voice Inspector",
        active: inspectorVisible,
        onClick: () => setInspectorVisible(!inspectorVisible),
      },
      {
        kind: "button",
        id: "rules-checks",
        label: "Rules & Checks",
        ariaLabel: "Review voice rules and checks",
        disabled: voiceProject === null,
        onClick: () => {
          void openRulesChecks();
        },
      },
      {
        kind: "button",
        id: "finish-session",
        label: "Finish",
        ariaLabel: "Finish active edit session",
        disabled: true,
        onClick: () => {
          void openFinishSession();
        },
      },
      {
        kind: "button",
        id: "find",
        label: "Find",
        onClick: () => {
          openFind(false);
        },
      },
      {
        kind: "button",
        id: "view-settings",
        label: "Aa",
        ariaLabel: "View settings",
        onClick: () => {
          openViewSettings();
        },
      },
      {
        kind: "button",
        id: "ping",
        label: "Check Core",
        onClick: () => {
          setStatus("Checking core…");
          void client
            .ping()
            .then((res) => setStatus(`Core v${res.version}`))
            .catch(() => setStatus("Core offline (stub)"));
        },
      },
    ],
  });

  const saveBtn = createUiButton({
    label: "Save",
    ariaLabel: "Save active file",
    className: "gl-toolbar-btn",
    onAction: () => {
      void saveActiveTab();
    },
  });

  toolbarBar.appendChild(brand);
  toolbarBar.appendChild(toolbar.element);
  toolbarBar.appendChild(saveBtn.element);

  // Workspace body (sidebar + main document column)
  const workspace = document.createElement("div");
  workspace.className = "gl-workspace";

  const sidebarHeader = document.createElement("div");
  sidebarHeader.className = "gl-sidebar-header";
  sidebarHeader.dataset["testid"] = "sidebar-header";
  sidebarHeader.textContent = "Workspace";

  const sidebarScroll = createUiScrollArea({
    ariaLabel: "Workspace files",
    className: "gl-sidebar-scroll",
  });

  const canFinishTab = (tab: DocumentTab | null): boolean =>
    Boolean(
      tab &&
        tab.sessionId !== null &&
        tab.voiceProject !== null &&
        !tab.readOnly &&
        !tab.sessionFinished,
    );

  const canCompareTab = (tab: DocumentTab | null): boolean =>
    Boolean(
      tab &&
        (tab.beforeContent != null ||
          (tab.sessionId !== null && tab.voiceProject !== null) ||
          tab.externalConflict !== null ||
          tab.previousExternalContent !== null),
    );

  const syncTabsUi = () => {
    const active = tabManager.getActiveTab();
    tabsHandle.setTabs(toUiTabSpecs(tabManager.list()), active?.id ?? null);
    saveBtn.setDisabled(!active || active.readOnly);
    toolbar.setDisabled("rules-checks", voiceProject === null);
    toolbar.setDisabled("finish-session", !canFinishTab(active));
    toolbar.setDisabled("toggle-compare", !canCompareTab(active));
    syncStatusBar();
  };

  let previewHandle: MarkdownPreviewHandle | null = null;
  let compareHandle: CompareViewHandle | null = null;
  let referenceHandle: ReferencePaneHandle | null = null;
  let inspectorHandle: VoiceInspectorHandle | null = null;

  const syncRulesChecksModal = () => {
    const report = tabManager.getActiveJudgeReport(voiceProject);
    rulesChecksDialogHandle?.update({
      rules: cachedRules,
      checks: cachedChecks,
      ...(report?.availableSections ? { availableSections: report.availableSections } : {}),
      loading: rulesLoading,
      deciding: rulesDeciding,
      building: buildingVoice,
      needsRebuild: rulesNeedRebuild,
      error: rulesError,
    });
  };

  const syncInspectorAndVoiceLens = () => {
    const active = tabManager.getActiveTab();
    const report = tabManager.getActiveJudgeReport(voiceProject);
    inspectorHandle?.update({
      hasVoiceProject: voiceProject !== null,
      voiceLensEnabled,
      section: active ? sectionForDocument(active) : "all",
      text: active?.content ?? "",
      report,
      building: buildingVoice,
      pendingDecisionCount: countPendingDecisions(cachedRules, cachedChecks),
    });
    editorHandle?.setVoiceLens({
      enabled: voiceLensEnabled,
      report,
    });
    syncStatusBar();
    syncRulesChecksModal();
  };

  const renderActiveTabInEditor = () => {
    const active = tabManager.getActiveTab();
    if (!active || !editorHandle) {
      return;
    }
    syncingEditor = true;
    try {
      editorHandle.setReadOnly(active.readOnly);
      const documentChanged = active.id !== renderedDocumentId;
      renderedDocumentId = active.id;
      if (documentChanged || editorHandle.getValue() !== active.content) {
        editorHandle.setValue(active.content, { documentId: active.id });
      }
    } finally {
      syncingEditor = false;
    }
    if (viewMode === "preview") {
      previewHandle?.update(active.content);
    } else if (viewMode === "compare") {
      if (canCompareTab(active)) {
        void refreshCompareView();
      } else {
        setViewMode("write");
      }
    }
    lastCursor = editorHandle.getCursor();
    saveBtn.setDisabled(active.readOnly);
    toolbar.setDisabled("rules-checks", voiceProject === null);
    toolbar.setDisabled("finish-session", !canFinishTab(active));
    toolbar.setDisabled("toggle-compare", !canCompareTab(active));
    syncInspectorAndVoiceLens();
    syncReferencePaneUi();
  };

  const tabsHandle = createUiTabs({
    ariaLabel: "Open documents",
    defaultValue: firstTab.id,
    tabClassName: "gl-tab-btn",
    tabs: toUiTabSpecs(tabManager.list()),
    onChange: (nextTabId) => {
      activateTab(nextTabId, false);
    },
    onClose: (tabId) => {
      closeTab(tabId);
    },
  });

  const treeHandle = createUiTree({
    ariaLabel: "Workspace tree",
    className: "gl-sidebar-tree",
    nodes: PLACEHOLDER_TREE,
    defaultExpanded: ["workspace", "sessions", "voice"],
    defaultSelected: firstTab.id,
    onSelect: (nodeId) => {
      const action = treeActions.get(nodeId);
      if (action?.kind === "rulesChecks") {
        void openRulesChecks();
        return;
      }
      if (action?.kind === "file") {
        void openFile(action.path);
        return;
      }
      if (action?.kind === "session") {
        const afterPath =
          action.session.afterPath ??
          `${action.voiceProject.replace(/\/+$/, "")}/${action.session.path}/after.md`;
        const beforePath =
          action.session.beforePath ??
          `${action.voiceProject.replace(/\/+$/, "")}/${action.session.path}/before.md`;
        void openSession({
          voiceProject: action.voiceProject,
          sessionId: action.session.id,
          afterPath,
          beforePath,
          origin: action.session.origin ?? null,
          section: action.session.section ?? null,
          title: action.session.sourceDraftName ?? action.session.id,
          readOnly: action.session.status === "finished",
        });
        return;
      }
      if (tabManager.getTab(nodeId)) {
        activateTab(nodeId, true);
      }
    },
  });

  sidebarScroll.content.appendChild(treeHandle.element);
  sidebar.appendChild(sidebarHeader);
  sidebar.appendChild(sidebarScroll.element);

  // Main column: tab strip + editor pane
  const main = document.createElement("main");
  main.className = "gl-main";

  const editorPane = document.createElement("div");
  editorPane.className = "gl-editor-pane";
  editorPane.dataset["testid"] = "editor-pane";

  const previewPane = document.createElement("div");
  previewPane.className = "gl-preview-pane";
  previewPane.dataset["testid"] = "preview-pane";
  previewPane.hidden = true;

  const comparePane = document.createElement("div");
  comparePane.className = "gl-compare-pane";
  comparePane.dataset["testid"] = "compare-pane";
  comparePane.hidden = true;

  const splitHandle = createUiResizable({
    orientation: "horizontal",
    className: "gl-document-split",
    testId: "document-split",
    handleAriaLabel: "Resize reference split",
    handleTestId: "reference-resize-handle",
    secondaryVisible: false,
    primary: {
      id: "gl-primary-pane",
      defaultSize: 58,
      minSize: 30,
      className: "gl-primary-pane",
      testId: "primary-pane",
    },
    secondary: {
      id: "gl-reference-panel",
      defaultSize: 42,
      minSize: 25,
      className: "gl-reference-panel",
      testId: "reference-panel",
    },
  });

  splitHandle.primaryPanel.appendChild(editorPane);
  splitHandle.primaryPanel.appendChild(previewPane);
  splitHandle.primaryPanel.appendChild(comparePane);
  tabsHandle.element.appendChild(splitHandle.element);
  main.appendChild(tabsHandle.element);

  const jumpToRange = (from: number, to: number): boolean => {
    const active = tabManager.getActiveTab();
    if (!active || !editorHandle) {
      return false;
    }
    if (viewMode !== "write") {
      setViewMode("write");
    }
    return editorHandle.selectRange(from, to);
  };

  const jumpToWord = (word: string) => {
    const query = word.trim();
    const active = tabManager.getActiveTab();
    if (!query || !active || !editorHandle) {
      setStatus("Nothing to select");
      return;
    }
    const excluded = findNonProseRanges(active.content);
    const matches = findWordRanges(active.content, query, excluded);
    if (matches.length === 0) {
      setStatus(`No matches for ${query}`);
      restoreDocumentFocus();
      return;
    }
    const caret = editorHandle.view.state.selection.main.to;
    const next = matches.find((m) => m.from > caret) ?? matches[0]!;
    jumpToRange(next.from, next.to);
  };

  const jumpToExcerpt = (excerpt: string) => {
    const trimmed = excerpt.trim();
    const active = tabManager.getActiveTab();
    if (!trimmed || !active || !editorHandle) {
      return;
    }
    const excluded = findNonProseRanges(active.content);
    const matches = findExcerptRanges(active.content, trimmed, excluded);
    if (matches.length > 0) {
      const caret = editorHandle.view.state.selection.main.to;
      const next = matches.find((m) => m.from > caret) ?? matches[0]!;
      jumpToRange(next.from, next.to);
    } else {
      jumpToWord(trimmed);
    }
  };

  const jumpToCheck = (query: string, detail: string) => {
    const trimmed = query.trim();
    const active = tabManager.getActiveTab();
    if (!active || !editorHandle) {
      return;
    }
    const excluded = findNonProseRanges(active.content);
    const matches =
      trimmed.length > 0 ? findWordRanges(active.content, trimmed, excluded) : [];
    if (matches.length > 0) {
      jumpToRange(matches[0]!.from, matches[0]!.to);
    } else {
      const excerptMatches =
        trimmed.length > 0 ? findExcerptRanges(active.content, trimmed, excluded) : [];
      if (excerptMatches.length > 0) {
        jumpToRange(excerptMatches[0]!.from, excerptMatches[0]!.to);
      } else {
        setStatus(detail.length > 0 ? detail : trimmed);
        restoreDocumentFocus();
      }
    }
  };

  const jumpNextPlaceholder = (): boolean => {
    const active = tabManager.getActiveTab();
    if (!active || !editorHandle) {
      setStatus("No placeholders");
      return false;
    }
    const ranges = findPlaceholderRanges(active.content);
    if (ranges.length === 0) {
      setStatus("No placeholders");
      restoreDocumentFocus();
      return false;
    }
    const caret = editorHandle.view.state.selection.main.to;
    const foundIdx = ranges.findIndex((r) => r.from > caret);
    const index = foundIdx === -1 ? 0 : foundIdx;
    const target = ranges[index]!;
    if (jumpToRange(target.from, target.to)) {
      setStatus(`Placeholder ${index + 1} of ${ranges.length}`);
      return true;
    }
    return false;
  };

  const clearPendingJudgeTimer = () => {
    if (judgeTimer !== null) {
      clearTimeout(judgeTimer);
      judgeTimer = null;
    }
  };

  const judgeActiveTab = async (): Promise<JudgeTextResult | null> => {
    clearPendingJudgeTimer();
    if (destroyed || voiceProject === null) {
      return null;
    }
    const active = tabManager.getActiveTab();
    if (!active || !isJudgeTarget(active)) {
      return null;
    }

    const project = voiceProject;
    const docId = active.id;
    const generation = active.generation;
    const judgeEpoch = active.judgeEpoch;
    const section = sectionForDocument(active);
    const text = active.content;
    const requestId = ++judgeRequestSeq;
    tabManager.recordJudgeRequest(docId, requestId);

    try {
      const result = await client.judgeText({
        project,
        text,
        ...(section !== "all" ? { section } : {}),
      });
      if (destroyed || !isValidJudgeResult(result)) {
        return null;
      }
      const applied = tabManager.applyJudgeReport({
        docId,
        voiceProject: project,
        requestId,
        generation,
        judgeEpoch,
        section,
        report: result,
      });
      if (applied && tabManager.getActiveTabId() === docId) {
        syncInspectorAndVoiceLens();
      }
      return result;
    } catch (error) {
      if (!destroyed) {
        const message = formatIpcError(error, active.title);
        const errorReport: JudgeTextResult = { ok: false, error: message };
        const applied = tabManager.applyJudgeReport({
          docId,
          voiceProject: project,
          requestId,
          generation,
          judgeEpoch,
          section,
          report: errorReport,
        });
        if (applied && tabManager.getActiveTabId() === docId) {
          syncInspectorAndVoiceLens();
        }
      }
      return null;
    }
  };

  const scheduleJudge = (delayMs: number = judgeDelayMs) => {
    clearPendingJudgeTimer();
    if (destroyed || voiceProject === null) {
      return;
    }
    const active = tabManager.getActiveTab();
    if (!active || !isJudgeTarget(active)) {
      return;
    }
    judgeTimer = setTimeout(() => {
      judgeTimer = null;
      void judgeActiveTab();
    }, delayMs);
  };

  const buildVoiceGuide = async () => {
    if (destroyed || voiceProject === null || buildingVoice) {
      return;
    }
    buildingVoice = true;
    syncInspectorAndVoiceLens();
    setStatus("Building voice guide…");
    try {
      await client.build({ project: voiceProject });
      if (destroyed) {
        return;
      }
      tabManager.invalidateVoiceAnalysis();
      buildingVoice = false;
      rulesNeedRebuild = false;
      setStatus("Voice guide rebuilt");
      toasts.notify({
        id: "voice-build",
        title: "Voice guide rebuilt",
        variant: "success",
      });
      syncInspectorAndVoiceLens();
      await judgeActiveTab();
    } catch (error) {
      if (!destroyed) {
        buildingVoice = false;
        const msg = formatIpcError(error, "voice guide");
        setStatus(msg);
        toasts.notify({
          id: "voice-build-error",
          title: msg,
          variant: "error",
        });
        syncInspectorAndVoiceLens();
      }
    }
  };

  const refreshRulesAndChecks = async () => {
    if (destroyed || voiceProject === null) {
      return;
    }
    rulesLoading = true;
    rulesError = null;
    syncRulesChecksModal();
    try {
      const [rulesRes, checksRes] = await Promise.all([
        client.rulesList({ project: voiceProject }),
        client.checksList({ project: voiceProject }),
      ]);
      if (destroyed) {
        return;
      }
      if (
        rulesRes &&
        typeof rulesRes === "object" &&
        Array.isArray(rulesRes.hypotheses) &&
        Array.isArray(rulesRes.confirmed)
      ) {
        cachedRules = rulesRes;
      }
      if (
        checksRes &&
        typeof checksRes === "object" &&
        Array.isArray(checksRes.pending) &&
        Array.isArray(checksRes.confirmed)
      ) {
        cachedChecks = checksRes;
      }
    } catch (error) {
      if (!destroyed) {
        rulesError = formatIpcError(error, "rules and checks");
      }
    } finally {
      if (!destroyed) {
        rulesLoading = false;
        syncInspectorAndVoiceLens();
      }
    }
  };

  const openRulesChecks = async (): Promise<void> => {
    if (destroyed || voiceProject === null) {
      setStatus("Open a voice project to review rules and checks");
      return;
    }
    rulesError = null;
    const report = tabManager.getActiveJudgeReport(voiceProject);
    rulesChecksDialogHandle?.open({
      rules: cachedRules,
      checks: cachedChecks,
      ...(report?.availableSections ? { availableSections: report.availableSections } : {}),
      loading: true,
      deciding: rulesDeciding,
      building: buildingVoice,
      needsRebuild: rulesNeedRebuild,
      error: null,
    });
    await refreshRulesAndChecks();
  };

  const saveVoiceNote = async (
    kind: "style" | "audience",
    text: string,
  ): Promise<SaveNoteResult | null> => {
    const trimmed = text.trim();
    if (trimmed.length === 0) {
      setStatus("Write a note before saving it");
      return null;
    }
    if (voiceProject === null) {
      setStatus("Open a voice project before saving a note");
      return null;
    }
    setStatus("Saving note…");
    try {
      const saved = await client.saveNote({
        project: voiceProject,
        kind,
        text: trimmed,
      });
      if (destroyed) {
        return null;
      }
      const targetName =
        saved.path.split("/").pop() ?? (kind === "style" ? "STYLE.md" : "AUDIENCE.md");
      setStatus(`Saved note to ${targetName}`);
      toasts.notify({
        id: "voice-note",
        title: `Saved note to ${targetName}`,
        variant: "success",
      });
      return saved;
    } catch (error) {
      const msg = formatIpcError(error, kind === "style" ? "STYLE.md" : "AUDIENCE.md");
      setStatus(`Could not save note: ${msg}`);
      toasts.notify({
        id: "voice-note-error",
        title: `Could not save note: ${msg}`,
        variant: "error",
      });
      return null;
    }
  };

  const promoteLearned = async (
    slug: string,
    demote = false,
  ): Promise<PromoteResult | null> => {
    if (voiceProject === null) {
      setStatus("Open a voice project first");
      return null;
    }
    try {
      const result = await client.promote({
        project: voiceProject,
        slug,
        demote,
      });
      if (destroyed) {
        return null;
      }
      const tier = result.tier ?? (demote ? "edited" : "gold");
      const msg = demote
        ? `Demoted ${slug} to ${tier}`
        : `Promoted ${slug} to ${tier}`;
      setStatus(msg);
      toasts.notify({
        id: `promote-${slug}`,
        title: msg,
        variant: "success",
        action: {
          label: "Rebuild",
          onAction: () => buildVoiceGuide(),
        },
      });
      return result;
    } catch (error) {
      const msg = formatIpcError(error, slug);
      setStatus(msg);
      toasts.notify({
        id: "promote-error",
        title: msg,
        variant: "error",
      });
      return null;
    }
  };

  const openFinishSession = async (): Promise<boolean> => {
    const active = tabManager.getActiveTab();
    if (!active || !canFinishTab(active) || !active.sessionId || !active.voiceProject) {
      setStatus("Open an editable edit session before finishing");
      return false;
    }

    // Save pending work first before opening Finish & Learn (`docs/EDITOR.md`).
    if (active.dirty) {
      const saved = await saveActiveTab();
      if (!saved) {
        return false;
      }
    }

    // Load baseline before.md to check identical-draft guard and compute word delta.
    const beforePath =
      active.beforePath ?? active.path.replace(/\/after\.md$/, "/before.md");
    let beforeContent = "";
    try {
      const beforeFile = await client.openFile({
        path: beforePath,
        voiceProject: active.voiceProject,
      });
      beforeContent = beforeFile.content;
    } catch {
      beforeContent = "";
    }

    const placeholders = findPlaceholderRanges(active.content).map((r) =>
      active.content.slice(r.from, r.to),
    );

    finishDialogHandle?.open({
      sessionId: active.sessionId,
      voiceProject: active.voiceProject,
      title: active.title,
      origin: active.sessionOrigin ?? "ai-first",
      section: active.sessionSection ?? null,
      beforeContent,
      afterContent: active.content,
      placeholders,
      syncStatus: active.mirrorPath
        ? `Mirrored to ${active.mirrorPath}`
        : "Session edits saved locally.",
      hasExternalConflict: active.externalConflict !== null,
    });
    return true;
  };

  const inspector = createVoiceInspector({
    onSectionChange: (section) => {
      const active = tabManager.getActiveTab();
      if (!active) {
        return;
      }
      if (tabManager.setSectionOverride(active.id, section)) {
        syncInspectorAndVoiceLens();
        void judgeActiveTab();
      }
      restoreDocumentFocus();
    },
    onToggleVoiceLens: (enabled) => {
      setVoiceLensEnabled(enabled);
    },
    onNextPlaceholder: () => {
      jumpNextPlaceholder();
    },
    onBuildVoice: () => {
      void buildVoiceGuide();
    },
    onJumpRange: (from, to) => {
      jumpToRange(from, to);
    },
    onJumpWord: (word) => {
      jumpToWord(word);
    },
    onJumpExcerpt: (excerpt) => {
      jumpToExcerpt(excerpt);
    },
    onJumpCheck: (query, detail) => {
      jumpToCheck(query, detail);
    },
    onOpenRulesChecks: () => {
      void openRulesChecks();
    },
    onSaveNote: (kind, text) => {
      void saveVoiceNote(kind, text);
    },
  });
  inspectorHandle = inspector;
  inspector.setVisible(inspectorVisible);

  workspace.appendChild(sidebar);
  workspace.appendChild(main);
  workspace.appendChild(inspector.element);

  // Status bar
  const statusBar = createStatusBar({
    onToggleInspector: () => {
      setInspectorVisible(!inspectorVisible);
    },
    onToggleAutosave: () => {
      void setAutosaveEnabled(!autosaveEnabled);
    },
  });
  statusBarHandle = statusBar;

  // Minimal focus-mode footer (word count + Exit Focus button, matching editor/src/ui/mod.rs)
  const focusFooter = document.createElement("footer");
  focusFooter.className = "gl-focus-footer";
  focusFooter.dataset["testid"] = "focus-footer";
  focusFooter.hidden = true;

  const focusWords = document.createElement("span");
  focusWords.dataset["testid"] = "focus-words";
  focusWords.textContent = "0 words";
  focusWordsEl = focusWords;

  const exitFocusBtn = document.createElement("button");
  exitFocusBtn.type = "button";
  exitFocusBtn.className = "gl-focus-exit-btn";
  exitFocusBtn.dataset["testid"] = "exit-focus-btn";
  exitFocusBtn.textContent = "Exit Focus (Esc / F11)";
  const onExitFocusClick = () => {
    setFocusMode(false);
  };
  exitFocusBtn.addEventListener("click", onExitFocusClick);

  focusFooter.appendChild(focusWords);
  focusFooter.appendChild(exitFocusBtn);

  shell.appendChild(toolbarBar);
  shell.appendChild(workspace);
  shell.appendChild(statusBar.element);
  shell.appendChild(focusFooter);
  shell.appendChild(toasts.element);

  container.replaceChildren(shell);
  sidebar.hidden = !sidebarVisible;
  syncAppearanceTokens();

  const updateCursorStatus = (cursor: CursorPosition) => {
    lastCursor = cursor;
    statusBar.setCursor(cursor);
  };

  const updateDocStatus = (_tab: DocumentTab, _content: string) => {
    syncStatusBar();
  };

  const editor = createMarkdownEditor({
    parent: editorPane,
    doc: firstTab.content,
    readOnly: firstTab.readOnly,
    spellcheck: spellcheckEnabled,
    placeholderText: "Start writing…",
    ariaLabel: `${firstTab.title} Markdown editor`,
    onSearchClose: () => {
      restoreDocumentFocus();
    },
    onChange: (nextDoc) => {
      if (syncingEditor) {
        return;
      }
      const current = tabManager.getActiveTab();
      if (!current) {
        return;
      }
      const wasDirty = current.dirty;
      if (tabManager.updateContent(current.id, nextDoc)) {
        if (viewMode === "preview") {
          previewHandle?.update(nextDoc);
        } else if (viewMode === "compare" && !applyingCompareRevert) {
          void refreshCompareView();
        }
        updateDocStatus(current, nextDoc);
        if (wasDirty !== current.dirty) {
          syncTabsUi();
        }
        syncInspectorAndVoiceLens();
        scheduleJudge();
        if (current.backedByDisk) {
          lastSentContentByDoc.set(current.id, nextDoc);
          void client
            .documentChanged({ docId: current.id, content: nextDoc })
            .catch(() => {});
        }
      }
    },
    onCursorChange: updateCursorStatus,
  });
  editorHandle = editor;

  const preview = createMarkdownPreview({
    parent: previewPane,
    source: firstTab.content,
    ariaLabel: `${firstTab.title} Markdown preview`,
    onOpenExternal: openExternalLink,
  });
  previewHandle = preview;

  const isPathUnderDir = (dir: string | null, filePath: string): boolean => {
    if (!dir) {
      return false;
    }
    const base = normalizePathKey(dir);
    const target = normalizePathKey(filePath);
    return target === base || target.startsWith(`${base}/`);
  };

  interface ResolvedCompareContext {
    readonly heading: string;
    readonly before: string;
    readonly after: string;
    readonly showRevert: boolean;
    readonly canRevert: boolean;
  }

  const getCompareContext = (tab: DocumentTab | null): ResolvedCompareContext | null => {
    if (!tab) {
      return null;
    }
    const useExternal =
      externalCompareDocId === tab.id ||
      (tab.beforeContent == null &&
        tab.sessionId === null &&
        (tab.externalConflict !== null || tab.previousExternalContent !== null));

    if (useExternal) {
      if (tab.externalConflict) {
        return {
          heading: "Your edits vs disk",
          before: tab.externalConflict.localContent,
          after: tab.externalConflict.diskContent,
          showRevert: false,
          canRevert: false,
        };
      }
      if (tab.previousExternalContent !== null) {
        return {
          heading: "Previous draft vs disk",
          before: tab.previousExternalContent,
          after: tab.content,
          showRevert: false,
          canRevert: false,
        };
      }
    }

    if (tab.beforeContent != null) {
      return {
        heading: "Baseline vs draft",
        before: tab.beforeContent,
        after: tab.content,
        showRevert: true,
        canRevert: !tab.readOnly && !tab.sessionFinished,
      };
    }

    return null;
  };

  const ensureSessionBaseline = async (tab: DocumentTab): Promise<string | null> => {
    if (tab.beforeContent != null) {
      return tab.beforeContent;
    }
    if (tab.sessionId === null || tab.voiceProject === null) {
      return null;
    }
    const beforePath =
      tab.beforePath ?? tab.path.replace(/\/after\.md$/, "/before.md");
    try {
      const opened = await client.openFile({
        path: beforePath,
        voiceProject: tab.voiceProject,
      });
      if (destroyed) {
        return null;
      }
      tabManager.setBeforeContent(tab.id, opened.content);
      return opened.content;
    } catch {
      return null;
    }
  };

  const refreshCompareView = async (
    precomputed?: DiffHunksResult | null,
  ): Promise<boolean> => {
    if (destroyed || !compareHandle) {
      return false;
    }
    const active = tabManager.getActiveTab();
    if (!active) {
      return false;
    }
    if (
      active.beforeContent == null &&
      active.sessionId !== null &&
      active.voiceProject !== null &&
      externalCompareDocId !== active.id
    ) {
      await ensureSessionBaseline(active);
      if (destroyed || tabManager.getActiveTabId() !== active.id) {
        return false;
      }
    }
    const ctx = getCompareContext(active);
    if (!ctx) {
      return false;
    }

    if (precomputed) {
      compareHandle.update({
        heading: ctx.heading,
        before: ctx.before,
        after: ctx.after,
        showRevert: ctx.showRevert,
        canRevert: ctx.canRevert,
        diff: precomputed,
        busy: compareBusy,
      });
      return true;
    }

    const seq = ++compareDiffSeq;
    const expectedDocId = active.id;
    const expectedGen = active.generation;

    compareHandle.update({
      heading: ctx.heading,
      before: ctx.before,
      after: ctx.after,
      showRevert: ctx.showRevert,
      canRevert: ctx.canRevert,
      diff: null,
      busy: compareBusy,
    });

    try {
      const diff = await client.diffHunks({
        before: ctx.before,
        after: ctx.after,
      });
      if (destroyed || seq !== compareDiffSeq) {
        return false;
      }
      const liveTab = tabManager.getActiveTab();
      if (!liveTab || liveTab.id !== expectedDocId || liveTab.generation !== expectedGen) {
        return false;
      }
      const liveCtx = getCompareContext(liveTab);
      if (!liveCtx) {
        return false;
      }
      compareHandle.update({
        heading: liveCtx.heading,
        before: liveCtx.before,
        after: liveCtx.after,
        showRevert: liveCtx.showRevert,
        canRevert: liveCtx.canRevert,
        diff,
        busy: compareBusy,
      });
      return true;
    } catch (error) {
      if (!destroyed && seq === compareDiffSeq) {
        setStatus(formatIpcError(error, active.title));
      }
      return false;
    }
  };

  const revertCompareHunk = async (index: number): Promise<boolean> => {
    if (destroyed || viewMode !== "compare" || compareBusy) {
      return false;
    }
    const active = tabManager.getActiveTab();
    const ctx = getCompareContext(active);
    if (!active || !ctx || !ctx.canRevert || active.readOnly || active.sessionFinished) {
      restoreDocumentFocus();
      return false;
    }

    const expectedDocId = active.id;
    const expectedGen = active.generation;
    compareBusy = true;
    try {
      const result = await client.revertHunk({
        before: ctx.before,
        after: ctx.after,
        index,
      });
      if (destroyed) {
        return false;
      }
      const liveTab = tabManager.getActiveTab();
      if (
        !liveTab ||
        liveTab.id !== expectedDocId ||
        liveTab.generation !== expectedGen ||
        liveTab.readOnly ||
        liveTab.sessionFinished
      ) {
        return false;
      }
      applyingCompareRevert = true;
      try {
        editor.setValue(result.content, { isolateUndo: true });
      } finally {
        applyingCompareRevert = false;
      }
      compareBusy = false;
      await refreshCompareView({
        hunks: result.hunks,
        beforeWords: result.beforeWords,
        afterWords: result.afterWords,
        wordDelta: result.wordDelta,
      });
      setStatus(`Reverted hunk ${index + 1}`);
      restoreDocumentFocus();
      return true;
    } catch (error) {
      compareBusy = false;
      if (!destroyed) {
        setStatus(formatIpcError(error, active.title));
        restoreDocumentFocus();
      }
      return false;
    } finally {
      compareBusy = false;
    }
  };

  const revertCompareToOriginal = async (): Promise<boolean> => {
    if (destroyed || viewMode !== "compare" || compareBusy) {
      return false;
    }
    const active = tabManager.getActiveTab();
    const ctx = getCompareContext(active);
    if (!active || !ctx || !ctx.canRevert || active.readOnly || active.sessionFinished) {
      restoreDocumentFocus();
      return false;
    }
    if (ctx.before === ctx.after) {
      restoreDocumentFocus();
      return false;
    }
    applyingCompareRevert = true;
    try {
      editor.setValue(ctx.before, { isolateUndo: true });
    } finally {
      applyingCompareRevert = false;
    }
    await refreshCompareView();
    setStatus("Reverted draft to original baseline");
    restoreDocumentFocus();
    return true;
  };

  const compareView = createCompareView({
    parent: comparePane,
    initialLayout: compareLayout,
    onLayoutChange: (next) => {
      compareLayout = next;
    },
    onRevertHunk: (index) => {
      void revertCompareHunk(index);
    },
    onRevertToOriginal: () => {
      void revertCompareToOriginal();
    },
  });
  compareHandle = compareView;

  const currentReferenceChoices = () => {
    const active = tabManager.getActiveTab();
    const workspacePaths = workspaceFiles.map((node) => node.absPath);
    const voiceReferencePaths: string[] = [];
    if (voiceProject !== null) {
      const base = normalizePathKey(voiceProject);
      for (const name of ["STYLE.md", "AUDIENCE.md"]) {
        const candidate = `${base}/${name}`;
        if (
          workspacePaths.some((p) => normalizePathKey(p) === candidate) ||
          (referenceSource?.kind === "file" &&
            normalizePathKey(referenceSource.path) === candidate)
        ) {
          voiceReferencePaths.push(candidate);
        }
      }
    }
    return buildReferenceChoices({
      isSession: Boolean(active && active.sessionId !== null),
      activePath: active?.path ?? null,
      workspacePaths,
      voiceProject,
      ...(voiceReferencePaths.length > 0 ? { voiceReferencePaths } : {}),
      currentSource: referenceSource,
    });
  };

  const syncReferencePaneUi = () => {
    if (!referenceHandle) {
      return;
    }
    const active = tabManager.getActiveTab();
    if (referenceSource?.kind === "sessionOriginal") {
      if (active && active.sessionId !== null) {
        referenceTitle = "Original (before.md)";
        referenceContent = active.beforeContent ?? "";
        referenceError = null;
      } else if (referenceOpen) {
        referenceContent = "";
        referenceTitle = "";
      }
    }
    referenceHandle.update({
      source: referenceSource,
      title: referenceTitle,
      content: referenceContent,
      choices: currentReferenceChoices(),
      mode: referenceMode,
      error: referenceError,
    });
  };

  const setReferenceSource = async (source: ReferenceSource): Promise<boolean> => {
    const seq = ++referenceRequestSeq;
    referenceSource = source;
    referenceError = null;

    if (source.kind === "sessionOriginal") {
      const active = tabManager.getActiveTab();
      if (!active || active.sessionId === null) {
        referenceTitle = "Original (before.md)";
        referenceContent = "";
        referenceError = "No active edit session baseline";
        syncReferencePaneUi();
        return false;
      }
      const baseline = await ensureSessionBaseline(active);
      if (destroyed || seq !== referenceRequestSeq) {
        return false;
      }
      referenceTitle = "Original (before.md)";
      referenceContent = baseline ?? "";
      referenceOpen = true;
      splitHandle.setSecondaryVisible(true);
      toolbar.setActive("toggle-reference", true);
      syncReferencePaneUi();
      return true;
    }

    const inVoice = isPathUnderDir(voiceProject, source.path);
    const inWorkspace = isPathUnderDir(workspaceRoot, source.path);
    try {
      const opened = await client.openFile({
        path: source.path,
        ...(inWorkspace && workspaceRoot !== null ? { workspaceRoot } : {}),
        ...(voiceProject !== null ? { voiceProject } : {}),
      });
      if (destroyed || seq !== referenceRequestSeq) {
        return false;
      }
      referenceSource = { kind: "file", path: opened.path };
      referenceTitle = opened.name;
      referenceContent = opened.content;
      referenceError = null;
      referenceOpen = true;
      splitHandle.setSecondaryVisible(true);
      toolbar.setActive("toggle-reference", true);
      syncReferencePaneUi();
      return true;
    } catch (error) {
      if (destroyed || seq !== referenceRequestSeq) {
        return false;
      }
      const label = inVoice ? basenameOf(source.path) : source.path;
      const msg = formatIpcError(error, label);
      referenceTitle = basenameOf(source.path);
      referenceContent = "";
      referenceError = `Cannot read reference: ${msg}`;
      setStatus(referenceError);
      syncReferencePaneUi();
      return false;
    }
  };

  const toggleReferenceSplit = async (forceOpen?: boolean): Promise<boolean> => {
    const nextOpen = forceOpen ?? !referenceOpen;
    if (!nextOpen) {
      referenceOpen = false;
      splitHandle.setSecondaryVisible(false);
      toolbar.setActive("toggle-reference", false);
      restoreDocumentFocus();
      return false;
    }

    referenceOpen = true;
    splitHandle.setSecondaryVisible(true);
    toolbar.setActive("toggle-reference", true);

    if (referenceSource === null) {
      const active = tabManager.getActiveTab();
      if (active) {
        const availablePaths = workspaceFiles.map((node) => node.absPath);
        const styleBase = voiceProject ?? workspaceRoot;
        const stylePath = styleBase
          ? `${normalizePathKey(styleBase)}/STYLE.md`
          : null;
        const defaultSrc = selectDefaultReferenceSource({
          isSession: active.sessionId !== null,
          activePath: active.path,
          availablePaths,
          stylePath,
        });
        if (defaultSrc) {
          await setReferenceSource(defaultSrc);
          return true;
        }
      }
    } else if (referenceSource.kind === "sessionOriginal") {
      await setReferenceSource(referenceSource);
      return true;
    }

    syncReferencePaneUi();
    return true;
  };

  const referencePane = createReferencePane({
    parent: splitHandle.secondaryPanel,
    initialMode: referenceMode,
    onSelectSource: (source) => {
      void setReferenceSource(source);
    },
    onToggleMode: (mode) => {
      referenceMode = mode;
    },
    onEditInTab: (path) => {
      void openFile(path);
    },
    onClose: () => {
      void toggleReferenceSplit(false);
    },
    onOpenExternal: openExternalLink,
  });
  referenceHandle = referencePane;

  const restoreDocumentFocus = () => {
    if (destroyed) {
      return;
    }
    if (viewMode === "compare") {
      compareView.focus();
    } else if (viewMode === "preview") {
      preview.focus();
    } else {
      editor.focus();
    }
  };

  const hasDirtyDiskTabs = () =>
    tabManager.list().some((tab) => tab.backedByDisk && !tab.readOnly && tab.dirty);

  const flushAutosave = async (
    reason: FlushReason = "manual",
  ): Promise<FlushReport | null> => {
    try {
      const report = await client.flushAutosave({ reason });
      if (!isValidFlushReport(report)) {
        return null;
      }
      if (report.blockedClose) {
        setStatus("Unsaved changes or conflict blocked close; recovery copy saved");
      }
      return report;
    } catch {
      return null;
    }
  };

  const setAutosaveEnabled = async (
    enabled: boolean,
    persist = true,
  ): Promise<boolean> => {
    try {
      const result = await client.setAutosaveEnabled({ enabled });
      autosaveEnabled = typeof result === "boolean" ? result : enabled;
      setStatus(
        autosaveEnabled
          ? "Auto-save files enabled"
          : "Auto-save files paused (recovery copies active)",
      );
      syncStatusBar();
      viewSettingsDialogHandle?.update(getCurrentUiPrefs());
      if (persist) {
        persistUiPrefs({ autosave_workspace_files: autosaveEnabled });
      }
      return autosaveEnabled;
    } catch {
      autosaveEnabled = enabled;
      syncStatusBar();
      viewSettingsDialogHandle?.update(getCurrentUiPrefs());
      if (persist) {
        persistUiPrefs({ autosave_workspace_files: autosaveEnabled });
      }
      return enabled;
    }
  };

  const rulesChecksDialog = createRulesChecksDialog(shell, {
    onRuleDecide: async (decision) => {
      if (destroyed || voiceProject === null || rulesDeciding) {
        return;
      }
      rulesDeciding = true;
      rulesError = null;
      syncRulesChecksModal();
      try {
        await client.rulesDecide({
          project: voiceProject,
          action: decision.action,
          ruleId: decision.ruleId,
          ...(decision.section !== undefined ? { section: decision.section } : {}),
          ...(decision.global !== undefined ? { global: decision.global } : {}),
        });
        if (destroyed) {
          return;
        }
        rulesNeedRebuild = true;
        const verb =
          decision.action === "confirm"
            ? "Confirmed"
            : decision.action === "retire"
              ? "Retired"
              : "Rejected";
        const msg = `${verb} rule ${decision.ruleId}`;
        setStatus(msg);
        toasts.notify({
          id: "voice-decision",
          title: msg,
          description: "Rebuild the voice guide to apply this decision.",
          variant: "success",
          action: {
            label: "Rebuild",
            onAction: () => buildVoiceGuide(),
          },
        });
        await refreshRulesAndChecks();
      } catch (error) {
        if (!destroyed) {
          const msg = formatIpcError(error, decision.ruleId);
          rulesError = msg;
          setStatus(msg);
          toasts.notify({
            id: "voice-decision-error",
            title: msg,
            variant: "error",
          });
        }
      } finally {
        if (!destroyed) {
          rulesDeciding = false;
          syncRulesChecksModal();
        }
      }
    },
    onCheckDecide: async (decision) => {
      if (destroyed || voiceProject === null || rulesDeciding) {
        return;
      }
      rulesDeciding = true;
      rulesError = null;
      syncRulesChecksModal();
      try {
        await client.checksDecide({
          project: voiceProject,
          action: decision.action,
          target: decision.target,
          ...(decision.section !== undefined ? { section: decision.section } : {}),
          ...(decision.global !== undefined ? { global: decision.global } : {}),
        });
        if (destroyed) {
          return;
        }
        rulesNeedRebuild = true;
        const verb = decision.action === "confirm" ? "Confirmed" : "Rejected";
        const msg = `${verb} edit check`;
        setStatus(msg);
        toasts.notify({
          id: "voice-decision",
          title: msg,
          description: "Rebuild the voice guide to apply this decision.",
          variant: "success",
          action: {
            label: "Rebuild",
            onAction: () => buildVoiceGuide(),
          },
        });
        await refreshRulesAndChecks();
      } catch (error) {
        if (!destroyed) {
          const msg = formatIpcError(error, decision.target);
          rulesError = msg;
          setStatus(msg);
          toasts.notify({
            id: "voice-decision-error",
            title: msg,
            variant: "error",
          });
        }
      } finally {
        if (!destroyed) {
          rulesDeciding = false;
          syncRulesChecksModal();
        }
      }
    },
    onRebuild: async () => {
      await buildVoiceGuide();
      await refreshRulesAndChecks();
    },
    onDismiss: restoreDocumentFocus,
  });
  rulesChecksDialogHandle = rulesChecksDialog;

  const finishDialog = createFinishSessionDialog(shell, {
    onConfirm: async (payload) => {
      const result = await client.sessionFinish({
        project: payload.voiceProject,
        session: payload.sessionId,
        rebuild: payload.rebuild,
        promote: payload.promote,
        ...(payload.note.length > 0 ? { note: payload.note } : {}),
        ...(payload.check.length > 0 ? { checks: [payload.check] } : {}),
      });
      if (destroyed) {
        return;
      }

      const sessionTab = tabManager.findBySession(
        payload.voiceProject,
        payload.sessionId,
      );
      if (sessionTab) {
        tabManager.markSessionFinished(sessionTab.id);
        void client.unregisterDocument({ docId: sessionTab.id }).catch(() => {});
      }

      if (payload.rebuild || result.rebuilt) {
        tabManager.invalidateVoiceAnalysis();
        rulesNeedRebuild = false;
      }
      finishDialog.close();
      syncTabsUi();
      renderActiveTabInEditor();

      const learnedPath =
        typeof result.learnedPath === "string" ? result.learnedPath : null;
      const slug =
        learnedPath && learnedPath.startsWith("gold/")
          ? learnedPath.slice("gold/".length)
          : null;
      const promotedTier =
        typeof result.promotion?.tier === "string"
          ? result.promotion.tier
          : typeof result.tier === "string"
            ? result.tier
            : null;
      const warnings = Array.isArray(result.warnings) ? result.warnings : [];
      const summaryMsg =
        warnings.length > 0
          ? `Finished session ${payload.sessionId} (${warnings.join("; ")})`
          : promotedTier
            ? `Finished session ${payload.sessionId} (${promotedTier})`
            : `Finished session ${payload.sessionId}`;

      setStatus(summaryMsg);
      const canOfferPromote =
        result.origin === "ai-first" &&
        !payload.promote &&
        promotedTier !== "gold" &&
        slug !== null;

      toasts.notify({
        id: `session-finish-${payload.sessionId}`,
        title: summaryMsg,
        ...(learnedPath ? { description: `Saved to ${learnedPath}` } : {}),
        variant: warnings.length > 0 ? "warning" : "success",
        ...(canOfferPromote && slug
          ? {
              action: {
                label: "Promote to gold",
                onAction: async () => {
                  await promoteLearned(slug, false);
                },
              },
            }
          : {}),
      });

      void refreshRulesAndChecks();
      void refreshSidebarFromWatcher(false, true);
      if (payload.rebuild || result.rebuilt) {
        await judgeActiveTab();
      }
    },
    onJumpPlaceholder: () => {
      jumpNextPlaceholder();
    },
    onDismiss: restoreDocumentFocus,
  });
  finishDialogHandle = finishDialog;

  const conflictDialog = createExternalConflictDialog(shell, {
    onKeepMine: async (conflict) => {
      try {
        const result = await client.resolveExternalConflict({
          docId: conflict.docId,
          resolution: "keepMine",
        });
        const tab = tabManager.getTab(conflict.docId);
        if (tab) {
          if (result.saved) {
            tabManager.markSaved(tab.id, result.content ?? tab.content, result.sha256);
          } else {
            tabManager.acknowledgeExternalDiskHash(
              tab.id,
              result.sha256 || conflict.diskSha256,
            );
          }
          syncTabsUi();
          if (tabManager.getActiveTabId() === tab.id) {
            updateDocStatus(tab, tab.content);
          }
        }
        conflictDialog.close();
        setStatus(
          result.saved
            ? `Saved ${conflict.title}`
            : "Kept your edits. The next save will replace the disk copy.",
        );
      } catch (error) {
        setStatus(formatIpcError(error, conflict.title));
      }
    },
    onReloadFromDisk: async (conflict) => {
      try {
        const result = await client.resolveExternalConflict({
          docId: conflict.docId,
          resolution: "reloadFromDisk",
        });
        const nextContent =
          typeof result.content === "string" ? result.content : conflict.diskContent;
        const nextSha =
          typeof result.sha256 === "string" && result.sha256.length > 0
            ? result.sha256
            : conflict.diskSha256;
        tabManager.applyExternalReload(conflict.docId, nextContent, nextSha);
        lastSentContentByDoc.delete(conflict.docId);
        syncTabsUi();
        if (tabManager.getActiveTabId() === conflict.docId) {
          renderActiveTabInEditor();
          scheduleJudge();
        }
        conflictDialog.close();
        setStatus(`Reloaded ${conflict.title} from disk`);
      } catch (error) {
        setStatus(formatIpcError(error, conflict.title));
      }
    },
    onCompare: async (conflict) => {
      try {
        const result = await client.resolveExternalConflict({
          docId: conflict.docId,
          resolution: "compare",
        });
        return {
          localContent: result.localContent ?? conflict.localContent,
          diskContent: result.diskContent ?? conflict.diskContent,
        };
      } catch {
        return {
          localContent: conflict.localContent,
          diskContent: conflict.diskContent,
        };
      }
    },
    onDismiss: restoreDocumentFocus,
  });

  const collectOpenBuffersForSearch = (): Record<string, string | null> => {
    const encoder = new TextEncoder();
    const buffers: Record<string, string | null> = {};
    for (const tab of tabManager.list()) {
      let targetPath: string | null = null;
      if (tab.sessionId === null) {
        if (tab.backedByDisk) {
          targetPath = tab.path;
        }
      } else if (!tab.sessionFinished && tab.mirrorPath) {
        targetPath = tab.mirrorPath;
      }
      if (!targetPath) {
        continue;
      }
      const byteLength = encoder.encode(tab.content).length;
      buffers[targetPath] = byteLength <= MAX_SEARCH_FILE_BYTES ? tab.content : null;
    }
    return buffers;
  };

  const folderSearchDialog = createFolderSearchDialog(shell, {
    debounceMs: folderSearchDelayMs,
    onSearch: async (query, requestId) => {
      if (workspaceRoot === null) {
        return {
          requestId,
          query,
          matches: [],
          cancelled: false,
          truncated: false,
        };
      }
      return client.searchWorkspace({
        workspaceRoot,
        ...(voiceProject !== null ? { voiceProject } : {}),
        query,
        openBuffers: collectOpenBuffersForSearch(),
        requestId,
      });
    },
    onCancel: () => client.cancelWorkspaceSearch(),
    onSelectMatch: async (hit, query) => {
      const outcome = await openFile(hit.absPath);
      const active = tabManager.getActiveTab();
      if (!outcome || !active) {
        return statusMessage || "Could not open file";
      }
      const located = locateFolderMatch(active.content, query, hit);
      if (!located) {
        return "That match is no longer in the file.";
      }
      if (viewMode !== "write") {
        setViewMode("write");
      }
      editor.selectRange(located.from, located.to);
      editor.openSearch({
        query,
        replace: false,
        caseSensitive: false,
        wholeWord: false,
        notice: located.sameLine
          ? null
          : "File changed. Showing the closest match.",
      });
      return true;
    },
    onDismiss: restoreDocumentFocus,
  });

  const quickSwitcherDialog = createQuickSwitcherDialog(shell, {
    onSelect: async (item) => {
      if (item.target.kind === "file") {
        await openFile(item.target.absPath);
      } else {
        await openSession({
          voiceProject: item.target.voiceProject,
          sessionId: item.target.sessionId,
          afterPath: item.target.afterPath,
          ...(item.target.beforePath !== undefined
            ? { beforePath: item.target.beforePath }
            : {}),
          ...(item.target.origin !== undefined ? { origin: item.target.origin } : {}),
          ...(item.target.section !== undefined ? { section: item.target.section } : {}),
          ...(item.target.title !== undefined ? { title: item.target.title } : {}),
          ...(item.target.readOnly !== undefined ? { readOnly: item.target.readOnly } : {}),
        });
      }
    },
    onDismiss: restoreDocumentFocus,
  });

  const commandPaletteDialog = createCommandPaletteDialog(shell, {
    onDismiss: restoreDocumentFocus,
  });

  const closeSearchOverlays = () => {
    if (folderSearchDialog.isOpen()) {
      folderSearchDialog.close({ suppressDismiss: true });
    }
    if (quickSwitcherDialog.isOpen()) {
      quickSwitcherDialog.close({ suppressDismiss: true });
    }
    if (commandPaletteDialog.isOpen()) {
      commandPaletteDialog.close({ suppressDismiss: true });
    }
    if (viewSettingsDialogHandle?.isOpen()) {
      viewSettingsDialogHandle.close({ suppressDismiss: true });
    }
  };

  const openFind = (replace = false): boolean => {
    const active = tabManager.getActiveTab();
    if (!active) {
      return false;
    }
    closeSearchOverlays();
    if (viewMode !== "write") {
      setViewMode("write");
    }
    return editor.openSearch({ replace: replace && !active.readOnly });
  };

  const openFolderSearch = (): boolean => {
    if (workspaceRoot === null) {
      setStatus("Open a workspace folder to search across files");
      return false;
    }
    closeSearchOverlays();
    folderSearchDialog.open();
    return true;
  };

  const buildQuickSwitcherItems = (): QuickSwitcherItem[] => {
    const items: QuickSwitcherItem[] = [];
    const seenPaths = new Set<string>();

    // 1. Open tabs (most recent first, matching `editor/src/state/search_state.rs::open_quick`)
    const openTabs = [...tabManager.list()].reverse();
    for (const tab of openTabs) {
      if (tab.sessionId !== null) {
        continue;
      }
      const matchedNode = workspaceFiles.find((node) => node.absPath === tab.path);
      if (matchedNode) {
        seenPaths.add(matchedNode.absPath);
        items.push({
          id: matchedNode.relPath,
          title: tab.title,
          subtitle: matchedNode.relPath,
          target: { kind: "file", absPath: matchedNode.absPath },
        });
      } else if (tab.backedByDisk) {
        seenPaths.add(tab.path);
        items.push({
          id: tab.relPath ?? tab.path,
          title: tab.title,
          subtitle: tab.relPath ?? tab.path,
          target: { kind: "file", absPath: tab.path },
        });
      }
    }

    // 2. Edit sessions
    if (voiceProject !== null) {
      const voiceBase = voiceProject.replace(/\/+$/, "");
      for (const session of workspaceSessions) {
        const afterPath =
          session.afterPath ?? `${voiceBase}/${session.path}/after.md`;
        const beforePath =
          session.beforePath ?? `${voiceBase}/${session.path}/before.md`;
        items.push({
          id: `session:${session.id}`,
          title: session.sourceDraftName ?? session.id,
          subtitle: `session · ${session.status.toLowerCase()}`,
          target: {
            kind: "session",
            voiceProject,
            sessionId: session.id,
            afterPath,
            beforePath,
            origin: session.origin ?? null,
            section: session.section ?? null,
            title: session.sourceDraftName ?? session.id,
            readOnly: session.status === "finished",
          },
        });
      }
    }

    // 3. Remaining workspace files
    for (const node of workspaceFiles) {
      if (seenPaths.has(node.absPath)) {
        continue;
      }
      seenPaths.add(node.absPath);
      items.push({
        id: node.relPath,
        title: node.name,
        subtitle: node.relPath,
        target: { kind: "file", absPath: node.absPath },
      });
    }

    return items;
  };

  const openQuickSwitcher = (): boolean => {
    const items = buildQuickSwitcherItems();
    if (workspaceRoot === null && voiceProject === null && items.length === 0) {
      return false;
    }
    closeSearchOverlays();
    quickSwitcherDialog.open(items);
    return true;
  };

  const openVoiceDoc = (filename: string) => {
    if (voiceProject === null) {
      return;
    }
    const base = voiceProject.replace(/\/+$/, "");
    void openFile(`${base}/${filename}`);
  };

  const setThemeMode = (theme: ThemeMode, persist = true) => {
    themeMode = theme;
    syncAppearanceTokens();
    if (persist) {
      persistUiPrefs({ theme });
    }
  };

  const setFontChoice = (font: FontChoice, persist = true) => {
    fontChoice = font;
    syncAppearanceTokens();
    if (persist) {
      persistUiPrefs({ font_family: font });
    }
  };

  const setMeasurePreset = (measure: MeasurePreset, persist = true) => {
    measurePreset = measure;
    syncAppearanceTokens();
    if (persist) {
      persistUiPrefs({ measure });
    }
  };

  const setSpellcheckEnabled = (enabled: boolean, persist = true) => {
    spellcheckEnabled = enabled;
    editor.setSpellcheck(enabled);
    viewSettingsDialogHandle?.update(getCurrentUiPrefs());
    if (persist) {
      persistUiPrefs({ spellcheck: enabled });
    }
  };

  const setShowAllFiles = async (enabled: boolean, persist = true): Promise<void> => {
    showAllFiles = enabled;
    viewSettingsDialogHandle?.update(getCurrentUiPrefs());
    if (persist) {
      persistUiPrefs({ show_all_files: enabled });
    }
    if (workspaceRoot !== null) {
      await refreshSidebarFromWatcher(true, false);
    }
  };

  const adjustEditorFontSize = (delta: number) => {
    editorFontSize = clampFontSize(editorFontSize + delta);
    syncAppearanceTokens();
    persistUiPrefs({ font_size: editorFontSize });
  };

  const resetEditorFontSize = () => {
    editorFontSize = DEFAULT_FONT_SIZE;
    syncAppearanceTokens();
    persistUiPrefs({ font_size: editorFontSize });
  };

  const viewSettingsDialog = createViewSettingsDialog(shell, {
    onThemeChange: (theme) => setThemeMode(theme),
    onFontChange: (font) => setFontChoice(font),
    onFontSizeAdjust: (delta) => adjustEditorFontSize(delta),
    onFontSizeReset: () => resetEditorFontSize(),
    onMeasureChange: (measure) => setMeasurePreset(measure),
    onAutosaveToggle: (enabled) => {
      void setAutosaveEnabled(enabled);
    },
    onSpellcheckToggle: (enabled) => setSpellcheckEnabled(enabled),
    onShowAllFilesToggle: (enabled) => {
      void setShowAllFiles(enabled);
    },
    onDismiss: restoreDocumentFocus,
  });
  viewSettingsDialogHandle = viewSettingsDialog;

  const openViewSettings = () => {
    closeSearchOverlays();
    viewSettingsDialog.open(getCurrentUiPrefs());
  };

  const setFocusMode = (enabled: boolean) => {
    if (focusMode === enabled) {
      return;
    }
    focusMode = enabled;
    shell.dataset["focusMode"] = String(enabled);
    toolbarBar.hidden = enabled;
    statusBar.element.hidden = enabled;
    focusFooter.hidden = !enabled;
    if (enabled) {
      preFocusSidebar = sidebarVisible;
      preFocusInspector = inspectorVisible;
      setSidebarVisible(false, false);
      setInspectorVisible(false, false);
      syncStatusBar();
    } else {
      setSidebarVisible(preFocusSidebar, false);
      setInspectorVisible(preFocusInspector, false);
      restoreDocumentFocus();
    }
  };

  const buildPaletteCommands = (): PaletteCommandEntry[] => {
    const mod = platformModLabel();
    const active = tabManager.getActiveTab();
    const hasDoc = active !== null;
    const hasWorkspace = workspaceRoot !== null;
    const hasVoice = voiceProject !== null;
    const canSave = Boolean(active && !active.readOnly);
    const canReplace = Boolean(active && !active.readOnly);

    return [
      {
        id: "quick-switcher",
        name: "Go to File / Session",
        shortcut: `${mod}+P`,
        keywords: ["open", "switch", "file", "session"],
        enabled: hasWorkspace || hasVoice || buildQuickSwitcherItems().length > 0,
        keepsOverlayFocus: true,
        run: () => {
          openQuickSwitcher();
        },
      },
      {
        id: "folder-search",
        name: "Search in Workspace",
        shortcut: `${mod}+Shift+F`,
        keywords: ["find", "grep", "folder", "files"],
        enabled: hasWorkspace,
        keepsOverlayFocus: true,
        run: () => {
          openFolderSearch();
        },
      },
      {
        id: "find",
        name: "Find in File",
        shortcut: `${mod}+F`,
        keywords: ["search"],
        enabled: hasDoc,
        keepsOverlayFocus: true,
        run: () => {
          openFind(false);
        },
      },
      {
        id: "find-replace",
        name: "Find and Replace",
        shortcut: `${mod}+H`,
        keywords: ["search", "replace"],
        enabled: canReplace,
        keepsOverlayFocus: true,
        run: () => {
          openFind(true);
        },
      },
      {
        id: "save",
        name: "Save Now",
        shortcut: `${mod}+S`,
        enabled: canSave,
        run: async () => {
          await saveActiveTab();
        },
      },
      {
        id: "toggle-autosave",
        name: "Toggle Auto-save for Workspace Files",
        enabled: true,
        run: async () => {
          await setAutosaveEnabled(!autosaveEnabled);
        },
      },
      {
        id: "toggle-sidebar",
        name: "Toggle Sidebar",
        shortcut: `${mod}+Shift+B`,
        enabled: true,
        run: () => {
          setSidebarVisible(!sidebarVisible);
        },
      },
      {
        id: "toggle-inspector",
        name: "Toggle Right Inspector",
        shortcut: `${mod}+J`,
        keywords: ["voice", "inspector"],
        enabled: true,
        run: () => {
          setInspectorVisible(!inspectorVisible);
        },
      },
      {
        id: "toggle-focus",
        name: "Toggle Focus Mode",
        shortcut: "F11",
        enabled: true,
        run: () => {
          setFocusMode(!focusMode);
        },
      },
      {
        id: "mode-write",
        name: "Switch to Write",
        enabled: hasDoc,
        run: () => {
          setViewMode("write");
        },
      },
      {
        id: "mode-preview",
        name: "Switch to Preview",
        shortcut: `${mod}+Shift+V`,
        enabled: hasDoc,
        run: () => {
          setViewMode("preview");
        },
      },
      {
        id: "mode-compare",
        name: "Switch to Compare",
        shortcut: `${mod}+D`,
        keywords: ["diff", "hunks", "revert"],
        enabled: canCompareTab(active),
        run: async () => {
          await openCompare();
        },
      },
      {
        id: "toggle-reference",
        name: "Toggle Reference Split",
        shortcut: `${mod}+\\`,
        keywords: ["split", "side", "reference", "before"],
        enabled: true,
        run: async () => {
          await toggleReferenceSplit();
        },
      },
      {
        id: "toggle-voice-lens",
        name: "Toggle Voice Lens",
        shortcut: `${mod}+L`,
        enabled: hasDoc,
        run: () => {
          setVoiceLensEnabled(!voiceLensEnabled);
        },
      },
      {
        id: "next-placeholder",
        name: "Jump to Next Placeholder",
        shortcut: "F8",
        enabled: hasDoc,
        run: () => {
          jumpNextPlaceholder();
        },
      },
      {
        id: "finish-session",
        name: "Finish Edit Session",
        enabled: canFinishTab(active),
        keepsOverlayFocus: true,
        run: async () => {
          await openFinishSession();
        },
      },
      {
        id: "rebuild-voice",
        name: "Rebuild Voice Guide",
        enabled: hasVoice && !buildingVoice,
        run: async () => {
          await buildVoiceGuide();
        },
      },
      {
        id: "open-rules-checks",
        name: "Open Rules & Checks",
        keywords: ["rules", "checks", "studio"],
        enabled: hasVoice,
        keepsOverlayFocus: true,
        run: async () => {
          await openRulesChecks();
        },
      },
      {
        id: "open-style-md",
        name: "Open STYLE.md",
        enabled: hasVoice,
        run: () => {
          openVoiceDoc("STYLE.md");
        },
      },
      {
        id: "open-audience-md",
        name: "Open AUDIENCE.md",
        enabled: hasVoice,
        run: () => {
          openVoiceDoc("AUDIENCE.md");
        },
      },
      {
        id: "open-voice-guide-md",
        name: "Open voice-guide.md",
        enabled: hasVoice,
        run: () => {
          openVoiceDoc("voice-guide.md");
        },
      },
      {
        id: "open-view-settings",
        name: "Open View Settings",
        keywords: ["theme", "font", "measure", "width", "appearance", "preferences"],
        enabled: true,
        keepsOverlayFocus: true,
        run: () => {
          openViewSettings();
        },
      },
      {
        id: "theme-system",
        name: "Switch Theme to System",
        keywords: ["theme", "appearance", "auto"],
        enabled: true,
        run: () => {
          setThemeMode("system");
        },
      },
      {
        id: "theme-light",
        name: "Switch Theme to Light",
        keywords: ["theme", "appearance"],
        enabled: true,
        run: () => {
          setThemeMode("light");
        },
      },
      {
        id: "theme-dark",
        name: "Switch Theme to Dark",
        keywords: ["theme", "appearance"],
        enabled: true,
        run: () => {
          setThemeMode("dark");
        },
      },
      {
        id: "theme-paper",
        name: "Switch Theme to Paper",
        keywords: ["theme", "appearance", "warm", "sepia"],
        enabled: true,
        run: () => {
          setThemeMode("paper");
        },
      },
      {
        id: "font-sans",
        name: "Switch Font to Sans",
        keywords: ["font", "typography"],
        enabled: true,
        run: () => {
          setFontChoice("sans");
        },
      },
      {
        id: "font-serif",
        name: "Switch Font to Serif",
        keywords: ["font", "typography"],
        enabled: true,
        run: () => {
          setFontChoice("serif");
        },
      },
      {
        id: "font-mono",
        name: "Switch Font to Mono",
        keywords: ["font", "typography", "monospace"],
        enabled: true,
        run: () => {
          setFontChoice("mono");
        },
      },
      {
        id: "measure-narrow",
        name: "Column Width: Narrow",
        keywords: ["measure", "width", "column"],
        enabled: true,
        run: () => {
          setMeasurePreset("narrow");
        },
      },
      {
        id: "measure-medium",
        name: "Column Width: Medium",
        keywords: ["measure", "width", "column"],
        enabled: true,
        run: () => {
          setMeasurePreset("medium");
        },
      },
      {
        id: "measure-wide",
        name: "Column Width: Wide",
        keywords: ["measure", "width", "column"],
        enabled: true,
        run: () => {
          setMeasurePreset("wide");
        },
      },
      {
        id: "measure-full",
        name: "Column Width: Full",
        keywords: ["measure", "width", "column"],
        enabled: true,
        run: () => {
          setMeasurePreset("full");
        },
      },
      {
        id: "font-size-up",
        name: "Font Size Up",
        shortcut: `${mod}+=`,
        enabled: true,
        run: () => {
          adjustEditorFontSize(1);
        },
      },
      {
        id: "font-size-down",
        name: "Font Size Down",
        shortcut: `${mod}+-`,
        enabled: true,
        run: () => {
          adjustEditorFontSize(-1);
        },
      },
      {
        id: "font-size-reset",
        name: "Font Size Reset",
        shortcut: `${mod}+0`,
        enabled: true,
        run: () => {
          resetEditorFontSize();
        },
      },
    ];
  };

  const openCommandPalette = () => {
    closeSearchOverlays();
    commandPaletteDialog.open(buildPaletteCommands());
  };

  const refreshSidebarFromWatcher = async (treeChanged: boolean, voiceDataChanged: boolean) => {
    if (!workspaceRoot) {
      return;
    }
    try {
      const tree = await client.scanWorkspace({
        root: workspaceRoot,
        ...(voiceProject !== null ? { voiceProject } : {}),
        ...(showAllFiles ? { showAllFiles: true } : {}),
      });
      const sessions =
        voiceProject !== null && (voiceDataChanged || treeChanged)
          ? await client.sessionsList({ project: voiceProject })
          : workspaceSessions;
      if (destroyed) {
        return;
      }
      workspaceFiles = flattenWorkspaceFiles(tree.nodes);
      workspaceSessions = sessions;
      const { nodes, expanded } = buildSidebarTree(
        tree,
        sessions,
        voiceProject,
        treeActions,
        countPendingDecisions(cachedRules, cachedChecks),
      );
      treeHandle.setNodes(nodes, { expanded });
    } catch {
      // Watcher refresh is best-effort.
    }
  };

  const handleStudioEvent = (event: StudioEvent) => {
    if (destroyed) {
      return;
    }
    switch (event.kind) {
      case "saved": {
        const tab = tabManager.getTab(event.docId);
        if (!tab) {
          return;
        }
        const savedSnapshot = lastSentContentByDoc.get(event.docId) ?? tab.content;
        tabManager.markSaved(tab.id, savedSnapshot, event.sha256);
        syncTabsUi();
        if (tabManager.getActiveTabId() === tab.id) {
          updateDocStatus(tab, tab.content);
        }
        if (conflictDialog.getConflict()?.docId === tab.id) {
          conflictDialog.close();
        }
        setStatus(
          event.warning ? `Saved ${tab.title}. ${event.warning}` : `Saved ${tab.title}`,
        );
        break;
      }
      case "saveFailed": {
        const tab = tabManager.getTab(event.docId);
        if (!tab) {
          return;
        }
        const msg = formatIpcError(event.error, tab.title);
        tabManager.markSaveFailed(tab.id, msg);
        syncTabsUi();
        if (tabManager.getActiveTabId() === tab.id) {
          updateDocStatus(tab, tab.content);
        }
        setStatus(msg);
        toasts.notify({
          id: `save-failed-${tab.id}`,
          title: msg,
          variant: "error",
        });
        break;
      }
      case "recoveryWritten": {
        const tab = tabManager.getTab(event.docId);
        if (tab && tabManager.getActiveTabId() === tab.id) {
          setStatus(`Recovery copy saved for ${tab.title}`);
        }
        break;
      }
      case "recoveryFailed": {
        setStatus(`Recovery failed: ${event.message}`);
        break;
      }
      case "externalConflict": {
        const conflict = event.conflict;
        tabManager.setExternalConflict(conflict.docId, conflict);
        if (finishDialog.isOpen() && tabManager.getActiveTabId() === conflict.docId) {
          finishDialog.setExternalConflict(true);
        }
        syncTabsUi();
        conflictDialog.show(conflict);
        const msg = `Conflict: ${conflict.title} changed on disk`;
        setStatus(msg);
        toasts.notify({
          id: `conflict-${conflict.docId}`,
          title: msg,
          variant: "warning",
        });
        break;
      }
      case "conflictCleared": {
        tabManager.clearExternalConflict(event.docId);
        if (finishDialog.isOpen() && tabManager.getActiveTabId() === event.docId) {
          finishDialog.setExternalConflict(false);
        }
        if (conflictDialog.getConflict()?.docId === event.docId) {
          conflictDialog.close();
        }
        syncTabsUi();
        break;
      }
      case "cleanReload": {
        const tab = tabManager.getTab(event.docId);
        if (!tab) {
          return;
        }
        tabManager.applyExternalReload(
          tab.id,
          event.content,
          event.sha256,
          event.previousContent,
        );
        lastSentContentByDoc.delete(tab.id);
        syncTabsUi();
        if (tabManager.getActiveTabId() === tab.id) {
          renderActiveTabInEditor();
          scheduleJudge();
        }
        const msg = `${tab.title} updated on disk`;
        setStatus(msg);
        toasts.notify({
          id: `reload-${tab.id}`,
          title: msg,
          variant: "info",
          action: {
            label: "Compare",
            onAction: async () => {
              activateTab(tab.id, true);
              externalCompareDocId = tab.id;
              await openCompare();
            },
          },
        });
        break;
      }
      case "workspaceChanged": {
        if (event.voiceDataChanged) {
          tabManager.invalidateVoiceAnalysis();
          syncInspectorAndVoiceLens();
          scheduleJudge();
          void refreshRulesAndChecks();
        }
        if (event.treeChanged || event.voiceDataChanged) {
          void refreshSidebarFromWatcher(event.treeChanged, event.voiceDataChanged);
          if (referenceOpen && referenceSource?.kind === "file") {
            void setReferenceSource(referenceSource);
          }
        }
        break;
      }
    }
  };

  void client
    .onStudioEvent(handleStudioEvent)
    .then((unlisten) => {
      if (destroyed) {
        unlisten();
      } else {
        unlistenFns.push(unlisten);
      }
    })
    .catch(() => {});

  void client
    .onCloseBlocked((report) => {
      if (destroyed) {
        return;
      }
      if (report.blockedClose) {
        const msg = "Could not close: resolve unsaved changes or disk conflict first";
        setStatus(msg);
        toasts.notify({
          id: "close-blocked",
          title: msg,
          description: "Unsaved work was written to recovery. Quit anyway to close now.",
          variant: "warning",
          action: {
            label: "Quit anyway",
            onAction: () => {
              void client.closeWindow().catch(() => {});
            },
          },
        });
      }
    })
    .then((unlisten) => {
      if (destroyed) {
        unlisten();
      } else {
        unlistenFns.push(unlisten);
      }
    })
    .catch(() => {});

  const activateTab = (tabId: string, syncTabsWidget: boolean) => {
    const previous = tabManager.getActiveTab();
    if (previous && !previous.readOnly) {
      tabManager.updateContent(previous.id, editor.getValue());
      if (previous.backedByDisk && previous.dirty) {
        void flushAutosave("tabSwitch");
      }
    }
    const next = tabManager.select(tabId);
    if (!next) {
      return;
    }
    if (externalCompareDocId !== null && externalCompareDocId !== next.id) {
      externalCompareDocId = null;
    }
    if (syncTabsWidget) {
      tabsHandle.select(next.id);
    }
    renderActiveTabInEditor();
    if (referenceOpen && referenceSource?.kind === "sessionOriginal") {
      void setReferenceSource(referenceSource);
    }
    if (!tabManager.getActiveJudgeReport(voiceProject)) {
      scheduleJudge();
    }
  };

  const closeTab = (tabId: string, closeOpts?: { force?: boolean }): boolean => {
    const target = tabManager.getTab(tabId);
    if (!target) {
      return false;
    }
    if (target.dirty && !closeOpts?.force) {
      setStatus(`Unsaved changes in ${target.title}; save before closing`);
      return false;
    }
    const closed = tabManager.closeTab(tabId, closeOpts);
    if (!closed) {
      return false;
    }
    lastSentContentByDoc.delete(tabId);
    if (conflictDialog.getConflict()?.docId === tabId) {
      conflictDialog.close();
    }
    if (target.backedByDisk) {
      void client.unregisterDocument({ docId: tabId }).catch(() => {});
    }
    syncTabsUi();
    renderActiveTabInEditor();
    return true;
  };

  const loadWorkspace = async (
    root: string,
    loadOpts: LoadWorkspaceOptions = {},
  ): Promise<WorkspaceTreeResult> => {
    setStatus("Loading workspace…");
    let resolvedVoice: string | null = loadOpts.voiceProject ?? voiceProject;
    let resolvedVoiceName: string | null = null;

    if (!loadOpts.voiceProject) {
      const resolved = await client.resolveProject({ path: root });
      resolvedVoice = resolved.project;
      resolvedVoiceName = resolved.name ?? null;
    }

    const effectiveShowAll = loadOpts.showAllFiles ?? showAllFiles;
    const tree = await client.scanWorkspace({
      root,
      ...(resolvedVoice !== null ? { voiceProject: resolvedVoice } : {}),
      ...(loadOpts.showAllFiles !== undefined || effectiveShowAll
        ? { showAllFiles: effectiveShowAll }
        : {}),
    });

    workspaceRoot = tree.root;
    voiceProject = tree.voiceProject ?? resolvedVoice;

    let sessions: readonly SessionSummary[] = [];
    if (voiceProject !== null) {
      sessions = await client.sessionsList({ project: voiceProject });
    }

    workspaceFiles = flattenWorkspaceFiles(tree.nodes);
    workspaceSessions = sessions;

    const { nodes, expanded } = buildSidebarTree(
      tree,
      sessions,
      voiceProject,
      treeActions,
      countPendingDecisions(cachedRules, cachedChecks),
    );
    treeHandle.setNodes(nodes, { expanded });

    const folderName = tree.root.split("/").filter(Boolean).pop() ?? tree.root;
    sidebarHeader.textContent = resolvedVoiceName
      ? `${folderName} · ${resolvedVoiceName}`
      : folderName;

    void client
      .startWatching({
        workspaceRoot: tree.root,
        ...(voiceProject !== null ? { voiceProject } : {}),
      })
      .catch(() => {});
    void client.recordWorkspace({ path: tree.root }).catch(() => {});

    setStatus(
      voiceProject !== null
        ? `Workspace ready (${sessions.length} ${sessions.length === 1 ? "session" : "sessions"})`
        : "Workspace ready (plain Markdown)",
    );
    toolbar.setDisabled("rules-checks", voiceProject === null);
    syncInspectorAndVoiceLens();
    scheduleJudge();
    return tree;
  };

  const registerAndCheckRecovery = async (tab: DocumentTab): Promise<boolean> => {
    const isSession = tab.sessionId !== null && tab.voiceProject !== null;
    try {
      await client.registerDocument({
        docId: tab.id,
        path: tab.path,
        title: tab.title,
        content: tab.content,
        sha256: tab.diskSha256 ?? "",
        readOnly: tab.readOnly,
        ...(workspaceRoot !== null ? { workspaceRoot } : {}),
        ...(tab.voiceProject !== null ? { voiceProject: tab.voiceProject } : {}),
        ...(tab.sessionId !== null ? { sessionId: tab.sessionId } : {}),
        ...(tab.mirrorPath !== null ? { mirrorPath: tab.mirrorPath } : {}),
        ...(tab.mirrorExpectedSha256 !== null
          ? { mirrorExpectedSha256: tab.mirrorExpectedSha256 }
          : {}),
      });
    } catch {
      // Ignore registration failure outside Tauri runtime.
    }

    if (tab.readOnly) {
      return false;
    }

    try {
      const recovery = await client.checkRecovery({ path: tab.path, isSession });
      if (isValidRecoveryEntry(recovery) && recovery.content !== tab.content) {
        tabManager.updateContent(tab.id, recovery.content);
        lastSentContentByDoc.set(tab.id, recovery.content);
        syncTabsUi();
        if (tabManager.getActiveTabId() === tab.id) {
          renderActiveTabInEditor();
        }
        setStatus(`Recovered unsaved copy for ${tab.title}`);
        return true;
      }
    } catch {
      // Ignore recovery check failure outside Tauri runtime.
    }
    return false;
  };

  const openFile = async (path: string): Promise<OpenTabOutcome | null> => {
    const existing = tabManager.findByFilePath(path);
    if (existing) {
      activateTab(existing.id, true);
      return { tab: existing, action: "focused", notice: null };
    }

    try {
      // The voice project may be an ancestor of the workspace, so its docs are
      // outside the workspace root; only claim the root for files it contains.
      const opened = await client.openFile({
        path,
        ...(workspaceRoot !== null && isPathUnderDir(workspaceRoot, path)
          ? { workspaceRoot }
          : {}),
        ...(voiceProject !== null ? { voiceProject } : {}),
      });

      const outcome = tabManager.openFileTab({
        path: opened.path,
        title: opened.name,
        ...(opened.relPath !== undefined ? { relPath: opened.relPath } : {}),
        kind: opened.kind,
        readOnly: opened.readOnly,
        content: opened.content,
        sha256: opened.sha256,
      });

      syncTabsUi();
      renderActiveTabInEditor();
      const recovered = await registerAndCheckRecovery(outcome.tab);
      if (!recovered) {
        setStatus(
          opened.readOnly ? `Opened ${opened.name} (read-only)` : `Opened ${opened.name}`,
        );
      }
      scheduleJudge();
      return outcome;
    } catch (error) {
      setStatus(formatIpcError(error, path));
      return null;
    }
  };

  const openSession = async (
    sessionOpts: OpenSessionOptions,
  ): Promise<OpenTabOutcome | null> => {
    const existing = tabManager.findBySession(
      sessionOpts.voiceProject,
      sessionOpts.sessionId,
    );
    if (existing) {
      activateTab(existing.id, true);
      return { tab: existing, action: "focused", notice: null };
    }

    try {
      const opened = await client.openFile({
        path: sessionOpts.afterPath,
        voiceProject: sessionOpts.voiceProject,
      });

      const resolvedBeforePath =
        sessionOpts.beforePath ?? opened.path.replace(/\/after\.md$/, "/before.md");
      let beforeContent: string | null = null;
      try {
        const beforeOpened = await client.openFile({
          path: resolvedBeforePath,
          voiceProject: sessionOpts.voiceProject,
        });
        beforeContent = beforeOpened.content;
      } catch {
        beforeContent = null;
      }

      // A linked draft is only writable while it still matches the session
      // baseline; otherwise the tab stays a session-local copy.
      let mirrorPath: string | null = sessionOpts.mirrorPath ?? null;
      let mirrorExpectedSha256: string | null = null;
      let mirrorNotice: string | null = null;
      if (
        mirrorPath !== null &&
        sessionOpts.readOnly !== true &&
        !tabManager.findByFilePath(mirrorPath)
      ) {
        try {
          const linked = await client.openFile({
            path: mirrorPath,
            ...(workspaceRoot !== null ? { workspaceRoot } : {}),
            voiceProject: sessionOpts.voiceProject,
          });
          if (beforeContent === null) {
            mirrorPath = null;
            mirrorNotice = "Session baseline is unavailable; editing the session copy.";
          } else if (
            normalizeNewlines(linked.content) === normalizeNewlines(beforeContent)
          ) {
            mirrorExpectedSha256 = linked.sha256;
          } else {
            mirrorPath = null;
            mirrorNotice =
              "Linked draft changed since the session started; editing the session copy.";
          }
        } catch {
          mirrorPath = null;
          mirrorNotice = "Linked draft could not be opened; editing the session copy.";
        }
      }

      const outcome = tabManager.openSessionTab({
        voiceProject: sessionOpts.voiceProject,
        sessionId: sessionOpts.sessionId,
        title: sessionOpts.title ?? opened.name,
        afterPath: opened.path,
        ...(sessionOpts.beforePath !== undefined
          ? { beforePath: sessionOpts.beforePath }
          : {}),
        beforeContent,
        ...(sessionOpts.origin !== undefined ? { sessionOrigin: sessionOpts.origin } : {}),
        ...(sessionOpts.section !== undefined ? { sessionSection: sessionOpts.section } : {}),
        content: opened.content,
        sha256: opened.sha256,
        readOnly: sessionOpts.readOnly ?? opened.readOnly,
        mirrorPath,
        ...(mirrorExpectedSha256 !== null ? { mirrorExpectedSha256 } : {}),
      });

      syncTabsUi();
      renderActiveTabInEditor();
      const recovered = await registerAndCheckRecovery(outcome.tab);
      if (!recovered) {
        setStatus(outcome.notice ?? mirrorNotice ?? `Opened session ${sessionOpts.sessionId}`);
      }
      scheduleJudge();
      return outcome;
    } catch (error) {
      setStatus(formatIpcError(error, sessionOpts.sessionId));
      return null;
    }
  };

  const saveActiveTab = async (
    saveOpts: SaveActiveTabOptions = {},
  ): Promise<boolean> => {
    const tab = tabManager.getActiveTab();
    if (!tab) {
      return false;
    }
    if (tab.readOnly) {
      setStatus("Read-only file cannot be saved");
      return false;
    }
    if (!tab.backedByDisk) {
      tabManager.markSaved(tab.id, tab.content, tab.diskSha256 ?? "");
      syncTabsUi();
      updateDocStatus(tab, tab.content);
      setStatus("Saved locally");
      return true;
    }

    const contentSnapshot = tab.content;
    setStatus(`Saving ${tab.title}…`);
    try {
      const saved = await client.saveFile({
        path: tab.path,
        content: contentSnapshot,
        ...(tab.diskSha256 ? { expectedSha256: tab.diskSha256 } : {}),
        ...(workspaceRoot !== null ? { workspaceRoot } : {}),
        ...(saveOpts.force ? { force: true } : {}),
      });
      tabManager.markSaved(tab.id, contentSnapshot, saved.sha256);
      if (conflictDialog.getConflict()?.docId === tab.id) {
        conflictDialog.close();
      }
      syncTabsUi();
      if (tabManager.getActiveTabId() === tab.id) {
        updateDocStatus(tab, tab.content);
      }
      setStatus(`Saved ${tab.title}`);
      return true;
    } catch (error) {
      const msg = formatIpcError(error, tab.title);
      tabManager.markSaveFailed(tab.id, msg);
      if (isStudioIpcError(error) && error.code === "conflict") {
        const conflict: ExternalConflictInfo = tab.externalConflict ?? {
          docId: tab.id,
          path: tab.path,
          title: tab.title,
          localContent: contentSnapshot,
          diskContent: tab.savedContent,
          expectedSha256: error.expectedSha256 ?? tab.diskSha256 ?? "",
          diskSha256: error.actualSha256 ?? "",
        };
        tabManager.setExternalConflict(tab.id, conflict);
        conflictDialog.show(conflict);
      }
      syncTabsUi();
      if (tabManager.getActiveTabId() === tab.id) {
        updateDocStatus(tab, tab.content);
      }
      setStatus(msg);
      return false;
    }
  };

  const loadPersistedState = async (): Promise<EditorStateStore | null> => {
    try {
      const store = await client.loadEditorState();
      if (destroyed || !isValidEditorStateStore(store)) {
        return null;
      }
      const ui = sanitizeUiPrefs(store.ui);
      sidebarWidth = ui.sidebar_width;
      inspectorWidth = ui.inspector_width;
      themeMode = ui.theme;
      fontChoice = ui.font_family;
      editorFontSize = ui.font_size;
      measurePreset = ui.measure;
      showAllFiles = ui.show_all_files;
      spellcheckEnabled = ui.spellcheck;
      editor.setSpellcheck(ui.spellcheck);
      setSidebarVisible(ui.sidebar_open, false);
      setInspectorVisible(ui.inspector_open, false);
      setVoiceLensEnabled(ui.voice_lens, false);
      if (ui.autosave_workspace_files !== autosaveEnabled) {
        await setAutosaveEnabled(ui.autosave_workspace_files, false);
      }
      syncAppearanceTokens();
      return {
        ...store,
        ui,
      };
    } catch {
      return null;
    }
  };

  const resolveLaunchVoiceProject = async (
    ...hints: readonly (string | null | undefined)[]
  ): Promise<string | null> => {
    if (voiceProject !== null) {
      return voiceProject;
    }
    for (const hint of hints) {
      if (!hint) {
        continue;
      }
      const resolved = await client.resolveProject({ path: hint });
      if (resolved.project !== null) {
        return resolved.project;
      }
    }
    const resolved = await client.resolveProject();
    return resolved.project;
  };

  const openLaunchedSession = async (
    sessionId: string,
    mirrorDraft: string | null = null,
  ): Promise<void> => {
    const project = await resolveLaunchVoiceProject();
    if (project === null) {
      setStatus(
        `Cannot open session ${sessionId}: no Ghostless project found (pass --project)`,
      );
      return;
    }
    voiceProject = project;
    const sessions = await client.sessionsList({ project });
    const summary = sessions.find((session) => session.id === sessionId) ?? null;
    const root = project.replace(/\/+$/, "");
    await openSession({
      voiceProject: project,
      sessionId,
      afterPath: summary?.afterPath ?? `${root}/sessions/${sessionId}/after.md`,
      beforePath: summary?.beforePath ?? `${root}/sessions/${sessionId}/before.md`,
      title: summary?.sourceDraftName ?? sessionId,
      origin: summary?.origin ?? null,
      section: summary?.section ?? null,
      readOnly: summary?.status === "finished",
      mirrorPath: mirrorDraft,
    });
  };

  const startLaunchedSession = async (
    draft: string,
    startOpts: {
      readonly section?: string | null;
      readonly origin?: string | null;
      readonly sources?: readonly string[];
      readonly mirrorDraft?: string | null;
    } = {},
  ): Promise<void> => {
    const project = await resolveLaunchVoiceProject(draft);
    if (project === null) {
      setStatus(`Cannot start a session for ${draft}: no Ghostless project found`);
      await openFile(draft);
      return;
    }
    voiceProject = project;
    const origin = startOpts.origin === "writer-first" ? "writer-first" : "ai-first";
    const started = await client.sessionStart({
      project,
      draft,
      ...(startOpts.section ? { section: startOpts.section } : {}),
      origin,
      ...(startOpts.sources && startOpts.sources.length > 0
        ? { sources: startOpts.sources }
        : {}),
    });
    const sessionId = typeof started["id"] === "string" ? started["id"] : null;
    if (sessionId === null) {
      throw new Error(`ghostless start returned no session id for ${draft}`);
    }
    const relPath =
      typeof started["path"] === "string" && started["path"].length > 0
        ? started["path"].replace(/^\/+|\/+$/g, "")
        : `sessions/${sessionId}`;
    const root = project.replace(/\/+$/, "");
    await openSession({
      voiceProject: project,
      sessionId,
      afterPath: `${root}/${relPath}/after.md`,
      beforePath: `${root}/${relPath}/before.md`,
      title:
        typeof started["sourceDraftName"] === "string"
          ? started["sourceDraftName"]
          : basenameOf(draft),
      origin,
      ...(typeof started["section"] === "string" ? { section: started["section"] } : {}),
      readOnly: false,
      mirrorPath: startOpts.mirrorDraft ?? null,
    });
  };

  const bootstrapFromLaunch = async (): Promise<void> => {
    const persisted = await loadPersistedState();
    let launch: LaunchOptionsResult;
    try {
      launch = await client.getLaunchOptions();
    } catch {
      // Outside Tauri runtime (e.g. standalone Vite browser preview), stay in default state.
      return;
    }
    if (launch.project) {
      voiceProject = launch.project;
    }
    try {
      if (launch.target.kind === "folder") {
        await loadWorkspace(launch.target.folder, {
          ...(launch.project ? { voiceProject: launch.project } : {}),
        });
      } else if (launch.target.kind === "edit") {
        await startLaunchedSession(launch.target.draft, {
          section: launch.target.section ?? null,
          origin: launch.target.origin,
          sources: launch.target.sources,
          mirrorDraft: launch.target.draft,
        });
      } else if (launch.target.kind === "draft") {
        await startLaunchedSession(launch.target.draft, {
          mirrorDraft: launch.target.linkDraft ? launch.target.draft : null,
        });
      } else if (launch.target.kind === "session") {
        await openLaunchedSession(launch.target.sessionId, launch.target.linkDraft ?? null);
      } else if (
        launch.target.kind === "default" &&
        workspaceRoot === null &&
        persisted?.last_workspace
      ) {
        try {
          await loadWorkspace(persisted.last_workspace, {
            ...(launch.project ? { voiceProject: launch.project } : {}),
          });
        } catch {
          // Last workspace may no longer exist; stay in default state.
        }
      }
    } catch (error) {
      setStatus(formatIpcError(error, "launch target"));
    }
  };

  const applyViewModeVisibility = (mode: DocumentViewMode) => {
    const isWrite = mode === "write";
    const isPreview = mode === "preview";
    const isCompare = mode === "compare";
    editorPane.hidden = !isWrite;
    previewPane.hidden = !isPreview;
    comparePane.hidden = !isCompare;
    toolbar.setActive("toggle-preview", isPreview);
    toolbar.setActive("toggle-compare", isCompare);
  };

  const openCompare = async (): Promise<boolean> => {
    const active = tabManager.getActiveTab();
    if (!active || !canCompareTab(active)) {
      setStatus("Compare is available for edit sessions or external changes");
      return false;
    }
    if (viewMode === "write" && !active.readOnly) {
      tabManager.updateContent(active.id, editor.getValue());
    }
    if (editor.isSearchOpen()) {
      editor.closeSearch();
    }
    viewMode = "compare";
    applyViewModeVisibility("compare");
    updateDocStatus(active, active.content);
    const ok = await refreshCompareView();
    if (!ok && viewMode === "compare" && !getCompareContext(tabManager.getActiveTab())) {
      viewMode = "write";
      applyViewModeVisibility("write");
      updateDocStatus(active, active.content);
      restoreDocumentFocus();
      return false;
    }
    restoreDocumentFocus();
    return true;
  };

  const setViewMode = (mode: DocumentViewMode) => {
    if (mode === "compare") {
      void openCompare();
      return;
    }
    if (viewMode === mode) {
      return;
    }
    const active = tabManager.getActiveTab();
    if (viewMode === "write" && active && !active.readOnly) {
      tabManager.updateContent(active.id, editor.getValue());
    }
    if (viewMode === "compare") {
      externalCompareDocId = null;
    }
    viewMode = mode;
    applyViewModeVisibility(mode);
    if (active) {
      if (mode === "preview") {
        preview.update(active.content);
      }
      updateDocStatus(active, active.content);
    }
    restoreDocumentFocus();
  };

  const setSidebarVisible = (visible: boolean, persist = true) => {
    sidebarVisible = visible;
    sidebar.hidden = !visible;
    toolbar.setActive("toggle-sidebar", visible);
    if (persist) {
      persistUiPrefs({ sidebar_open: visible });
    }
  };

  const setInspectorVisible = (visible: boolean, persist = true) => {
    inspectorVisible = visible;
    inspector.setVisible(visible);
    toolbar.setActive("toggle-inspector", visible);
    if (persist) {
      persistUiPrefs({ inspector_open: visible });
    }
  };

  const setVoiceLensEnabled = (enabled: boolean, persist = true) => {
    voiceLensEnabled = enabled;
    syncInspectorAndVoiceLens();
    if (persist) {
      persistUiPrefs({ voice_lens: enabled });
    }
  };

  const onWindowBlur = () => {
    if (hasDirtyDiskTabs()) {
      void flushAutosave("focusLoss");
    }
  };

  const onBeforeUnload = () => {
    if (hasDirtyDiskTabs()) {
      void flushAutosave("closeRequested");
    }
  };

  window.addEventListener("blur", onWindowBlur);
  window.addEventListener("beforeunload", onBeforeUnload);

  const onKeyDown = (event: KeyboardEvent) => {
    if (isComposing(event)) {
      return;
    }
    const isMod = event.metaKey || event.ctrlKey;
    const keyLower = event.key.toLowerCase();

    if (isMod && event.shiftKey && !event.altKey && keyLower === "p") {
      event.preventDefault();
      openCommandPalette();
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && keyLower === "p") {
      event.preventDefault();
      openQuickSwitcher();
      return;
    }
    if (isMod && event.shiftKey && !event.altKey && keyLower === "f") {
      event.preventDefault();
      openFolderSearch();
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && keyLower === "f") {
      event.preventDefault();
      openFind(false);
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && keyLower === "h") {
      event.preventDefault();
      openFind(true);
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && keyLower === "s") {
      event.preventDefault();
      void saveActiveTab();
      return;
    }
    if (isMod && event.shiftKey && !event.altKey && keyLower === "b") {
      event.preventDefault();
      setSidebarVisible(!sidebarVisible);
      return;
    }
    if (isMod && event.shiftKey && !event.altKey && keyLower === "v") {
      event.preventDefault();
      setViewMode(viewMode === "preview" ? "write" : "preview");
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && keyLower === "d") {
      event.preventDefault();
      if (viewMode === "compare") {
        setViewMode("write");
      } else {
        void openCompare();
      }
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && event.key === "\\") {
      event.preventDefault();
      void toggleReferenceSplit();
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && keyLower === "j") {
      event.preventDefault();
      setInspectorVisible(!inspectorVisible);
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && keyLower === "l") {
      event.preventDefault();
      setVoiceLensEnabled(!voiceLensEnabled);
      return;
    }
    if (
      event.key === "Escape" &&
      focusMode &&
      !viewSettingsDialog.isOpen() &&
      !commandPaletteDialog.isOpen() &&
      !quickSwitcherDialog.isOpen() &&
      !folderSearchDialog.isOpen() &&
      !rulesChecksDialog.isOpen() &&
      !finishDialog.isOpen() &&
      !conflictDialog.isOpen() &&
      !editor.isSearchOpen()
    ) {
      event.preventDefault();
      setFocusMode(false);
      return;
    }
    if (
      event.key === "F11" ||
      (isMod && event.shiftKey && !event.altKey && event.key === "Enter")
    ) {
      event.preventDefault();
      setFocusMode(!focusMode);
      return;
    }
    if (isMod && !event.altKey && (event.key === "=" || event.key === "+")) {
      event.preventDefault();
      adjustEditorFontSize(1);
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && event.key === "-") {
      event.preventDefault();
      adjustEditorFontSize(-1);
      return;
    }
    if (isMod && !event.shiftKey && !event.altKey && event.key === "0") {
      event.preventDefault();
      resetEditorFontSize();
      return;
    }
    if (
      event.key === "F8" ||
      (isMod && event.shiftKey && !event.altKey && (event.key === "." || event.key === ">"))
    ) {
      event.preventDefault();
      jumpNextPlaceholder();
    }
  };
  shell.addEventListener("keydown", onKeyDown);

  setStatus("Ready");
  updateDocStatus(firstTab, firstTab.content);
  updateCursorStatus(editor.getCursor());
  saveBtn.setDisabled(firstTab.readOnly);
  toolbar.setDisabled("toggle-compare", !canCompareTab(firstTab));
  syncInspectorAndVoiceLens();
  syncReferencePaneUi();

  return {
    root: shell,
    editor,
    preview,
    compare: compareView,
    reference: referencePane,
    split: splitHandle,
    inspector,
    conflictDialog,
    rulesChecksDialog,
    finishDialog,
    folderSearchDialog,
    quickSwitcherDialog,
    commandPaletteDialog,
    viewSettingsDialog,
    toasts,
    statusBar,
    getActiveTabId() {
      return tabManager.getActiveTabId();
    },
    getActiveTab() {
      return tabManager.getActiveTab();
    },
    getTabs() {
      return tabManager.list();
    },
    selectTab(tabId: string) {
      activateTab(tabId, true);
    },
    closeTab,
    loadWorkspace,
    openFile,
    openSession,
    saveActiveTab,
    flushAutosave,
    setAutosaveEnabled,
    judgeActiveTab,
    jumpNextPlaceholder,
    openFind,
    openFolderSearch,
    openQuickSwitcher,
    openCommandPalette,
    openViewSettings,
    openRulesChecks,
    openFinishSession,
    promoteLearned,
    saveVoiceNote,
    bootstrapFromLaunch,
    getViewMode() {
      return viewMode;
    },
    setViewMode,
    openCompare,
    getCompareLayout() {
      return compareLayout;
    },
    setCompareLayout(layout: CompareLayout) {
      compareLayout = layout;
      compareView.setLayout(layout);
    },
    revertCompareHunk,
    revertCompareToOriginal,
    isReferenceOpen() {
      return referenceOpen;
    },
    toggleReferenceSplit,
    setReferenceSource,
    getReferenceMode() {
      return referenceMode;
    },
    setReferenceMode(mode: ReferenceRenderMode) {
      referenceMode = mode;
      referencePane.setMode(mode);
    },
    setSidebarVisible,
    isSidebarVisible() {
      return sidebarVisible;
    },
    setInspectorVisible,
    isInspectorVisible() {
      return inspectorVisible;
    },
    setVoiceLensEnabled,
    isVoiceLensEnabled() {
      return voiceLensEnabled;
    },
    isFocusMode() {
      return focusMode;
    },
    setFocusMode,
    getUiPrefs: getCurrentUiPrefs,
    setThemeMode: (theme: ThemeMode) => setThemeMode(theme),
    setFontChoice: (font: FontChoice) => setFontChoice(font),
    setMeasurePreset: (measure: MeasurePreset) => setMeasurePreset(measure),
    setSpellcheckEnabled: (enabled: boolean) => setSpellcheckEnabled(enabled),
    setShowAllFiles: (enabled: boolean) => setShowAllFiles(enabled),
    loadPersistedState,
    getEditorFontSize() {
      return editorFontSize;
    },
    adjustEditorFontSize,
    resetEditorFontSize,
    destroy() {
      destroyed = true;
      clearPendingJudgeTimer();
      window.removeEventListener("blur", onWindowBlur);
      window.removeEventListener("beforeunload", onBeforeUnload);
      shell.removeEventListener("keydown", onKeyDown);
      exitFocusBtn.removeEventListener("click", onExitFocusClick);
      for (const unlisten of unlistenFns.splice(0)) {
        unlisten();
      }
      if (workspaceRoot !== null || voiceProject !== null) {
        void client.stopWatching().catch(() => {});
      }
      viewSettingsDialog.destroy();
      commandPaletteDialog.destroy();
      quickSwitcherDialog.destroy();
      folderSearchDialog.destroy();
      finishDialog.destroy();
      rulesChecksDialog.destroy();
      conflictDialog.destroy();
      toasts.destroy();
      statusBar.destroy();
      inspector.destroy();
      referencePane.destroy();
      compareView.destroy();
      splitHandle.destroy();
      preview.destroy();
      editor.destroy();
      clearDocumentAppearanceTokens(document.documentElement);
      shell.remove();
    },
  };
}
