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
  createIpcClient,
  isStudioIpcError,
  type IpcClient,
  type SessionSummary,
  type WorkspaceTreeNode,
  type WorkspaceTreeResult,
} from "./ipc.ts";
import {
  TabManager,
  type DocumentTab,
  type InitialTabInput,
  type OpenTabOutcome,
} from "./tabs-state.ts";
import {
  createUiButton,
  createUiScrollArea,
  createUiTabs,
  createUiToolbar,
  createUiTree,
  type UiTabSpec,
  type UiTreeNode,
} from "./ui/index.ts";

export type { DocumentTab, InitialTabInput, OpenTabOutcome } from "./tabs-state.ts";

export interface LoadWorkspaceOptions {
  readonly voiceProject?: string;
  readonly showAllFiles?: boolean;
}

export interface OpenSessionOptions {
  readonly voiceProject: string;
  readonly sessionId: string;
  readonly afterPath: string;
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
  workspaceRoot?: string;
  voiceProject?: string;
}

export type DocumentViewMode = "write" | "preview";

export interface MountedApp {
  readonly root: HTMLElement;
  readonly editor: MarkdownEditorHandle;
  readonly preview: MarkdownPreviewHandle;
  getActiveTabId(): string | null;
  getActiveTab(): DocumentTab | null;
  getTabs(): readonly DocumentTab[];
  selectTab(tabId: string): void;
  closeTab(tabId: string, options?: { force?: boolean }): boolean;
  loadWorkspace(root: string, options?: LoadWorkspaceOptions): Promise<WorkspaceTreeResult>;
  openFile(path: string): Promise<OpenTabOutcome | null>;
  openSession(options: OpenSessionOptions): Promise<OpenTabOutcome | null>;
  saveActiveTab(options?: SaveActiveTabOptions): Promise<boolean>;
  bootstrapFromLaunch(): Promise<void>;
  getViewMode(): DocumentViewMode;
  setViewMode(mode: DocumentViewMode): void;
  setSidebarVisible(visible: boolean): void;
  isSidebarVisible(): boolean;
  destroy(): void;
}

