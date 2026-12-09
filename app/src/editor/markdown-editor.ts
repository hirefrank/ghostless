import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { highlightSelectionMatches, openSearchPanel, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState } from "@codemirror/state";
import {
  drawSelection,
  EditorView,
  highlightActiveLine,
  keymap,
  placeholder as cmPlaceholder,
} from "@codemirror/view";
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
  placeholderText?: string;
  placeholderToken?: string;
  ariaLabel?: string;
  onChange?: (doc: string) => void;
  onCursorChange?: (cursor: CursorPosition) => void;
}

export interface MarkdownEditorHandle {
  readonly view: EditorView;
  getValue(): string;
  setValue(doc: string): void;
  setReadOnly(readOnly: boolean): void;
  setVoiceLens(input: VoiceLensInput): void;
  selectRange(from: number, to: number): boolean;
  getCursor(): CursorPosition;
  openSearch(): boolean;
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
    keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap]),
    readOnlyCompartment.of(EditorState.readOnly.of(options.readOnly ?? false)),
    EditorView.contentAttributes.of({
      "aria-label": options.ariaLabel ?? "Markdown editor",
      spellcheck: "true",
    }),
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
    setValue(doc: string) {
      const current = view.state.doc.toString();
      if (current === doc) {
        return;
      }
      view.dispatch({
        changes: { from: 0, to: current.length, insert: doc },
      });
    },
    setReadOnly(readOnly: boolean) {
      view.dispatch({
        effects: readOnlyCompartment.reconfigure(EditorState.readOnly.of(readOnly)),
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
    openSearch() {
      return openSearchPanel(view);
    },
    focus() {
      view.focus();
    },
    destroy() {
      view.destroy();
    },
  };
}
