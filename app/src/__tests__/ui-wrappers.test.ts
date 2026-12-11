import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createUiButton,
  createUiCommand,
  createUiDialog,
  createUiResizable,
  createUiScrollArea,
  createUiSegmentedControl,
  createUiTabs,
  createUiToastRegion,
  createUiToolbar,
  createUiTree,
  fuzzyScore,
  matchRanges,
  matchSegments,
  rankCommandItems,
} from "../ui/index.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("UI SDK wrappers", () => {
  it("renders createUiButton and updates disabled/active/label state", async () => {
    const onAction = vi.fn();
    const handle = createUiButton({
      label: "Save",
      ariaLabel: "Save draft",
      className: "gl-btn",
      onAction,
    });
    document.body.appendChild(handle.element);
    await Promise.resolve();

    expect(handle.element.tagName.toLowerCase()).toBe("ui-button");
    expect(handle.button.textContent).toBe("Save");
    expect(handle.button.getAttribute("aria-label")).toBe("Save draft");
    expect(handle.button.className).toBe("gl-btn");

    handle.button.click();
    expect(onAction).toHaveBeenCalledTimes(1);

    handle.setLabel("Saved");
    handle.setActive(true);
    handle.setDisabled(true);
    expect(handle.button.textContent).toBe("Saved");
    expect(handle.button.dataset["active"]).toBe("true");
    expect(handle.element.hasAttribute("disabled")).toBe(true);
  });

  it("renders createUiToolbar with buttons, separator, and disabled guard", () => {
    const onFind = vi.fn();
    const onBuild = vi.fn();
    const toolbar = createUiToolbar({
      ariaLabel: "Editor actions",
      buttonClassName: "gl-toolbar-btn",
      items: [
        { kind: "button", id: "find", label: "Find", onClick: onFind },
        { kind: "separator" },
        {
          kind: "button",
          id: "build",
          label: "Build",
          disabled: true,
          onClick: onBuild,
        },
      ],
    });
    document.body.appendChild(toolbar.element);

    expect(toolbar.element.tagName.toLowerCase()).toBe("ui-toolbar");
    expect(toolbar.element.getAttribute("aria-label")).toBe("Editor actions");
    expect(toolbar.element.querySelector("ui-toolbar-separator")).not.toBeNull();

    toolbar.getButton("find")?.click();
    expect(onFind).toHaveBeenCalledTimes(1);

    toolbar.getButton("build")?.click();
    expect(onBuild).not.toHaveBeenCalled();

    toolbar.setDisabled("build", false);
    toolbar.getButton("build")?.click();
    expect(onBuild).toHaveBeenCalledTimes(1);
  });

  it("renders createUiTabs and switches selected tab", () => {
    const onChange = vi.fn();
    const tabs = createUiTabs({
      ariaLabel: "Open documents",
      defaultValue: "draft.md",
      tabs: [
        { id: "draft.md", label: "draft.md" },
        { id: "notes.md", label: "notes.md" },
      ],
      onChange,
    });
    document.body.appendChild(tabs.element);

    expect(tabs.element.tagName.toLowerCase()).toBe("ui-tabs");
    expect(tabs.getValue()).toBe("draft.md");
    expect(tabs.element.querySelectorAll("ui-tabs-tab")).toHaveLength(2);

    // Programmatic selection syncs the widget without pretending to be a user
    // switch: callers are usually already mid-activation.
    tabs.select("notes.md");
    expect(tabs.getValue()).toBe("notes.md");
    expect(onChange).not.toHaveBeenCalled();

    // A real tab click still notifies.
    tabs.getTabButton("draft.md")?.click();
    expect(onChange).toHaveBeenCalledWith("draft.md");
  });

  it("renders createUiTree hierarchy and exposes selection", () => {
    const tree = createUiTree({
      ariaLabel: "Workspace files",
      defaultExpanded: ["workspace"],
      defaultSelected: "draft.md",
      nodes: [
        {
          id: "workspace",
          label: "Workspace",
          children: [{ id: "draft.md", label: "draft.md" }],
        },
      ],
    });
    document.body.appendChild(tree.element);

    expect(tree.element.tagName.toLowerCase()).toBe("ui-tree");
    expect(tree.element.querySelectorAll("ui-tree-item")).toHaveLength(2);
    expect(tree.element.querySelector("ui-tree-group")).not.toBeNull();
    expect(tree.getSelected()).toBe("draft.md");
  });

  it("renders createUiScrollArea with viewport, content, and scrollbar", () => {
    const area = createUiScrollArea({ ariaLabel: "Sidebar scroll" });
    document.body.appendChild(area.element);

    expect(area.element.tagName.toLowerCase()).toBe("ui-scroll-area");
    expect(area.element.querySelector("ui-scroll-area-viewport")).not.toBeNull();
    expect(area.element.querySelector("ui-scroll-area-scrollbar")).not.toBeNull();
    expect(area.content.tagName.toLowerCase()).toBe("ui-scroll-area-content");
  });

  it("renders createUiDialog and handles open, close, Escape, and backdrop dismissal", () => {
    const onOpenChange = vi.fn();
    const dialog = createUiDialog({
      title: "External change",
      description: "File modified on disk.",
      contentTestId: "test-dialog",
      onOpenChange,
    });
    document.body.appendChild(dialog.element);

    expect(dialog.element.tagName.toLowerCase()).toBe("ui-dialog");
    expect(dialog.isOpen()).toBe(false);
    expect(dialog.content.hidden).toBe(true);

    dialog.open();
    expect(dialog.isOpen()).toBe(true);
    expect(dialog.content.hidden).toBe(false);
    expect(dialog.titleElement.textContent).toBe("External change");
    expect(dialog.descriptionElement.textContent).toBe("File modified on disk.");
    expect(onOpenChange).toHaveBeenLastCalledWith(true);

    // Escape dismisses the dialog cleanly.
    dialog.content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    expect(dialog.isOpen()).toBe(false);
    expect(dialog.content.hidden).toBe(true);
    expect(onOpenChange).toHaveBeenLastCalledWith(false);

    // Backdrop click dismisses the dialog cleanly.
    dialog.open();
    expect(dialog.isOpen()).toBe(true);
    dialog.backdrop.click();
    expect(dialog.isOpen()).toBe(false);

    // Close button dismisses the dialog cleanly.
    dialog.open();
    dialog.content.querySelector<HTMLButtonElement>(".gl-dialog-close")?.click();
    expect(dialog.isOpen()).toBe(false);

    // Non-dismissible mode blocks Escape, backdrop, and close button until re-enabled.
    dialog.open();
    dialog.setDismissible(false);
    dialog.content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    dialog.backdrop.click();
    dialog.content.querySelector<HTMLButtonElement>(".gl-dialog-close")?.click();
    expect(dialog.isOpen()).toBe(true);
    dialog.setDismissible(true);
    dialog.backdrop.click();
    expect(dialog.isOpen()).toBe(false);

    dialog.destroy();
  });

  it("renders createUiToastRegion, shows action buttons, and dismisses toasts", async () => {
    const onAction = vi.fn();
    const region = createUiToastRegion({ ariaLabel: "Studio notices" });
    document.body.appendChild(region.element);

    expect(region.element.tagName.toLowerCase()).toBe("ui-toast-region");

    const id = region.notify({
      title: "Confirmed rule cut:delve",
      description: "Rebuild to apply.",
      variant: "success",
      action: { label: "Rebuild", onAction },
    });

    await vi.waitFor(() => {
      const toastEl = region.element.querySelector("ui-toast");
      expect(toastEl).not.toBeNull();
      expect(toastEl?.textContent).toContain("Confirmed rule cut:delve");
      expect(toastEl?.textContent).toContain("Rebuild to apply.");
    });

    expect(region.getToasts()).toHaveLength(1);
    expect(region.getToasts()[0]).toMatchObject({
      id,
      title: "Confirmed rule cut:delve",
      variant: "success",
    });

    const actionBtn = region.element.querySelector<HTMLButtonElement>(
      "ui-toast-action button",
    );
    expect(actionBtn?.textContent).toBe("Rebuild");
    actionBtn?.click();
    expect(onAction).toHaveBeenCalledTimes(1);

    region.dismiss(id);
    expect(region.getToasts()).toHaveLength(0);

    region.destroy();
  });

  it("renders createUiCommand with fuzzyScore ranking, matchSegments marks, and disabled-item skipping", () => {
    const onSelect = vi.fn();
    const cmd = createUiCommand({
      inputLabel: "Search commands",
      placeholder: "Type a command",
      onSelect,
    });
    document.body.appendChild(cmd.element);

    cmd.setItems([
      { id: "disabled-first", label: "Finish Edit Session", disabled: true },
      { id: "save", label: "Save Now", shortcut: "Ctrl+S" },
      { id: "preview", label: "Switch to Preview", shortcut: "Ctrl+Shift+V" },
    ]);

    expect(cmd.element.tagName.toLowerCase()).toBe("ui-command");
    // Initial highlight skips the disabled first item.
    expect(cmd.getHighlightedId()).toBe("save");

    // Disabled item remains visible with aria-disabled="true" and ignores clicks.
    const disabledRow = cmd.list.querySelector<HTMLElement>(
      '[data-item-id="disabled-first"]',
    );
    expect(disabledRow?.getAttribute("aria-disabled")).toBe("true");
    disabledRow?.click();
    expect(onSelect).not.toHaveBeenCalled();

    // ArrowDown moves to next enabled item and wraps skipping disabled items.
    cmd.input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    expect(cmd.getHighlightedId()).toBe("preview");
    cmd.input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    expect(cmd.getHighlightedId()).toBe("save");

    // IME composing Enter must not activate an item.
    const composingEnter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true });
    Object.defineProperty(composingEnter, "isComposing", { value: true });
    cmd.input.dispatchEvent(composingEnter);
    expect(onSelect).not.toHaveBeenCalled();

    // Normal Enter selects highlighted enabled item.
    cmd.input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({ id: "save" }));

    // Fuzzy filtering highlights matched segments in <mark>.
    cmd.setQuery("prv");
    const visible = cmd.getVisibleItems();
    expect(visible.map((item) => item.id)).toEqual(["preview"]);
    const marks = Array.from(cmd.list.querySelectorAll("mark.gl-match-mark")).map(
      (el) => el.textContent,
    );
    expect(marks.join("").toLowerCase()).toBe("prv");

    // Direct fuzzyScore + matchSegments helpers exported via src/ui/.
    expect(fuzzyScore("answers.md", "ans")).toBeGreaterThan(0);
    expect(fuzzyScore("answers.md", "xyz")).toBe(0);
    const segments = matchSegments("Switch to Preview", matchRanges("Switch to Preview", "prv", "fuzzy"));
    expect(segments.some((s) => s.match)).toBe(true);

    // rankCommandItems favors basename/label match over path-only match.
    const ranked = rankCommandItems(
      [
        { id: "legacy/scripts/ai_tells.py", label: "ai_tells.py", subtitle: "legacy/scripts/ai_tells.py" },
        { id: "seeds/update-your-story/answers.md", label: "answers.md", subtitle: "seeds/update-your-story/answers.md" },
      ],
      "ans",
    );
    expect(ranked[0]?.id).toBe("seeds/update-your-story/answers.md");

    cmd.destroy();
  });

  it("renders createUiResizable with primary/secondary panels, handle, and split toggle", () => {
    const split = createUiResizable({
      testId: "test-split",
      handleAriaLabel: "Resize reference split",
      handleTestId: "test-handle",
      secondaryVisible: false,
      primary: { id: "primary-p", defaultSize: 60, minSize: 30, testId: "p1" },
      secondary: { id: "secondary-p", defaultSize: 40, minSize: 25, testId: "p2" },
    });
    document.body.appendChild(split.element);

    expect(split.element.tagName.toLowerCase()).toBe("ui-resizable");
    expect(split.primaryPanel.tagName.toLowerCase()).toBe("ui-resizable-panel");
    expect(split.secondaryPanel.tagName.toLowerCase()).toBe("ui-resizable-panel");
    expect(split.handle.tagName.toLowerCase()).toBe("ui-resizable-handle");
    expect(split.isSecondaryVisible()).toBe(false);
    expect(split.element.dataset["split"]).toBe("false");
    expect(split.secondaryPanel.hidden).toBe(true);
    expect(split.handle.hidden).toBe(true);

    split.setSecondaryVisible(true);
    expect(split.isSecondaryVisible()).toBe(true);
    expect(split.element.dataset["split"]).toBe("true");
    expect(split.secondaryPanel.hidden).toBe(false);
    expect(split.handle.hidden).toBe(false);

    split.setLayout([55, 45]);
    expect(split.getLayout().length).toBe(2);

    split.destroy();
  });

  it("renders createUiSegmentedControl on stable toggle-group and switches selection", () => {
    const onChange = vi.fn();
    const control = createUiSegmentedControl<"split" | "unified">({
      ariaLabel: "Diff layout",
      defaultValue: "split",
      options: [
        { value: "split", label: "Split", testId: "opt-split" },
        { value: "unified", label: "Unified", testId: "opt-unified" },
      ],
      onChange,
    });
    document.body.appendChild(control.element);

    expect(control.element.tagName.toLowerCase()).toBe("ui-toggle-group");
    expect(control.getValue()).toBe("split");
    expect(control.getOptionElement("split")?.dataset["selected"]).toBe("true");

    control.getOptionElement("unified")?.click();
    expect(control.getValue()).toBe("unified");
    expect(onChange).toHaveBeenCalledWith("unified");
    expect(control.getOptionElement("unified")?.dataset["selected"]).toBe("true");

    control.setValue("split");
    expect(control.getValue()).toBe("split");
    expect(onChange).toHaveBeenCalledTimes(1);

    control.destroy();
  });

  it("isolates all @ui-sdk imports strictly inside src/ui/", () => {
    const sources = import.meta.glob<string>(
      ["../**/*.ts", "!../ui/**/*.ts", "!./**/*.ts"],
      { query: "?raw", import: "default", eager: true },
    );

    const violations: string[] = [];
    for (const [path, source] of Object.entries(sources)) {
      if (source.includes("@ui-sdk/")) {
        violations.push(path);
      }
    }
    expect(violations).toEqual([]);
  });
});
