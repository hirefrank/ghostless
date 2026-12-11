import { markdown } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { readStyleNonce } from "../csp-nonce.ts";
import { normalizePathKey } from "../tabs-state.ts";
import { markdownDecorationsExtension } from "./markdown-decor.ts";
import {
  createMarkdownPreview,
  type MarkdownPreviewHandle,
} from "./markdown-preview.ts";

export type ReferenceSource =
  | { readonly kind: "sessionOriginal" }
  | { readonly kind: "file"; readonly path: string };

export type ReferenceRenderMode = "preview" | "source";

export interface ReferenceChoice {
  readonly key: string;
  readonly label: string;
  readonly source: ReferenceSource;
}

export interface DefaultReferenceSourceParams {
  readonly isSession: boolean;
  readonly activePath: string;
  readonly availablePaths: readonly string[];
  readonly stylePath?: string | null;
}

export interface ReferenceChoicesParams {
  readonly isSession: boolean;
  readonly activePath: string | null;
  readonly workspacePaths: readonly string[];
  readonly voiceProject?: string | null;
  readonly voiceReferencePaths?: readonly string[];
  readonly currentSource?: ReferenceSource | null;
}

export interface ReferencePaneState {
  readonly source: ReferenceSource | null;
  readonly title: string;
  readonly content: string;
  readonly choices: readonly ReferenceChoice[];
  readonly mode: ReferenceRenderMode;
  readonly error?: string | null;
}

export interface ReferencePaneOptions {
  readonly parent: HTMLElement;
  readonly initialMode?: ReferenceRenderMode;
  readonly onSelectSource: (source: ReferenceSource) => void;
  readonly onToggleMode: (mode: ReferenceRenderMode) => void;
  readonly onEditInTab: (path: string) => void;
  readonly onClose: () => void;
  readonly onOpenExternal?: (url: string) => void;
}

export interface ReferencePaneHandle {
  readonly element: HTMLElement;
  readonly preview: MarkdownPreviewHandle;
  readonly sourceEditor: EditorView;
  update(state: ReferencePaneState): void;
  getMode(): ReferenceRenderMode;
  setMode(mode: ReferenceRenderMode): void;
  focus(): void;
  destroy(): void;
}

const PREFERRED_SIBLINGS = [
  "questions.md",
  "skeleton.md",
  "pre-answers.md",
] as const;

export function parentDirectory(path: string): string {
  const normalized = normalizePathKey(path);
  const slash = normalized.lastIndexOf("/");
  if (slash <= 0) {
    return slash === 0 ? "/" : "";
  }
  return normalized.slice(0, slash);
}

export function basenameOf(path: string): string {
  const normalized = normalizePathKey(path);
  const slash = normalized.lastIndexOf("/");
  return slash === -1 ? normalized : normalized.slice(slash + 1);
}

export function referenceSourceKey(source: ReferenceSource): string {
  return source.kind === "sessionOriginal"
    ? "session:original"
    : `file:${normalizePathKey(source.path)}`;
}

export function sameReferenceSource(
  a: ReferenceSource | null,
  b: ReferenceSource | null,
): boolean {
  if (a === b) {
    return true;
  }
  if (!a || !b) {
    return false;
  }
  return referenceSourceKey(a) === referenceSourceKey(b);
}

/**
 * Choose a useful companion reference without selecting the active file itself,
 * mirroring `editor/src/ui/reference.rs::default_source`:
 * 1. Session original (`before.md`) for edit sessions
 * 2. Sibling `questions.md`, `skeleton.md`, or `pre-answers.md`
 * 3. Voice project `STYLE.md`
 */
export function selectDefaultReferenceSource(
  params: DefaultReferenceSourceParams,
): ReferenceSource | null {
  if (params.isSession) {
    return { kind: "sessionOriginal" };
  }

  const activeNorm = normalizePathKey(params.activePath);
  const dir = parentDirectory(activeNorm);
  const availableMap = new Map<string, string>();
  for (const p of params.availablePaths) {
    availableMap.set(normalizePathKey(p), p);
  }

  for (const name of PREFERRED_SIBLINGS) {
    const candidate = dir === "/" ? `/${name}` : dir ? `${dir}/${name}` : name;
    const normCandidate = normalizePathKey(candidate);
    if (normCandidate !== activeNorm) {
      const found = availableMap.get(normCandidate);
      if (found) {
        return { kind: "file", path: found };
      }
    }
  }

  if (params.stylePath) {
    const normStyle = normalizePathKey(params.stylePath);
    if (normStyle !== activeNorm && availableMap.has(normStyle)) {
      return { kind: "file", path: availableMap.get(normStyle)! };
    }
  }

  return null;
}

/**
 * Build the picker choices matching `editor/src/ui/reference.rs::build`:
 * Session original (when active tab is a session), sibling files in the active
 * file's folder, voice reference files (`STYLE.md`, `AUDIENCE.md`), and any
 * remaining workspace files (deduplicated).
 */
