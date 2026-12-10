import { afterEach, describe, expect, it, vi } from "vitest";
import { undo } from "@codemirror/commands";
import { countWords, createMarkdownEditor } from "../editor/markdown-editor.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("CodeMirror 6 Markdown editor", () => {
  it("mounts into a container, renders Markdown, and updates document state", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const onChange = vi.fn();
    const onCursorChange = vi.fn();
    const editor = createMarkdownEditor({
      parent: host,
      doc: "# Heading\n\nHello **world**.",
      onChange,
      onCursorChange,
    });

    expect(host.querySelector(".cm-editor")).not.toBeNull();
    expect(host.querySelector(".cm-content")).not.toBeNull();
    expect(editor.getValue()).toBe("# Heading\n\nHello **world**.");
    expect(editor.getCursor()).toEqual({ line: 1, col: 1, offset: 0 });

    editor.setValue("# Updated\n\nSecond paragraph.");
    expect(editor.getValue()).toBe("# Updated\n\nSecond paragraph.");
    expect(onChange).toHaveBeenCalledWith("# Updated\n\nSecond paragraph.");
    expect(onCursorChange).toHaveBeenCalled();

    editor.destroy();
    expect(host.querySelector(".cm-editor")).toBeNull();
  });

  it("toggles readOnly state cleanly", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const editor = createMarkdownEditor({
      parent: host,
      doc: "Read only check",
      readOnly: true,
    });

    expect(editor.view.state.readOnly).toBe(true);
    editor.setReadOnly(false);
    expect(editor.view.state.readOnly).toBe(false);

    editor.destroy();
  });

  it("drops the previous document's undo history when a whole document is loaded", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const editor = createMarkdownEditor({
      parent: host,
      doc: "# First document\n",
    });

    editor.view.dispatch({
      changes: { from: 0, to: 0, insert: "Edited " },
    });
    expect(editor.getValue()).toBe("Edited # First document\n");

    // Tab switches load another document; undo must not replay this one.
    editor.setValue("# Second document\n");
    expect(undo(editor.view)).toBe(false);
    expect(editor.getValue()).toBe("# Second document\n");

    // Edits in the new document remain undoable.
    editor.view.dispatch({ changes: { from: 0, to: 0, insert: "New " } });
    expect(undo(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("# Second document\n");

    editor.destroy();
  });

  it("drops undo history when switching to a document with identical text", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const editor = createMarkdownEditor({
      parent: host,
      doc: "Same text\n",
    });
    editor.setValue("Same text\n", { documentId: "doc-a" });

    editor.view.dispatch({ changes: { from: 10, insert: "!" } });
    expect(editor.getValue()).toBe("Same text\n!");

    // Different tab, same text: the old tab's edit must still not be undoable.
    editor.setValue("Same text\n!", { documentId: "doc-b" });
    expect(undo(editor.view)).toBe(false);
    expect(editor.getValue()).toBe("Same text\n!");

    editor.destroy();
  });

  it("keeps readOnly and spellcheck after a whole document is loaded", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const editor = createMarkdownEditor({
      parent: host,
      doc: "Read only check",
      readOnly: true,
      spellcheck: true,
    });

    editor.setValue("Another document");
    expect(editor.view.state.readOnly).toBe(true);
    expect(
      editor.view.contentDOM.getAttribute("spellcheck"),
    ).toBe("true");

    editor.destroy();
  });

  it("counts words accurately across whitespace and empty input", () => {
    expect(countWords("")).toBe(0);
    expect(countWords("   \n\t  ")).toBe(0);
    expect(countWords("# Title\n\nTwo words.")).toBe(4);
  });
});
