import { undo } from "@codemirror/commands";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMarkdownEditor } from "../editor/markdown-editor.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

function setInputValue(input: HTMLInputElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

describe("@codemirror/search Ghostless find/replace panel", () => {
  it("finds Unicode matches, counts occurrences, toggles case/whole-word, and navigates", () => {
    const parent = document.createElement("div");
    document.body.appendChild(parent);
    const editor = createMarkdownEditor({
      parent,
      doc: "Café ✨ delve delved DELVE café",
    });

    expect(editor.openSearch({ replace: false })).toBe(true);
    expect(editor.isSearchOpen()).toBe(true);

    const queryInput = parent.querySelector<HTMLInputElement>('[data-testid="find-query"]')!;
    const countEl = parent.querySelector<HTMLElement>('[data-testid="find-count"]')!;
    const caseBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-case"]')!;
    const wordBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-whole-word"]')!;
    const nextBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-next"]')!;
    const prevBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-prev"]')!;

    setInputValue(queryInput, "café");
    expect(countEl.textContent).toBe("2 matches");

    nextBtn.click();
    expect(countEl.textContent).toBe("1 / 2");
    expect(
      editor.view.state.sliceDoc(
        editor.view.state.selection.main.from,
        editor.view.state.selection.main.to,
      ),
    ).toBe("Café");

    nextBtn.click();
    expect(countEl.textContent).toBe("2 / 2");
    expect(
      editor.view.state.sliceDoc(
        editor.view.state.selection.main.from,
        editor.view.state.selection.main.to,
      ),
    ).toBe("café");

    prevBtn.click();
    expect(countEl.textContent).toBe("1 / 2");

    // Match case narrows "café" from 2 matches to 1.
    caseBtn.click();
    expect(caseBtn.getAttribute("aria-pressed")).toBe("true");
    expect(countEl.textContent).toBe("1 match");

    // Whole-word match excludes "delved" while matching "delve" and "DELVE" (when case-insensitive).
    caseBtn.click();
    setInputValue(queryInput, "delve");
    expect(countEl.textContent).toBe("3 matches");
    wordBtn.click();
    expect(wordBtn.getAttribute("aria-pressed")).toBe("true");
    expect(countEl.textContent).toBe("2 matches");

    // Non-matching query displays "No matches".
    setInputValue(queryInput, "zzzzz");
    expect(countEl.textContent).toBe("No matches");
    expect(nextBtn.disabled).toBe(true);

    editor.destroy();
  });

  it("seeds the find query from a single-line selection and ignores multiline selections", () => {
    const parent = document.createElement("div");
    document.body.appendChild(parent);
    const editor = createMarkdownEditor({
      parent,
      doc: "First line\nSecond line",
    });

    // Single-line selection seeds find query
    editor.selectRange(0, 5);
    editor.openSearch({ replace: false });
    const queryInput = parent.querySelector<HTMLInputElement>('[data-testid="find-query"]')!;
    expect(queryInput.value).toBe("First");

    editor.closeSearch();

    // Multiline selection keeps previous query rather than seeding newlines
    editor.selectRange(0, 15);
    editor.openSearch({ replace: false });
    const queryInputAfter = parent.querySelector<HTMLInputElement>('[data-testid="find-query"]')!;
    expect(queryInputAfter.value).toBe("First");

    editor.destroy();
  });

  it("replaces one and replaces all with single-step undo", () => {
    const parent = document.createElement("div");
    document.body.appendChild(parent);
    const editor = createMarkdownEditor({
      parent,
      doc: "Café café ✨",
    });

    editor.openSearch({ replace: true, query: "café" });
    const replaceRow = parent.querySelector<HTMLElement>('[data-testid="find-replace-row"]')!;
    const replaceInput = parent.querySelector<HTMLInputElement>('[data-testid="find-replacement"]')!;
    const replaceOneBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-replace-one"]')!;
    const replaceAllBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-replace-all"]')!;

    expect(replaceRow.hidden).toBe(false);
    setInputValue(replaceInput, "Tea");

    // Replace one: first occurrence becomes Tea, undo reverts in one step.
    parent.querySelector<HTMLButtonElement>('[data-testid="find-next"]')!.click();
    replaceOneBtn.click();
    expect(editor.getValue()).toBe("Tea café ✨");

    expect(undo(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("Café café ✨");

    // Replace All: both occurrences become Tea, single undo restores original.
    replaceAllBtn.click();
    expect(editor.getValue()).toBe("Tea Tea ✨");

    expect(undo(editor.view)).toBe(true);
    expect(editor.getValue()).toBe("Café café ✨");

    editor.destroy();
  });

  it("hides and blocks replace controls on read-only buffers", () => {
    const parent = document.createElement("div");
    document.body.appendChild(parent);
    const editor = createMarkdownEditor({
      parent,
      doc: "Protected voice guide text",
      readOnly: true,
    });

    editor.openSearch({ replace: true, query: "guide" });
    const toggleReplaceBtn = parent.querySelector<HTMLButtonElement>(
      '[data-testid="find-toggle-replace"]',
    )!;
    const replaceRow = parent.querySelector<HTMLElement>('[data-testid="find-replace-row"]')!;
    const replaceOneBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-replace-one"]')!;
    const replaceAllBtn = parent.querySelector<HTMLButtonElement>('[data-testid="find-replace-all"]')!;

    expect(toggleReplaceBtn.hidden).toBe(true);
    expect(replaceRow.hidden).toBe(true);
    expect(replaceOneBtn.disabled).toBe(true);
    expect(replaceAllBtn.disabled).toBe(true);

    replaceOneBtn.click();
    replaceAllBtn.click();
    expect(editor.getValue()).toBe("Protected voice guide text");

    editor.destroy();
  });

  it("closes on Escape and × button and invokes onSearchClose", () => {
    const parent = document.createElement("div");
    document.body.appendChild(parent);
    const onSearchClose = vi.fn();
    const editor = createMarkdownEditor({
      parent,
      doc: "Hello world",
      onSearchClose,
    });

    editor.openSearch({ query: "Hello", notice: "File changed. Showing the closest match." });
    expect(parent.querySelector<HTMLElement>('[data-testid="find-notice"]')?.textContent).toBe(
      "File changed. Showing the closest match.",
    );

    const queryInput = parent.querySelector<HTMLInputElement>('[data-testid="find-query"]')!;
    queryInput.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(editor.isSearchOpen()).toBe(false);
    expect(onSearchClose).toHaveBeenCalledTimes(1);

    editor.openSearch({ query: "world" });
    parent.querySelector<HTMLButtonElement>('[data-testid="find-close"]')!.click();
    expect(editor.isSearchOpen()).toBe(false);
    expect(onSearchClose).toHaveBeenCalledTimes(2);

    editor.destroy();
  });
});
