import "@ui-sdk/web/dialog";
import type { UiDialogElement } from "@ui-sdk/web/dialog";

export interface UiDialogOptions {
  readonly title: string;
  readonly description?: string;
  readonly className?: string;
  readonly contentTestId?: string;
  readonly dismissible?: boolean;
  readonly onOpenChange?: (open: boolean) => void;
}

export interface UiDialogHandle {
  readonly element: UiDialogElement;
  readonly backdrop: HTMLElement;
  readonly content: HTMLElement;
  readonly titleElement: HTMLElement;
  readonly descriptionElement: HTMLElement;
  readonly body: HTMLDivElement;
  readonly footer: HTMLDivElement;
  open(): void;
  close(): void;
  isOpen(): boolean;
  setTitle(title: string): void;
  setDescription(description: string): void;
  setDismissible(dismissible: boolean): void;
  destroy(): void;
}

export function createUiDialog(options: UiDialogOptions): UiDialogHandle {
  const root = document.createElement("ui-dialog") as UiDialogElement;
  if (options.dismissible === false) {
    root.setAttribute("dismissible", "false");
  }

  const backdrop = document.createElement("ui-dialog-backdrop");
  backdrop.className = "gl-dialog-backdrop";

  const content = document.createElement("ui-dialog-content");
  content.className = options.className
    ? `gl-dialog-content ${options.className}`
    : "gl-dialog-content";
  content.setAttribute("role", "dialog");
  content.setAttribute("aria-modal", "true");
  if (options.contentTestId) {
    content.dataset["testid"] = options.contentTestId;
  }

  const header = document.createElement("div");
  header.className = "gl-dialog-header";

  const titleElement = document.createElement("ui-dialog-title");
  titleElement.className = "gl-dialog-title";
  titleElement.textContent = options.title;

  const closeWrapper = document.createElement("ui-dialog-close");
  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "gl-dialog-close";
  closeBtn.setAttribute("aria-label", "Close dialog");
  closeBtn.textContent = "×";
  closeWrapper.appendChild(closeBtn);

  header.appendChild(titleElement);
  header.appendChild(closeWrapper);

  const descriptionElement = document.createElement("ui-dialog-description");
  descriptionElement.className = "gl-dialog-description";
  descriptionElement.textContent = options.description ?? "";
  descriptionElement.hidden = !options.description;

  const body = document.createElement("div");
  body.className = "gl-dialog-body";

  const footer = document.createElement("div");
  footer.className = "gl-dialog-footer";

  content.appendChild(header);
  content.appendChild(descriptionElement);
  content.appendChild(body);
  content.appendChild(footer);

  root.appendChild(backdrop);
  root.appendChild(content);

  let openState = false;
  let dismissible = options.dismissible !== false;
  const syncOpenState = (next: boolean) => {
    const changed = openState !== next;
    openState = next;
    if (changed) {
      options.onOpenChange?.(next);
    }
  };

  const setOpen = (next: boolean) => {
    if (next) {
      content.hidden = false;
      backdrop.hidden = false;
    }
    if (typeof root.api?.setOpen === "function") {
      root.api.setOpen(next);
    } else {
      root.open = next;
    }
    root.toggleAttribute("open", next);
    content.hidden = !next;
    backdrop.hidden = !next;
    if (next && content.hasAttribute("popover")) {
      try {
        if (!content.matches(":popover-open")) {
          content.showPopover();
        }
      } catch {
        // Fallback for environments (e.g. jsdom) without Popover API support where
        // the UA `[popover]:not(:popover-open)` rule forces `display: none`.
        content.removeAttribute("popover");
      }
    }
    syncOpenState(next);
  };

  // Start closed until explicitly opened.
  content.hidden = true;
  backdrop.hidden = true;

  const handleOpenChange = (event: Event) => {
    const detail = (event as CustomEvent<{ value?: boolean }>).detail;
    const next = Boolean(detail?.value);
    content.hidden = !next;
    backdrop.hidden = !next;
    syncOpenState(next);
  };

  const handleKeyDown = (event: KeyboardEvent) => {
    if (openState && event.key === "Escape" && dismissible) {
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
    }
  };

  const handleCloseClick = () => {
    if (dismissible) {
      setOpen(false);
    }
  };

  const handleBackdropClick = (event: MouseEvent) => {
    if (event.target === backdrop && dismissible) {
      setOpen(false);
    }
  };

  root.addEventListener("openchange", handleOpenChange);
  content.addEventListener("keydown", handleKeyDown);
  closeBtn.addEventListener("click", handleCloseClick);
  backdrop.addEventListener("click", handleBackdropClick);

  return {
    element: root,
    backdrop,
    content,
    titleElement,
    descriptionElement,
    body,
    footer,
    open() {
      setOpen(true);
    },
    close() {
      setOpen(false);
    },
    isOpen() {
      return openState;
    },
    setTitle(title: string) {
      titleElement.textContent = title;
    },
    setDescription(description: string) {
      descriptionElement.textContent = description;
      descriptionElement.hidden = description.length === 0;
    },
    setDismissible(next: boolean) {
      dismissible = next;
      if (next) {
        root.removeAttribute("dismissible");
      } else {
        root.setAttribute("dismissible", "false");
      }
      closeBtn.disabled = !next;
    },
    destroy() {
      root.removeEventListener("openchange", handleOpenChange);
      content.removeEventListener("keydown", handleKeyDown);
      closeBtn.removeEventListener("click", handleCloseClick);
      backdrop.removeEventListener("click", handleBackdropClick);
      content.remove();
      backdrop.remove();
      root.remove();
    },
  };
}
