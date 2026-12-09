import "@ui-sdk/web/button";
import type { UiButtonElement } from "@ui-sdk/web/button";

export interface UiButtonOptions {
  label: string;
  ariaLabel?: string;
  className?: string;
  disabled?: boolean;
  active?: boolean;
  onAction?: () => void | Promise<void>;
}

export interface UiButtonHandle {
  readonly element: UiButtonElement;
  readonly button: HTMLButtonElement;
  setDisabled(disabled: boolean): void;
  setActive(active: boolean): void;
  setLabel(label: string): void;
}

export function createUiButton(options: UiButtonOptions): UiButtonHandle {
  const root = document.createElement("ui-button") as UiButtonElement;
  if (options.disabled) {
    root.setAttribute("disabled", "");
  }

  const button = document.createElement("button");
  button.type = "button";
  button.textContent = options.label;
  if (options.disabled) {
    button.disabled = true;
  }
  if (options.ariaLabel) {
    button.setAttribute("aria-label", options.ariaLabel);
  }
  if (options.className) {
    button.className = options.className;
  }
  if (options.active !== undefined) {
    button.dataset["active"] = String(options.active);
  }

  root.appendChild(button);

  if (options.onAction) {
    const onAction = options.onAction;
    root.addEventListener("action", (event) => {
      const result = onAction();
      if (result instanceof Promise) {
        event.detail.waitUntil(result);
      }
    });
  }

  return {
    element: root,
    button,
    setDisabled(disabled: boolean) {
      root.toggleAttribute("disabled", disabled);
      button.disabled = disabled;
    },
    setActive(active: boolean) {
      button.dataset["active"] = String(active);
    },
    setLabel(label: string) {
      button.textContent = label;
    },
  };
}
