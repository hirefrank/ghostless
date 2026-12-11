import "@ui-sdk/web/resizable";
import type { ResizableSize, UiResizableElement } from "@ui-sdk/web/resizable";

export interface UiResizablePanelSpec {
  readonly id: string;
  readonly defaultSize?: ResizableSize;
  readonly minSize?: ResizableSize;
  readonly maxSize?: ResizableSize;
  readonly collapsible?: boolean;
  readonly collapsedSize?: ResizableSize;
  readonly className?: string;
  readonly testId?: string;
}

export interface UiResizableOptions {
  readonly orientation?: "horizontal" | "vertical";
  readonly className?: string;
  readonly handleAriaLabel?: string;
  readonly handleTestId?: string;
  readonly testId?: string;
  readonly step?: number;
  readonly largeStep?: number;
  readonly primary: UiResizablePanelSpec;
  readonly secondary: UiResizablePanelSpec;
  readonly secondaryVisible?: boolean;
  readonly onLayoutChange?: (layout: number[]) => void;
  readonly onLayoutCommit?: (layout: number[]) => void;
}

export interface UiResizableHandle {
  readonly element: UiResizableElement;
  readonly primaryPanel: HTMLElement;
  readonly secondaryPanel: HTMLElement;
  readonly handle: HTMLElement;
  isSecondaryVisible(): boolean;
  setSecondaryVisible(visible: boolean): void;
  getLayout(): number[];
  setLayout(layout: number[]): boolean;
  resize(panel: string | number, size: ResizableSize): boolean;
  collapse(panel: string | number): boolean;
  expand(panel: string | number): boolean;
  isCollapsed(panel: string | number): boolean;
  destroy(): void;
}

function configurePanel(
  panel: HTMLElement,
  spec: UiResizablePanelSpec,
): void {
  panel.id = spec.id;
  if (spec.defaultSize !== undefined) {
    panel.setAttribute("default-size", String(spec.defaultSize));
  }
  if (spec.minSize !== undefined) {
    panel.setAttribute("min-size", String(spec.minSize));
  }
  if (spec.maxSize !== undefined) {
    panel.setAttribute("max-size", String(spec.maxSize));
  }
  if (spec.collapsible) {
    panel.setAttribute("collapsible", "");
  }
  if (spec.collapsedSize !== undefined) {
    panel.setAttribute("collapsed-size", String(spec.collapsedSize));
  }
  if (spec.className) {
    panel.className = spec.className;
  }
  if (spec.testId) {
    panel.dataset["testid"] = spec.testId;
  }
}

function defaultSizes(options: UiResizableOptions): [number, number] {
  const p =
    typeof options.primary.defaultSize === "number"
      ? options.primary.defaultSize
      : 58;
  const s =
    typeof options.secondary.defaultSize === "number"
      ? options.secondary.defaultSize
      : 100 - p;
  return [p, s];
}

export function createUiResizable(
  options: UiResizableOptions,
): UiResizableHandle {
  const root = document.createElement("ui-resizable") as UiResizableElement;
  root.className = options.className
    ? `gl-resizable ${options.className}`
    : "gl-resizable";
  root.setAttribute("orientation", options.orientation ?? "horizontal");
  if (options.step !== undefined) {
    root.setAttribute("step", String(options.step));
  }
  if (options.largeStep !== undefined) {
    root.setAttribute("large-step", String(options.largeStep));
  }
  if (options.testId) {
    root.dataset["testid"] = options.testId;
  }

  const primaryPanel = document.createElement("ui-resizable-panel");
  configurePanel(primaryPanel, options.primary);

  const handle = document.createElement("ui-resizable-handle");
  handle.className = "gl-resizable-handle";
  handle.setAttribute(
    "aria-label",
    options.handleAriaLabel ?? "Resize split pane",
  );
  if (options.handleTestId) {
    handle.dataset["testid"] = options.handleTestId;
  }

  const secondaryPanel = document.createElement("ui-resizable-panel");
  configurePanel(secondaryPanel, options.secondary);

  root.appendChild(primaryPanel);
  root.appendChild(handle);
  root.appendChild(secondaryPanel);

  let fallbackLayout: number[] = defaultSizes(options);
  let secondaryVisible = options.secondaryVisible ?? true;

  const syncVisibility = () => {
    root.dataset["split"] = secondaryVisible ? "true" : "false";
    handle.hidden = !secondaryVisible;
    secondaryPanel.hidden = !secondaryVisible;
  };
  syncVisibility();

  const onLayoutChange = (event: Event) => {
    const detail = (event as CustomEvent<{ value?: number[] }>).detail;
    if (Array.isArray(detail?.value) && detail.value.length > 0) {
      fallbackLayout = detail.value.slice();
      options.onLayoutChange?.(detail.value.slice());
    }
  };

  const onLayoutCommit = (event: Event) => {
    const detail = (event as CustomEvent<{ value?: number[] }>).detail;
    if (Array.isArray(detail?.value) && detail.value.length > 0) {
      fallbackLayout = detail.value.slice();
      options.onLayoutCommit?.(detail.value.slice());
    }
  };

  root.addEventListener("layoutchange", onLayoutChange);
  root.addEventListener("layoutcommit", onLayoutCommit);

  return {
    element: root,
    primaryPanel,
    secondaryPanel,
    handle,
    isSecondaryVisible() {
      return secondaryVisible;
    },
    setSecondaryVisible(visible: boolean) {
      if (secondaryVisible === visible) {
        return;
      }
      secondaryVisible = visible;
      syncVisibility();
      if (visible && typeof root.api?.setLayout === "function") {
        const current = root.api.getLayout();
        if (current.length !== 2 || (current[1] ?? 0) <= 0) {
          root.api.setLayout(fallbackLayout);
        }
      }
    },
    getLayout() {
      if (typeof root.api?.getLayout === "function") {
        const live = root.api.getLayout();
        if (live.length > 0) {
          return live;
        }
      }
      return fallbackLayout.slice();
    },
    setLayout(layout: number[]) {
      fallbackLayout = layout.slice();
      if (typeof root.api?.setLayout === "function") {
        return root.api.setLayout(layout);
      }
      root.layout = layout;
      return true;
    },
    resize(panel: string | number, size: ResizableSize) {
      if (typeof root.api?.resize === "function") {
        return root.api.resize(panel, size);
      }
      return false;
    },
    collapse(panel: string | number) {
      if (typeof root.api?.collapse === "function") {
        return root.api.collapse(panel);
      }
      return false;
    },
    expand(panel: string | number) {
      if (typeof root.api?.expand === "function") {
        return root.api.expand(panel);
      }
      return false;
    },
    isCollapsed(panel: string | number) {
      if (typeof root.api?.isCollapsed === "function") {
        return root.api.isCollapsed(panel);
      }
      return false;
    },
    destroy() {
      root.removeEventListener("layoutchange", onLayoutChange);
      root.removeEventListener("layoutcommit", onLayoutCommit);
      root.remove();
    },
  };
}
