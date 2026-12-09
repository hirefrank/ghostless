import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createUiButton,
  createUiDialog,
  createUiScrollArea,
  createUiTabs,
  createUiToastRegion,
  createUiToolbar,
  createUiTree,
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

    tabs.select("notes.md");
    expect(tabs.getValue()).toBe("notes.md");
    expect(onChange).toHaveBeenCalledWith("notes.md");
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
