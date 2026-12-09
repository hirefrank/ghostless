import { afterEach, describe, expect, it, vi } from "vitest";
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

  it("counts words accurately across whitespace and empty input", () => {
    expect(countWords("")).toBe(0);
    expect(countWords("   \n\t  ")).toBe(0);
    expect(countWords("# Title\n\nTwo words.")).toBe(4);
  });
});
