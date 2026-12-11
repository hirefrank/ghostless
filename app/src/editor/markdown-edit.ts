import { type Extension, Prec } from "@codemirror/state";
import { type EditorView, keymap } from "@codemirror/view";

export interface ListMarkerMatch {
  readonly markerEnd: number;
  readonly next: string;
}

export interface TextChangeSpec {
  readonly from: number;
  readonly to: number;
  readonly insert: string;
  readonly selectionAnchor: number;
  readonly selectionHead: number;
}

const LIST_PREFIXES = ["- ", "* ", "+ ", "> "] as const;

/**
 * Detect a Markdown list or blockquote continuation marker on a single line,
 * matching `editor/src/markdown_edit.rs::marker`.
 */
export function detectListMarker(line: string): ListMarkerMatch | null {
  let indent = 0;
  while (indent < line.length && line.charCodeAt(indent) === 32 /* ' ' */) {
    indent += 1;
  }
  const tail = line.slice(indent);
  const pad = " ".repeat(indent);

  for (const prefix of LIST_PREFIXES) {
    if (tail.startsWith(prefix)) {
      return {
        markerEnd: indent + prefix.length,
        next: `${pad}${prefix}`,
      };
    }
  }

  let digits = 0;
  while (digits < tail.length) {
    const code = tail.charCodeAt(digits);
    if (code >= 48 && code <= 57) {
      digits += 1;
    } else {
      break;
    }
  }
  if (digits > 0 && tail.slice(digits).startsWith(". ")) {
    const nextNumber = BigInt(tail.slice(0, digits)) + 1n;
    return {
      markerEnd: indent + digits + 2,
      next: `${pad}${nextNumber.toString()}. `,
    };
  }

  return null;
}

/**
 * Pure computation of Markdown inline wrap/unwrap edits, matching
 * `editor/src/markdown_edit.rs::wrap`.
 */
export function computeWrapEdit(
  text: string,
  from: number,
  to: number,
  marker: string,
): TextChangeSpec {
  const n = marker.length;
  const selected = text.slice(from, to);

  if (to - from >= n * 2 && selected.startsWith(marker) && selected.endsWith(marker)) {
    const inner = selected.slice(n, selected.length - n);
    return {
      from,
      to,
      insert: inner,
      selectionAnchor: from,
      selectionHead: to - n * 2,
    };
  }

  if (
    from >= n &&
    text.slice(from - n, from) === marker &&
    text.slice(to, to + n) === marker
  ) {
    return {
      from: from - n,
      to: to + n,
      insert: selected,
      selectionAnchor: from - n,
      selectionHead: to - n,
    };
  }

  return {
    from,
    to,
    insert: `${marker}${selected}${marker}`,
    selectionAnchor: from + n,
    selectionHead: to + n,
  };
}

/**
 * Wrap or unwrap the current selection with an inline Markdown marker (`**` or `*`).
 * Refuses to mutate read-only editors.
 */
export function wrapSelection(view: EditorView, marker: string): boolean {
  if (view.state.readOnly) {
    return false;
  }
  const { from, to } = view.state.selection.main;
  const text = view.state.doc.toString();
  const edit = computeWrapEdit(text, from, to, marker);

  view.dispatch({
    changes: { from: edit.from, to: edit.to, insert: edit.insert },
    selection: { anchor: edit.selectionAnchor, head: edit.selectionHead },
    userEvent: "input",
  });
  return true;
}

/** Toggle Markdown bold (`**...**`), bound to `Cmd/Ctrl+B`. */
export function toggleBold(view: EditorView): boolean {
  return wrapSelection(view, "**");
}

/** Toggle Markdown italic (`*...*`), bound to `Cmd/Ctrl+I`. */
export function toggleItalic(view: EditorView): boolean {
  return wrapSelection(view, "*");
}

/**
 * Wrap selection in `[selected](url)` and select `url`, bound to `Cmd/Ctrl+K`,
 * matching `editor/src/markdown_edit.rs`. Refuses to mutate read-only editors.
 */
export function insertMarkdownLink(view: EditorView): boolean {
  if (view.state.readOnly) {
    return false;
  }
  const { from, to } = view.state.selection.main;
  const selected = view.state.sliceDoc(from, to);
  const insert = `[${selected}](url)`;
  const urlStart = from + selected.length + 3;

  view.dispatch({
    changes: { from, to, insert },
    selection: { anchor: urlStart, head: urlStart + 3 },
    userEvent: "input",
  });
  return true;
}

/**
 * Continue or exit a Markdown list/blockquote line on Enter, matching
 * `editor/src/markdown_edit.rs`.
 */
export function continueListOnEnter(view: EditorView): boolean {
  if (view.state.readOnly) {
    return false;
  }
  const { from, to } = view.state.selection.main;
  if (from !== to) {
    return false;
  }
  const line = view.state.doc.lineAt(from);
  const detected = detectListMarker(line.text);
  if (!detected) {
    return false;
  }

  if (line.text.slice(detected.markerEnd).trim().length === 0) {
    view.dispatch({
      changes: { from: line.from, to: line.to, insert: "" },
      selection: { anchor: line.from },
      userEvent: "delete",
    });
  } else {
    const insert = `\n${detected.next}`;
    view.dispatch({
      changes: { from, to, insert },
      selection: { anchor: from + insert.length },
      userEvent: "input",
    });
  }
  return true;
}

/** Indent a Markdown list/blockquote line by two spaces on Tab. */
export function indentListItem(view: EditorView): boolean {
  if (view.state.readOnly) {
    return false;
  }
  const { from, to } = view.state.selection.main;
  const line = view.state.doc.lineAt(from);
  if (!detectListMarker(line.text)) {
    return false;
  }
  view.dispatch({
    changes: { from: line.from, to: line.from, insert: "  " },
    selection: { anchor: from + 2, head: to + 2 },
    userEvent: "input.indent",
  });
  return true;
}

/** Outdent a Markdown list/blockquote line by up to two leading spaces on Shift-Tab. */
export function outdentListItem(view: EditorView): boolean {
  if (view.state.readOnly) {
    return false;
  }
  const { from, to } = view.state.selection.main;
  const line = view.state.doc.lineAt(from);
  if (!detectListMarker(line.text)) {
    return false;
  }
  let remove = 0;
  while (remove < 2 && remove < line.text.length && line.text.charCodeAt(remove) === 32) {
    remove += 1;
  }
  if (remove > 0) {
    view.dispatch({
      changes: { from: line.from, to: line.from + remove, insert: "" },
      selection: {
        anchor: Math.max(line.from, from - remove),
        head: Math.max(line.from, to - remove),
      },
      userEvent: "delete.dedent",
    });
  }
  return true;
}

/**
 * High-precedence CodeMirror keymap implementing Ghostless Markdown editing
 * shortcuts (`Cmd/Ctrl+B/I/K` and list continuation/indentation).
 */
export function markdownEditKeymap(): Extension {
  return Prec.high(
    keymap.of([
      { key: "Mod-b", run: toggleBold },
      { key: "Mod-i", run: toggleItalic },
      { key: "Mod-k", run: insertMarkdownLink },
      { key: "Enter", run: continueListOnEnter },
      { key: "Tab", run: indentListItem },
      { key: "Shift-Tab", run: outdentListItem },
    ]),
  );
}
