import "@ui-sdk/web/toggle";
import type { UiToggleGroupElement } from "@ui-sdk/web/toggle";

export interface UiSegmentedControlOption<T extends string = string> {
  readonly value: T;
  readonly label: string;
  readonly testId?: string;
  readonly disabled?: boolean;
}

export interface UiSegmentedControlOptions<T extends string = string> {
  readonly ariaLabel: string;
  readonly options: readonly UiSegmentedControlOption<T>[];
  readonly defaultValue: T;
  readonly className?: string;
  readonly testId?: string;
  readonly onChange?: (value: T) => void;
}

export interface UiSegmentedControlHandle<T extends string = string> {
  readonly element: UiToggleGroupElement;
  getValue(): T;
  setValue(value: T): void;
  getOptionElement(value: T): HTMLButtonElement | undefined;
  destroy(): void;
}

/**
 * Single-choice segmented control built on `@stable` `@ui-sdk/web/toggle-group`
 * (`<ui-toggle-group>` + `<ui-toggle>`), avoiding `@experimental`
 * `ElementInternals.setFormValue` dependencies across jsdom and WebKitGTK.
 */
export function createUiSegmentedControl<T extends string = string>(
  options: UiSegmentedControlOptions<T>,
): UiSegmentedControlHandle<T> {
  const root = document.createElement(
    "ui-toggle-group",
  ) as UiToggleGroupElement;
  root.className = options.className
    ? `gl-segmented ${options.className}`
    : "gl-segmented";
  root.setAttribute("aria-label", options.ariaLabel);
  root.setAttribute("deselectable", "false");
  root.setAttribute("default-value", options.defaultValue);
  if (options.testId) {
    root.dataset["testid"] = options.testId;
  }

  let currentValue: T = options.defaultValue;
  let suppressChange = false;
  const buttonElements = new Map<T, HTMLButtonElement>();
  const clickHandlers: Array<{ el: HTMLButtonElement; fn: () => void }> = [];

  const syncSelected = () => {
    for (const [val, btn] of buttonElements.entries()) {
      const selected = val === currentValue;
      btn.dataset["selected"] = selected ? "true" : "false";
      btn.setAttribute("aria-pressed", String(selected));
    }
  };

  for (const item of options.options) {
    const toggleEl = document.createElement("ui-toggle");
    toggleEl.setAttribute("value", item.value);
    if (item.disabled) {
      toggleEl.setAttribute("disabled", "");
    }

    const button = document.createElement("button");
    button.type = "button";
    button.className = "gl-segmented-item";
    button.textContent = item.label;
    if (item.disabled) {
      button.disabled = true;
    }
    if (item.testId) {
      button.dataset["testid"] = item.testId;
    }

    const onClick = () => {
      if (item.disabled || currentValue === item.value) {
        return;
      }
      setValueInternal(item.value, true);
    };
    button.addEventListener("click", onClick);
    clickHandlers.push({ el: button, fn: onClick });
    buttonElements.set(item.value, button);

    toggleEl.appendChild(button);
    root.appendChild(toggleEl);
  }

  syncSelected();

  const onValueChange = (event: Event) => {
    if (suppressChange) {
      return;
    }
    const detail = (event as CustomEvent<{ value?: string[] | string | null }>)
      .detail;
    const raw = Array.isArray(detail?.value) ? detail.value[0] : detail?.value;
    if (typeof raw === "string" && buttonElements.has(raw as T)) {
      const next = raw as T;
      if (next !== currentValue) {
        currentValue = next;
        syncSelected();
        options.onChange?.(next);
      }
    }
  };

  root.addEventListener("valuechange", onValueChange);

  const setValueInternal = (value: T, emit: boolean) => {
    if (!buttonElements.has(value)) {
      return;
    }
    const changed = currentValue !== value;
    currentValue = value;
    syncSelected();
    suppressChange = true;
    try {
      if (typeof root.api?.setValue === "function") {
        root.api.setValue([value]);
      } else {
        root.setAttribute("value", value);
      }
    } finally {
      suppressChange = false;
    }
    if (emit && changed) {
      options.onChange?.(value);
    }
  };

  return {
    element: root,
    getValue() {
      return currentValue;
    },
    setValue(value: T) {
      setValueInternal(value, false);
    },
    getOptionElement(value: T) {
      return buttonElements.get(value);
    },
    destroy() {
      root.removeEventListener("valuechange", onValueChange);
      for (const { el, fn } of clickHandlers) {
        el.removeEventListener("click", fn);
      }
      root.remove();
    },
  };
}
