import "@ui-sdk/web/tabs";
import type { UiTabsElement } from "@ui-sdk/web/tabs";

export interface UiTabSpec {
  readonly id: string;
  readonly label: string;
  readonly disabled?: boolean;
}

export interface UiTabsOptions {
  ariaLabel: string;
  tabs: readonly UiTabSpec[];
  defaultValue?: string;
  tabClassName?: string;
  onChange?: (tabId: string) => void;
}

export interface UiTabsHandle {
  readonly element: UiTabsElement;
  readonly list: HTMLElement;
  getValue(): string | null;
  select(tabId: string): void;
  setTabLabel(tabId: string, label: string): void;
  getTabButton(tabId: string): HTMLButtonElement | undefined;
}

export function createUiTabs(options: UiTabsOptions): UiTabsHandle {
  const root = document.createElement("ui-tabs") as UiTabsElement;
  root.className = "gl-tabs-root";
  const initialValue = options.defaultValue ?? options.tabs[0]?.id;
  if (initialValue) {
    root.setAttribute("default-value", initialValue);
  }

  const list = document.createElement("ui-tabs-list");
  list.setAttribute("aria-label", options.ariaLabel);

  const buttons = new Map<string, HTMLButtonElement>();
  let currentValue: string | null = initialValue ?? null;

  for (const tab of options.tabs) {
    const tabEl = document.createElement("ui-tabs-tab");
    tabEl.setAttribute("value", tab.id);
    if (tab.disabled) {
      tabEl.setAttribute("disabled", "");
    }

    const button = document.createElement("button");
    button.type = "button";
    button.textContent = tab.label;
    button.dataset["tabId"] = tab.id;
    if (options.tabClassName) {
      button.className = options.tabClassName;
    }

    tabEl.appendChild(button);
    list.appendChild(tabEl);
    buttons.set(tab.id, button);
  }

  root.appendChild(list);

  root.addEventListener("valuechange", (event) => {
    const next = event.detail.value;
    if (typeof next === "string") {
      currentValue = next;
      options.onChange?.(next);
    }
  });

  return {
    element: root,
    list,
    getValue() {
      const live = root.value;
      return typeof live === "string" ? live : currentValue;
    },
    select(tabId: string) {
      currentValue = tabId;
      if (root.api && typeof root.api.select === "function") {
        root.api.select(tabId);
      } else {
        root.setAttribute("value", tabId);
        options.onChange?.(tabId);
      }
    },
    setTabLabel(tabId: string, label: string) {
      const btn = buttons.get(tabId);
      if (btn) {
        btn.textContent = label;
      }
    },
    getTabButton(tabId: string) {
      return buttons.get(tabId);
    },
  };
}
