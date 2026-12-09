import { afterEach, describe, expect, it } from "vitest";
import {
  continueListOnEnter,
  detectListMarker,
  indentListItem,
  insertMarkdownLink,
  outdentListItem,
  toggleBold,
  toggleItalic,
} from "../editor/markdown-edit.ts";
import { createMarkdownEditor } from "../editor/markdown-editor.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

function mountTestEditor(doc: string, readOnly = false) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  return createMarkdownEditor({ parent: host, doc, readOnly });
}

describe("Markdown editing shortcuts (ported from editor/src/markdown_edit.rs)", () => {
  it("wraps and unwraps Unicode text with ** (wrapping_unicode_and_unwrapping)", () => {
    const editor = mountTestEditor("Café");
    editor.view.dispatch({ selection: { anchor: 0, head: 4 } });

    expect(toggleBold(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("**Café**");
    // Selection stays on inner text ("Café")
    expect(
      editor.view.state.sliceDoc(
        editor.view.state.selection.main.from,
        editor.view.state.selection.main.to,
      ),
    ).toBe("Café");

    // Calling again unwraps surrounding markers
    expect(toggleBold(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("Café");
    expect(
      editor.view.state.sliceDoc(
        editor.view.state.selection.main.from,
        editor.view.state.selection.main.to,
      ),
    ).toBe("Café");

    // Selecting the markers themselves also unwraps
    editor.setValue("**Café**");
    editor.view.dispatch({ selection: { anchor: 0, head: 8 } });
    expect(toggleBold(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("Café");

    editor.destroy();
  });

  it("wraps/unwraps empty caret selection cleanly for bold and italic", () => {
    const editor = mountTestEditor("hello ");
    editor.view.dispatch({ selection: { anchor: 6 } });

    expect(toggleBold(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("hello ****");
    expect(editor.view.state.selection.main.from).toBe(8);
    expect(editor.view.state.selection.main.to).toBe(8);

    // Calling again between empty markers unwraps cleanly
    expect(toggleBold(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("hello ");
    expect(editor.view.state.selection.main.from).toBe(6);

    editor.destroy();
  });

  it("toggles italic and inserts links selecting 'url' (italic_and_link)", () => {
    const editor = mountTestEditor("Café");
    editor.view.dispatch({ selection: { anchor: 0, head: 4 } });

    expect(toggleItalic(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("*Café*");

    expect(toggleItalic(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("Café");

    expect(insertMarkdownLink(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("[Café](url)");
    expect(
      editor.view.state.sliceDoc(
        editor.view.state.selection.main.from,
        editor.view.state.selection.main.to,
      ),
    ).toBe("url");

    // Works with empty selection and surrogate-pair emoji
    editor.setValue("🦀");
    editor.view.dispatch({ selection: { anchor: 0, head: 2 } });
    expect(insertMarkdownLink(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("[🦀](url)");
    expect(
      editor.view.state.sliceDoc(
        editor.view.state.selection.main.from,
        editor.view.state.selection.main.to,
      ),
    ).toBe("url");

    editor.destroy();
  });

  it("detects ordered, unordered, and blockquote list markers (list_markers)", () => {
    expect(detectListMarker("1. Café")).toEqual({ markerEnd: 3, next: "2. " });
    expect(detectListMarker("  - hi")).toEqual({ markerEnd: 4, next: "  - " });
    expect(detectListMarker("* item")).toEqual({ markerEnd: 2, next: "* " });
    expect(detectListMarker("+ item")).toEqual({ markerEnd: 2, next: "+ " });
    expect(detectListMarker("> quote")).toEqual({ markerEnd: 2, next: "> " });
    expect(detectListMarker("plain prose")).toBeNull();
  });

  it("continues, exits, indents, and outdents lists (lists_continue_exit_and_indent)", () => {
    const editor = mountTestEditor("1. Café");
    editor.view.dispatch({ selection: { anchor: editor.getValue().length } });

    expect(continueListOnEnter(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("1. Café\n2. ");

    expect(continueListOnEnter(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("1. Café\n");

    editor.setValue("- こんにちは");
    editor.view.dispatch({ selection: { anchor: editor.getValue().length } });

    expect(indentListItem(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("  - こんにちは");

    expect(outdentListItem(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("- こんにちは");

    // Non-list line returns false so default CodeMirror behavior handles it
    editor.setValue("plain line");
    editor.view.dispatch({ selection: { anchor: 5 } });
    expect(continueListOnEnter(editor.view)).toBe(false);
    expect(indentListItem(editor.view)).toBe(false);
    expect(outdentListItem(editor.view)).toBe(false);

    editor.destroy();
  });

  it("triggers Cmd/Ctrl+B/I/K through live CodeMirror keydown events", () => {
    const editor = mountTestEditor("Draft");
    editor.view.dispatch({ selection: { anchor: 0, head: 5 } });

    const content = editor.view.contentDOM;
    const isMac = /Mac/.test(navigator.platform);
    const mod = isMac ? { metaKey: true } : { ctrlKey: true };

    content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "b", ...mod, bubbles: true, cancelable: true }),
    );
    expect(editor.getValue()).toBe("**Draft**");

    content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "b", ...mod, bubbles: true, cancelable: true }),
    );
    expect(editor.getValue()).toBe("Draft");

    content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "i", ...mod, bubbles: true, cancelable: true }),
    );
    expect(editor.getValue()).toBe("*Draft*");

    content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "i", ...mod, bubbles: true, cancelable: true }),
    );
    expect(editor.getValue()).toBe("Draft");

    content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "k", ...mod, bubbles: true, cancelable: true }),
    );
    expect(editor.getValue()).toBe("[Draft](url)");
    expect(
      editor.view.state.sliceDoc(
        editor.view.state.selection.main.from,
        editor.view.state.selection.main.to,
      ),
    ).toBe("url");

    editor.destroy();
  });

  it("refuses to mutate read-only buffers via shortcuts or commands (editor/AGENTS.md guard)", () => {
    const editor = mountTestEditor("- Protected voice guide", true);
    editor.view.dispatch({ selection: { anchor: 2, head: 11 } });

    expect(toggleBold(editor.view)).toBe(false);
    expect(toggleItalic(editor.view)).toBe(false);
    expect(insertMarkdownLink(editor.view)).toBe(false);
    expect(indentListItem(editor.view)).toBe(false);
    expect(outdentListItem(editor.view)).toBe(false);

    editor.view.dispatch({ selection: { anchor: editor.getValue().length } });
    expect(continueListOnEnter(editor.view)).toBe(false);
    expect(editor.getValue()).toBe("- Protected voice guide");

    editor.destroy();
  });
});
