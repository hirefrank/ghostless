import {
  defaultKeymap,
  history,
  historyKeymap,
  isolateHistory,
} from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { highlightSelectionMatches } from "@codemirror/search";
import { Compartment, EditorState } from "@codemirror/state";
import {
  drawSelection,
  EditorView,
  highlightActiveLine,
  keymap,
  placeholder as cmPlaceholder,
} from "@codemirror/view";
import {
  closeGhostlessFind,
  ghostlessSearchExtension,
  openGhostlessFind,
  searchPanelOpen,
  type OpenFindOptions,
} from "./find-bar.ts";
import { markdownDecorationsExtension } from "./markdown-decor.ts";
import { markdownEditKeymap } from "./markdown-edit.ts";
import {
  setVoiceLensEffect,
  voiceLensExtension,
  type VoiceLensInput,
} from "./voice-lens.ts";

export interface CursorPosition {
  readonly line: number;
  readonly col: number;
  readonly offset: number;
}

export interface MarkdownEditorOptions {
  parent: HTMLElement;
  doc?: string;
  readOnly?: boolean;
  spellcheck?: boolean;
  placeholderText?: string;
  placeholderToken?: string;
  ariaLabel?: string;
  onChange?: (doc: string) => void;
  onCursorChange?: (cursor: CursorPosition) => void;
  onSearchClose?: () => void;
}

export interface MarkdownEditorHandle {
  readonly view: EditorView;
  getValue(): string;
  setValue(doc: string, options?: { readonly isolateUndo?: boolean }): void;
  setReadOnly(readOnly: boolean): void;
  setSpellcheck(enabled: boolean): void;
  setVoiceLens(input: VoiceLensInput): void;
  selectRange(from: number, to: number): boolean;
  getCursor(): CursorPosition;
  openSearch(options?: OpenFindOptions): boolean;
  closeSearch(): boolean;
  isSearchOpen(): boolean;
  focus(): void;
  destroy(): void;
}

export function countWords(text: string): number {
  const trimmed = text.trim();
  if (trimmed.length === 0) {
    return 0;
  }
  return trimmed.split(/\s+/).length;
}

function cursorFromState(state: EditorState): CursorPosition {
  const offset = state.selection.main.head;
  const line = state.doc.lineAt(offset);
  return {
    line: line.number,
    col: offset - line.from + 1,
    offset,
  };
}

export function createMarkdownEditor(
  options: MarkdownEditorOptions,
): MarkdownEditorHandle {
  const readOnlyCompartment = new Compartment();
  const spellcheckCompartment = new Compartment();
  const ariaLabel = options.ariaLabel ?? "Markdown editor";

  const contentAttributesFor = (spellcheck: boolean) =>
    EditorView.contentAttributes.of({
      "aria-label": ariaLabel,
      spellcheck: spellcheck ? "true" : "false",
    });

  const extensions = [
    history(),
    drawSelection(),
    highlightActiveLine(),
    highlightSelectionMatches(),
    EditorView.lineWrapping,
    markdown(),
    markdownDecorationsExtension(
      options.placeholderToken !== undefined
        ? { placeholderToken: options.placeholderToken }
        : {},
    ),
    voiceLensExtension(),
    markdownEditKeymap(),
    ghostlessSearchExtension(
      options.onSearchClose ? { onClose: options.onSearchClose } : {},
    ),
    keymap.of([...defaultKeymap, ...historyKeymap]),
    readOnlyCompartment.of(EditorState.readOnly.of(options.readOnly ?? false)),
    spellcheckCompartment.of(contentAttributesFor(options.spellcheck ?? false)),
    EditorView.updateListener.of((update) => {
      if (update.docChanged) {
        options.onChange?.(update.state.doc.toString());
      }
      if (update.selectionSet || update.docChanged) {
        options.onCursorChange?.(cursorFromState(update.state));
      }
    }),
  ];

  if (options.placeholderText) {
    extensions.push(cmPlaceholder(options.placeholderText));
  }

  const state = EditorState.create({
    doc: options.doc ?? "",
    extensions,
  });

  const view = new EditorView({
    state,
    parent: options.parent,
  });

  return {
    view,
    getValue() {
      return view.state.doc.toString();
    },
    setValue(doc: string, setOpts?: { readonly isolateUndo?: boolean }) {
      const current = view.state.doc.toString();
      if (current === doc) {
        return;
      }
      view.dispatch({
        changes: { from: 0, to: current.length, insert: doc },
        ...(setOpts?.isolateUndo
          ? { annotations: isolateHistory.of("full") }
          : {}),
      });
    },
    setReadOnly(readOnly: boolean) {
      view.dispatch({
        effects: readOnlyCompartment.reconfigure(EditorState.readOnly.of(readOnly)),
      });
    },
    setSpellcheck(enabled: boolean) {
      view.dispatch({
        effects: spellcheckCompartment.reconfigure(contentAttributesFor(enabled)),
      });
    },
    setVoiceLens(input: VoiceLensInput) {
      view.dispatch({
        effects: setVoiceLensEffect.of(input),
      });
    },
    selectRange(from: number, to: number) {
      const docLen = view.state.doc.length;
      const clampedFrom = Math.max(0, Math.min(from, docLen));
      const clampedTo = Math.max(clampedFrom, Math.min(to, docLen));
      view.dispatch({
        selection: { anchor: clampedFrom, head: clampedTo },
        effects: EditorView.scrollIntoView(clampedFrom, { y: "center" }),
      });
      view.focus();
      return true;
    },
    getCursor() {
      return cursorFromState(view.state);
    },
    openSearch(searchOpts?: OpenFindOptions) {
      return openGhostlessFind(view, searchOpts);
    },
    closeSearch() {
      return closeGhostlessFind(view);
    },
    isSearchOpen() {
      return searchPanelOpen(view.state);
    },
    focus() {
      view.focus();
    },
    destroy() {
      view.destroy();
    },
  };
}
