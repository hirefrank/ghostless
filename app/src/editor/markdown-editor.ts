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
import { readStyleNonce } from "../csp-nonce.ts";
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
  setValue(
    doc: string,
    options?: { readonly isolateUndo?: boolean; readonly documentId?: string },
  ): void;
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
  let readOnlyValue = options.readOnly ?? false;
  let spellcheckValue = options.spellcheck ?? false;
  let documentId: string | undefined;

  const contentAttributesFor = (spellcheck: boolean) =>
    EditorView.contentAttributes.of({
      "aria-label": ariaLabel,
      spellcheck: spellcheck ? "true" : "false",
    });

  const extensions = [
    // style-mod mounts its stylesheet from JS; without the Tauri nonce the
    // packaged app's `style-src 'self'` CSP drops every CodeMirror rule.
    EditorView.cspNonce.of(readStyleNonce()),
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
    readOnlyCompartment.of(EditorState.readOnly.of(readOnlyValue)),
    spellcheckCompartment.of(contentAttributesFor(spellcheckValue)),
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

  // Rebuild the view state from scratch and reapply the live content settings.
  // `history()` is one module-level field, so a reconfigure cannot clear it;
  // a new state is the only way to drop the previous document's undo stack.
  const replaceDocument = (doc: string) => {
    view.setState(EditorState.create({ doc, extensions }));
    view.dispatch({
      effects: [
        readOnlyCompartment.reconfigure(EditorState.readOnly.of(readOnlyValue)),
        spellcheckCompartment.reconfigure(contentAttributesFor(spellcheckValue)),
      ],
    });
    options.onCursorChange?.(cursorFromState(view.state));
    options.onChange?.(doc);
  };

  return {
    view,
    getValue() {
      return view.state.doc.toString();
    },
    setValue(
      doc: string,
      setOpts?: { readonly isolateUndo?: boolean; readonly documentId?: string },
    ) {
      const nextDocumentId = setOpts?.documentId;
      const sameDocument =
        nextDocumentId === undefined || nextDocumentId === documentId;
      if (nextDocumentId !== undefined) {
        documentId = nextDocumentId;
      }
      const current = view.state.doc.toString();
      if (sameDocument && current === doc) {
        return;
      }
      if (sameDocument && setOpts?.isolateUndo) {
        view.dispatch({
          changes: { from: 0, to: current.length, insert: doc },
          annotations: isolateHistory.of("full"),
        });
        return;
      }
      // Loading another document (e.g. a tab switch) must not leave the old
      // document's edits undoable here; undoing across documents would write
      // one file's text into another. This also covers a switch to a document
      // whose text happens to match.
      replaceDocument(doc);
    },
    setReadOnly(readOnly: boolean) {
      readOnlyValue = readOnly;
      view.dispatch({
        effects: readOnlyCompartment.reconfigure(EditorState.readOnly.of(readOnly)),
      });
    },
    setSpellcheck(enabled: boolean) {
      spellcheckValue = enabled;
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
