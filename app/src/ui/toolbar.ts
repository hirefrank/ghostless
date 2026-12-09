import "@ui-sdk/web/toolbar";
import type { UiToolbarElement } from "@ui-sdk/web/toolbar";

export interface UiToolbarButtonItem {
  readonly kind: "button";
  readonly id: string;
  readonly label: string;
  readonly ariaLabel?: string;
  readonly disabled?: boolean;
  readonly active?: boolean;
  readonly onClick: () => void;
}

export interface UiToolbarSeparatorItem {
  readonly kind: "separator";
}

export type UiToolbarItem = UiToolbarButtonItem | UiToolbarSeparatorItem;

export interface UiToolbarOptions {
  ariaLabel: string;
  items: readonly UiToolbarItem[];
  buttonClassName?: string;
}

export interface UiToolbarHandle {
  readonly element: UiToolbarElement;
  getButton(id: string): HTMLButtonElement | undefined;
  setActive(id: string, active: boolean): void;
  setDisabled(id: string, disabled: boolean): void;
}

export function createUiToolbar(options: UiToolbarOptions): UiToolbarHandle {
  const toolbar = document.createElement("ui-toolbar") as UiToolbarElement;
  toolbar.setAttribute("aria-label", options.ariaLabel);

  const buttons = new Map<string, { wrapper: HTMLElement; button: HTMLButtonElement }>();

  for (const item of options.items) {
    if (item.kind === "separator") {
      const sep = document.createElement("ui-toolbar-separator");
      toolbar.appendChild(sep);
      continue;
    }

    const wrapper = document.createElement("ui-toolbar-button");
    if (item.disabled) {
      wrapper.setAttribute("disabled", "");
    }

    const button = document.createElement("button");
    button.type = "button";
    button.textContent = item.label;
    button.dataset["toolbarItem"] = item.id;
    if (item.ariaLabel) {
      button.setAttribute("aria-label", item.ariaLabel);
    }
    if (options.buttonClassName) {
      button.className = options.buttonClassName;
    }
    if (item.active !== undefined) {
      button.dataset["active"] = String(item.active);
    }
    button.addEventListener("click", () => {
      if (!wrapper.hasAttribute("disabled")) {
        item.onClick();
      }
    });

    wrapper.appendChild(button);
    toolbar.appendChild(wrapper);
    buttons.set(item.id, { wrapper, button });
  }

  return {
    element: toolbar,
    getButton(id: string) {
      return buttons.get(id)?.button;
    },
    setActive(id: string, active: boolean) {
      const entry = buttons.get(id);
      if (entry) {
        entry.button.dataset["active"] = String(active);
      }
    },
    setDisabled(id: string, disabled: boolean) {
      const entry = buttons.get(id);
      if (entry) {
        entry.wrapper.toggleAttribute("disabled", disabled);
      }
    },
  };
}