type TreeNodeAction =
  | { readonly kind: "file"; readonly path: string }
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
    actions.set(guideId, { kind: "file", path: guidePath });
    sections.push({
      id: "section:voice",
      label: "Voice Project",
      children: [{ id: guideId, label: "voice-guide.md", badge: "RO" }],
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
  let sidebarVisible = true;
  let viewMode: DocumentViewMode = "write";
  let statusMessage = "Ready";
  let syncingEditor = false;
  const treeActions = new Map<string, TreeNodeAction>();

  const shell = document.createElement("div");
  shell.className = "gl-shell";
  shell.dataset["testid"] = "app-shell";

  // Top toolbar bar
  const toolbarBar = document.createElement("header");
  toolbarBar.className = "gl-toolbar-bar";

  const brand = document.createElement("span");
  brand.className = "gl-brand";
  brand.textContent = "Ghostless";

  const statusTextEl = document.createElement("span");
  statusTextEl.className = "gl-statusbar-item";
  statusTextEl.dataset["testid"] = "status-message";

  const statusDocEl = document.createElement("span");
  statusDocEl.className = "gl-statusbar-item";
  statusDocEl.dataset["testid"] = "status-doc";

  const statusCursorEl = document.createElement("span");
  statusCursorEl.className = "gl-statusbar-item";
  statusCursorEl.dataset["testid"] = "status-cursor";

  const statusWordsEl = document.createElement("span");
  statusWordsEl.className = "gl-statusbar-item";
  statusWordsEl.dataset["testid"] = "status-words";

  const setStatus = (msg: string) => {
    statusMessage = msg;
    statusTextEl.textContent = statusMessage;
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
        id: "find",
        label: "Find",
        onClick: () => {
          if (viewMode === "write") {
            editorHandle?.openSearch();
          }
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

  const syncTabsUi = () => {
    const active = tabManager.getActiveTab();
    tabsHandle.setTabs(toUiTabSpecs(tabManager.list()), active?.id ?? null);
    saveBtn.setDisabled(!active || active.readOnly);
  };

  let previewHandle: MarkdownPreviewHandle | null = null;

  const renderActiveTabInEditor = () => {
    const active = tabManager.getActiveTab();
    if (!active || !editorHandle) {
      return;
    }
    syncingEditor = true;
    try {
      editorHandle.setReadOnly(active.readOnly);
      if (editorHandle.getValue() !== active.content) {
        editorHandle.setValue(active.content);
      }
    } finally {
      syncingEditor = false;
    }
    if (viewMode === "preview") {
      previewHandle?.update(active.content);
    }
    updateDocStatus(active, active.content);
    updateCursorStatus(editorHandle.getCursor());
    saveBtn.setDisabled(active.readOnly);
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
      if (action?.kind === "file") {
        void openFile(action.path);
        return;
      }
      if (action?.kind === "session") {
        const afterPath =
          action.session.afterPath ??
          `${action.voiceProject.replace(/\/+$/, "")}/${action.session.path}/after.md`;
        void openSession({
          voiceProject: action.voiceProject,
          sessionId: action.session.id,
          afterPath,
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

  tabsHandle.element.appendChild(editorPane);
  tabsHandle.element.appendChild(previewPane);
  main.appendChild(tabsHandle.element);

  workspace.appendChild(sidebar);
  workspace.appendChild(main);

  // Status bar
  const statusBar = document.createElement("footer");
  statusBar.className = "gl-statusbar";
  statusBar.dataset["testid"] = "status-bar";
  statusBar.setAttribute("role", "status");

  const statusLeft = document.createElement("div");
  statusLeft.className = "gl-statusbar-group";
  statusLeft.appendChild(statusDocEl);
  statusLeft.appendChild(statusTextEl);

  const statusRight = document.createElement("div");
  statusRight.className = "gl-statusbar-group";
  statusRight.appendChild(statusCursorEl);
  statusRight.appendChild(statusWordsEl);

  statusBar.appendChild(statusLeft);
  statusBar.appendChild(statusRight);

  shell.appendChild(toolbarBar);
  shell.appendChild(workspace);
  shell.appendChild(statusBar);

  container.replaceChildren(shell);

  const updateCursorStatus = (cursor: CursorPosition) => {
    statusCursorEl.textContent = `Ln ${cursor.line}, Col ${cursor.col}`;
  };

  const updateDocStatus = (tab: DocumentTab, content: string) => {
    const mode =
      viewMode === "preview"
        ? "Preview"
        : tab.readOnly
          ? "Read-only"
          : tab.dirty
            ? "Modified"
            : "Write";
    const displayPath = tab.relPath ?? tab.path;
    const suffix = tab.sessionLocalOnly ? " · Session copy" : "";
    statusDocEl.textContent = `${displayPath} · ${mode}${suffix}`;
    const words = countWords(content);
    statusWordsEl.textContent = `${words} ${words === 1 ? "word" : "words"}`;
  };

  const editor = createMarkdownEditor({
    parent: editorPane,
    doc: firstTab.content,
    readOnly: firstTab.readOnly,
    placeholderText: "Start writing…",
    ariaLabel: `${firstTab.title} Markdown editor`,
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
        }
        updateDocStatus(current, nextDoc);
        if (wasDirty !== current.dirty) {
          syncTabsUi();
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
  });
  previewHandle = preview;

  const activateTab = (tabId: string, syncTabsWidget: boolean) => {
    const previous = tabManager.getActiveTab();
    if (previous && !previous.readOnly) {
      tabManager.updateContent(previous.id, editor.getValue());
    }
    const next = tabManager.select(tabId);
    if (!next) {
      return;
    }
    if (syncTabsWidget) {
      tabsHandle.select(next.id);
    }
    renderActiveTabInEditor();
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

    const tree = await client.scanWorkspace({
      root,
      ...(resolvedVoice !== null ? { voiceProject: resolvedVoice } : {}),
      ...(loadOpts.showAllFiles !== undefined
        ? { showAllFiles: loadOpts.showAllFiles }
        : {}),
    });

    workspaceRoot = tree.root;
    voiceProject = tree.voiceProject ?? resolvedVoice;

    let sessions: readonly SessionSummary[] = [];
    if (voiceProject !== null) {
      sessions = await client.sessionsList({ project: voiceProject });
    }

    const { nodes, expanded } = buildSidebarTree(tree, sessions, voiceProject, treeActions);
    treeHandle.setNodes(nodes, { expanded });

    const folderName = tree.root.split("/").filter(Boolean).pop() ?? tree.root;
    sidebarHeader.textContent = resolvedVoiceName
      ? `${folderName} · ${resolvedVoiceName}`
      : folderName;
    setStatus(
      voiceProject !== null
        ? `Workspace ready (${sessions.length} ${sessions.length === 1 ? "session" : "sessions"})`
        : "Workspace ready (plain Markdown)",
    );
    return tree;
  };

  const openFile = async (path: string): Promise<OpenTabOutcome | null> => {
    const existing = tabManager.findByFilePath(path);
    if (existing) {
      activateTab(existing.id, true);
      return { tab: existing, action: "focused", notice: null };
    }

    try {
      const opened = await client.openFile({
        path,
        ...(workspaceRoot !== null ? { workspaceRoot } : {}),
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
      setStatus(opened.readOnly ? `Opened ${opened.name} (read-only)` : `Opened ${opened.name}`);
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

      const outcome = tabManager.openSessionTab({
        voiceProject: sessionOpts.voiceProject,
        sessionId: sessionOpts.sessionId,
        title: sessionOpts.title ?? opened.name,
        afterPath: opened.path,
        content: opened.content,
        sha256: opened.sha256,
        readOnly: sessionOpts.readOnly ?? opened.readOnly,
        mirrorPath: sessionOpts.mirrorPath ?? null,
      });

      syncTabsUi();
      renderActiveTabInEditor();
      setStatus(outcome.notice ?? `Opened session ${sessionOpts.sessionId}`);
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
      syncTabsUi();
      if (tabManager.getActiveTabId() === tab.id) {
        updateDocStatus(tab, tab.content);
      }
      setStatus(`Saved ${tab.title}`);
      return true;
    } catch (error) {
      const msg = formatIpcError(error, tab.title);
      tabManager.markSaveFailed(tab.id, msg);
      syncTabsUi();
      if (tabManager.getActiveTabId() === tab.id) {
        updateDocStatus(tab, tab.content);
      }
      setStatus(msg);
      return false;
    }
  };

  const bootstrapFromLaunch = async (): Promise<void> => {
    try {
      const launch = await client.getLaunchOptions();
      if (launch.project) {
        voiceProject = launch.project;
      }
      if (launch.target.kind === "folder") {
        await loadWorkspace(launch.target.folder, {
          ...(launch.project ? { voiceProject: launch.project } : {}),
        });
      } else if (launch.target.kind === "draft" || launch.target.kind === "edit") {
        await openFile(launch.target.draft);
      }
    } catch {
      // Outside Tauri runtime (e.g. standalone Vite browser preview), stay in default state.
    }
  };

  const setViewMode = (mode: DocumentViewMode) => {
    if (viewMode === mode) {
      return;
    }
    const active = tabManager.getActiveTab();
    if (viewMode === "write" && active && !active.readOnly) {
      tabManager.updateContent(active.id, editor.getValue());
    }
    viewMode = mode;
    const isPreview = mode === "preview";
    editorPane.hidden = isPreview;
    previewPane.hidden = !isPreview;
    toolbar.setActive("toggle-preview", isPreview);
    if (active) {
      if (isPreview) {
        preview.update(active.content);
      }
      updateDocStatus(active, active.content);
    }
    if (isPreview) {
      preview.focus();
    } else {
      editor.focus();
    }
  };

  const setSidebarVisible = (visible: boolean) => {
    sidebarVisible = visible;
    sidebar.hidden = !visible;
    toolbar.setActive("toggle-sidebar", visible);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const isMod = event.metaKey || event.ctrlKey;
    if (isMod && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "s") {
      event.preventDefault();
      void saveActiveTab();
      return;
    }
    if (isMod && event.shiftKey && !event.altKey && event.key.toLowerCase() === "v") {
      event.preventDefault();
      setViewMode(viewMode === "preview" ? "write" : "preview");
    }
  };
  shell.addEventListener("keydown", onKeyDown);

  setStatus("Ready");
  updateDocStatus(firstTab, firstTab.content);
  updateCursorStatus(editor.getCursor());
  saveBtn.setDisabled(firstTab.readOnly);

  return {
    root: shell,
    editor,
    preview,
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
    bootstrapFromLaunch,
    getViewMode() {
      return viewMode;
    },
    setViewMode,
    setSidebarVisible,
    isSidebarVisible() {
      return sidebarVisible;
    },
    destroy() {
      shell.removeEventListener("keydown", onKeyDown);
      preview.destroy();
      editor.destroy();
      shell.remove();
    },
  };
}