export function buildReferenceChoices(
  params: ReferenceChoicesParams,
): ReferenceChoice[] {
  const choices: ReferenceChoice[] = [];
  const seen = new Set<string>();

  const pushChoice = (label: string, source: ReferenceSource) => {
    const key = referenceSourceKey(source);
    if (seen.has(key)) {
      return;
    }
    seen.add(key);
    choices.push({ key, label, source });
  };

  if (params.isSession) {
    pushChoice("Original (before.md)", { kind: "sessionOriginal" });
  }

  const activeDir = params.activePath ? parentDirectory(params.activePath) : null;
  const siblings: string[] = [];
  const others: string[] = [];

  for (const path of params.workspacePaths) {
    if (activeDir !== null && parentDirectory(path) === activeDir) {
      siblings.push(path);
    } else {
      others.push(path);
    }
  }

  siblings.sort((a, b) => a.localeCompare(b));
  for (const path of siblings) {
    pushChoice(basenameOf(path), { kind: "file", path });
  }

  if (params.voiceReferencePaths) {
    for (const path of params.voiceReferencePaths) {
      pushChoice(basenameOf(path), { kind: "file", path });
    }
  } else if (params.voiceProject) {
    const base = normalizePathKey(params.voiceProject);
    for (const name of ["STYLE.md", "AUDIENCE.md"]) {
      const path = `${base}/${name}`;
      if (
        params.workspacePaths.some((p) => normalizePathKey(p) === path)
      ) {
        pushChoice(name, { kind: "file", path });
      }
    }
  }

  others.sort((a, b) => a.localeCompare(b));
  for (const path of others) {
    pushChoice(basenameOf(path), { kind: "file", path });
  }

  if (params.currentSource && params.currentSource.kind === "file") {
    pushChoice(basenameOf(params.currentSource.path), params.currentSource);
  }

  return choices;
}

/**
 * Reference Split pane rendered inside the right panel of UI SDK `Resizable`.
 *
 * Displays either a sanitized Markdown Preview (`createMarkdownPreview`) or
 * read-only CodeMirror 6 source (`EditorState.readOnly.of(true)` +
 * `EditorView.editable.of(false)`), matching `editor/src/ui/reference.rs` and
 * Plan Section 6.
 */
