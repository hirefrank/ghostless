import "@ui-sdk/web/scroll-area";

export interface UiScrollAreaOptions {
  ariaLabel: string;
  className?: string;
}

export interface UiScrollAreaHandle {
  readonly element: HTMLElement;
  readonly content: HTMLElement;
}

export function createUiScrollArea(options: UiScrollAreaOptions): UiScrollAreaHandle {
  const root = document.createElement("ui-scroll-area");
  root.setAttribute("type", "hover");
  if (options.className) {
    root.className = options.className;
  }

  const viewport = document.createElement("ui-scroll-area-viewport");
  viewport.setAttribute("role", "region");
  viewport.setAttribute("aria-label", options.ariaLabel);

  const content = document.createElement("ui-scroll-area-content");
  viewport.appendChild(content);

  const scrollbar = document.createElement("ui-scroll-area-scrollbar");
  scrollbar.setAttribute("orientation", "vertical");
  const thumb = document.createElement("ui-scroll-area-thumb");
  scrollbar.appendChild(thumb);

  root.appendChild(viewport);
  root.appendChild(scrollbar);

  return {
    element: root,
    content,
  };
}
