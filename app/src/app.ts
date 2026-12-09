import {
  countWords,
  createMarkdownEditor,
  type CursorPosition,
  type MarkdownEditorHandle,
} from "./editor/markdown-editor.ts";
import { createIpcClient, type IpcClient } from "./ipc.ts";
import {
  createUiButton,
  createUiScrollArea,
  createUiTabs,
  createUiToolbar,
  createUiTree,
  type UiTreeNode,
} from "./ui/index.ts";

export interface DocumentTab {
  readonly id: string;
  readonly title: string;
  readonly path: string;
  readonly readOnly?: boolean;
  content: string;
}

export interface MountAppOptions {
  ipc?: IpcClient;
  initialTabs?: readonly DocumentTab[];
}

export interface MountedApp {
  readonly root: HTMLElement;
  readonly editor: MarkdownEditorHandle;
  getActiveTabId(): string;
  selectTab(tabId: string): void;
  setSidebarVisible(visible: boolean): void;
  isSidebarVisible(): boolean;
  destroy(): void;
}

const DEFAULT_TABS: readonly DocumentTab[] = [
  {
    id: "draft.md",
    title: "draft.md",
    path: "drafts/draft.md",
    content: [
      "# Untitled Draft",
      "",
      "Write directly in Markdown. Workspace loading and live voice judging connect in the next Stage 2a milestone.",
      "",
    ].join("\n"),
  },
  {
    id: "voice-guide.md",
    title: "voice-guide.md",
    path: "voice/voice-guide.md",
    readOnly: true,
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
    children: [
      { id: "draft.md", label: "draft.md" },
    ],
  },
  {
    id: "sessions",
    label: "Edit Sessions",
    children: [
      { id: "sessions-empty", label: "No active sessions", disabled: true },
    ],
  },
  {
    id: "voice",
    label: "Voice Project",
    children: [
      { id: "voice-guide.md", label: "voice-guide.md" },
    ],
  },
];

export function mountApp(
  container: HTMLElement,
  options: MountAppOptions = {},
): MountedApp {
  const client = options.ipc ?? createIpcClient();
  const tabs: DocumentTab[] = (options.initialTabs ?? DEFAULT_TABS).map((tab) => ({
    ...tab,
  }));
  const firstTab = tabs[0];
  if (!firstTab) {
    throw new Error("mountApp requires at least one initial tab");
  }

  let activeTabId = firstTab.id;
  let sidebarVisible = true;
  let statusMessage = "Ready";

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
        id: "find",
        label: "Find",
        onClick: () => {
          editorHandle?.openSearch();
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
    className: "gl-toolbar-btn",
    onAction: () => {
      setStatus("Saved locally");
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
  sidebarHeader.textContent = "Workspace";

  const sidebarScroll = createUiScrollArea({
    ariaLabel: "Workspace files",
    className: "gl-sidebar-scroll",
  });

  const tabsHandle = createUiTabs({
    ariaLabel: "Open documents",
    defaultValue: activeTabId,
    tabClassName: "gl-tab-btn",
    tabs: tabs.map((tab) => ({ id: tab.id, label: tab.title })),
    onChange: (nextTabId) => {
      activateTab(nextTabId, false);
    },
  });

  const treeHandle = createUiTree({
    ariaLabel: "Workspace tree",
    className: "gl-sidebar-tree",
    nodes: PLACEHOLDER_TREE,
    defaultExpanded: ["workspace", "sessions", "voice"],
    defaultSelected: activeTabId,
    onSelect: (nodeId) => {
      if (tabs.some((tab) => tab.id === nodeId)) {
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

  tabsHandle.element.appendChild(editorPane);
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
    const mode = tab.readOnly ? "Read-only" : "Write";
    statusDocEl.textContent = `${tab.path} · ${mode}`;
    const words = countWords(content);
    statusWordsEl.textContent = `${words} ${words === 1 ? "word" : "words"}`;
  };

  const editor = createMarkdownEditor({
    parent: editorPane,
    doc: firstTab.content,
    readOnly: firstTab.readOnly ?? false,
    placeholderText: "Start writing…",
    ariaLabel: `${firstTab.title} Markdown editor`,
    onChange: (nextDoc) => {
      const current = tabs.find((t) => t.id === activeTabId);
      if (current) {
        current.content = nextDoc;
        updateDocStatus(current, nextDoc);
      }
    },
    onCursorChange: updateCursorStatus,
  });
  editorHandle = editor;

  const activateTab = (tabId: string, syncTabsWidget: boolean) => {
    const next = tabs.find((t) => t.id === tabId);
    if (!next) {
      return;
    }
    const previous = tabs.find((t) => t.id === activeTabId);
    if (previous) {
      previous.content = editor.getValue();
    }
    activeTabId = next.id;
    if (syncTabsWidget) {
      tabsHandle.select(next.id);
    }
    editor.setReadOnly(next.readOnly ?? false);
    editor.setValue(next.content);
    updateDocStatus(next, next.content);
    updateCursorStatus(editor.getCursor());
  };

  const setSidebarVisible = (visible: boolean) => {
    sidebarVisible = visible;
    sidebar.hidden = !visible;
    toolbar.setActive("toggle-sidebar", visible);
  };

  setStatus("Ready");
  updateDocStatus(firstTab, firstTab.content);
  updateCursorStatus(editor.getCursor());

  return {
    root: shell,
    editor,
    getActiveTabId() {
      return activeTabId;
    },
    selectTab(tabId: string) {
      activateTab(tabId, true);
    },
    setSidebarVisible,
    isSidebarVisible() {
      return sidebarVisible;
    },
    destroy() {
      editor.destroy();
      shell.remove();
    },
  };
}