export function createReferencePane(
  options: ReferencePaneOptions,
): ReferencePaneHandle {
  let mode: ReferenceRenderMode = options.initialMode ?? "preview";
  let currentSource: ReferenceSource | null = null;
  let currentChoices: readonly ReferenceChoice[] = [];
  let destroyed = false;

  const root = document.createElement("aside");
  root.className = "gl-reference-pane";
  root.dataset["testid"] = "reference-pane";
  root.setAttribute("aria-label", "Reference split pane");

  const header = document.createElement("div");
  header.className = "gl-reference-header";
  header.dataset["testid"] = "reference-header";

  const picker = document.createElement("select");
  picker.className = "gl-reference-picker";
  picker.dataset["testid"] = "reference-picker";
  picker.setAttribute("aria-label", "Reference file");

  const titleEl = document.createElement("span");
  titleEl.className = "gl-reference-title";
  titleEl.dataset["testid"] = "reference-title";

  const spacer = document.createElement("div");
  spacer.className = "gl-reference-spacer";

  const modeBtn = document.createElement("button");
  modeBtn.type = "button";
  modeBtn.className = "gl-reference-btn";
  modeBtn.dataset["testid"] = "reference-mode-toggle";
  modeBtn.textContent = mode === "preview" ? "Source" : "Preview";

  const editInTabBtn = document.createElement("button");
  editInTabBtn.type = "button";
  editInTabBtn.className = "gl-reference-btn";
  editInTabBtn.dataset["testid"] = "reference-edit-in-tab";
  editInTabBtn.textContent = "Edit in Tab";
  editInTabBtn.disabled = true;

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "gl-reference-btn gl-reference-close";
  closeBtn.dataset["testid"] = "reference-close";
  closeBtn.setAttribute("aria-label", "Close reference split");
  closeBtn.textContent = "×";

  header.appendChild(picker);
  header.appendChild(titleEl);
  header.appendChild(spacer);
  header.appendChild(modeBtn);
  header.appendChild(editInTabBtn);
  header.appendChild(closeBtn);

  const body = document.createElement("div");
  body.className = "gl-reference-body";
  body.dataset["testid"] = "reference-body";

  const emptyEl = document.createElement("div");
  emptyEl.className = "gl-reference-empty";
  emptyEl.dataset["testid"] = "reference-empty";
  emptyEl.textContent = "Choose a file to use as a reference";

  const previewHost = document.createElement("div");
  previewHost.className = "gl-reference-preview";
  previewHost.dataset["testid"] = "reference-preview-pane";
  previewHost.hidden = true;

  const sourceHost = document.createElement("div");
  sourceHost.className = "gl-reference-source";
  sourceHost.dataset["testid"] = "reference-source-pane";
  sourceHost.hidden = true;

  body.appendChild(emptyEl);
  body.appendChild(previewHost);
  body.appendChild(sourceHost);

  root.appendChild(header);
  root.appendChild(body);
  options.parent.appendChild(root);

  const preview = createMarkdownPreview({
    parent: previewHost,
    source: "",
    ariaLabel: "Reference Markdown preview",
    ...(options.onOpenExternal ? { onOpenExternal: options.onOpenExternal } : {}),
  });

  const sourceEditor = new EditorView({
    parent: sourceHost,
    state: EditorState.create({
      doc: "",
      extensions: [
        EditorState.readOnly.of(true),
        EditorView.editable.of(false),
        EditorView.lineWrapping,
        EditorView.cspNonce.of(readStyleNonce()),
        markdown(),
        markdownDecorationsExtension(),
        EditorView.contentAttributes.of({
          "aria-label": "Reference Markdown source",
        }),
      ],
    }),
  });

  const syncSurfaceVisibility = (hasSource: boolean, error?: string | null) => {
    modeBtn.textContent = mode === "preview" ? "Source" : "Preview";
    modeBtn.setAttribute(
      "aria-label",
      mode === "preview" ? "Switch reference to source" : "Switch reference to preview",
    );

    if (error) {
      emptyEl.textContent = error;
      emptyEl.hidden = false;
      previewHost.hidden = true;
      sourceHost.hidden = true;
      return;
    }

    if (!hasSource) {
      emptyEl.textContent = "Choose a file to use as a reference";
      emptyEl.hidden = false;
      previewHost.hidden = true;
      sourceHost.hidden = true;
      return;
    }

    emptyEl.hidden = true;
    previewHost.hidden = mode !== "preview";
    sourceHost.hidden = mode !== "source";
  };

  const onPickerChange = () => {
    const selected = currentChoices.find((choice) => choice.key === picker.value);
    if (selected) {
      options.onSelectSource(selected.source);
    }
  };

  const onModeClick = () => {
    const next: ReferenceRenderMode = mode === "preview" ? "source" : "preview";
    mode = next;
    syncSurfaceVisibility(currentSource !== null);
    options.onToggleMode(next);
  };

  const onEditClick = () => {
    if (currentSource?.kind === "file") {
      options.onEditInTab(currentSource.path);
    }
  };

  const onCloseClick = () => {
    options.onClose();
  };

  picker.addEventListener("change", onPickerChange);
  modeBtn.addEventListener("click", onModeClick);
  editInTabBtn.addEventListener("click", onEditClick);
  closeBtn.addEventListener("click", onCloseClick);

  return {
    element: root,
    preview,
    sourceEditor,
    update(state: ReferencePaneState) {
      if (destroyed) {
        return;
      }
      currentSource = state.source;
      currentChoices = state.choices;
      mode = state.mode;

      const selectedKey = state.source ? referenceSourceKey(state.source) : "";
      picker.replaceChildren();

      const placeholder = document.createElement("option");
      placeholder.value = "";
      placeholder.textContent = "Choose a reference";
      placeholder.disabled = true;
      placeholder.selected = selectedKey === "";
      picker.appendChild(placeholder);

      for (const choice of state.choices) {
        const opt = document.createElement("option");
        opt.value = choice.key;
        opt.textContent = choice.label;
        opt.selected = choice.key === selectedKey;
        picker.appendChild(opt);
      }

      titleEl.textContent = state.title;
      editInTabBtn.disabled = state.source?.kind !== "file";

      if (state.source !== null && !state.error) {
        preview.update(state.content);
        const curDoc = sourceEditor.state.doc.toString();
        if (curDoc !== state.content) {
          sourceEditor.dispatch({
            changes: { from: 0, to: curDoc.length, insert: state.content },
          });
        }
      }

      syncSurfaceVisibility(state.source !== null, state.error);
    },
    getMode() {
      return mode;
    },
    setMode(next: ReferenceRenderMode) {
      if (mode === next) {
        return;
      }
      mode = next;
      syncSurfaceVisibility(currentSource !== null);
    },
    focus() {
      if (currentSource === null) {
        picker.focus();
      } else if (mode === "preview") {
        preview.focus();
      } else {
        sourceEditor.focus();
      }
    },
    destroy() {
      destroyed = true;
      picker.removeEventListener("change", onPickerChange);
      modeBtn.removeEventListener("click", onModeClick);
      editInTabBtn.removeEventListener("click", onEditClick);
      closeBtn.removeEventListener("click", onCloseClick);
      preview.destroy();
      sourceEditor.destroy();
      root.remove();
    },
  };
}
