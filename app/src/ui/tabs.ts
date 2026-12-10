import "@ui-sdk/web/tabs";
import type { UiTabsElement } from "@ui-sdk/web/tabs";

export interface UiTabSpec {
  readonly id: string;
  readonly label: string;
  readonly title?: string;
  readonly dirty?: boolean;
  readonly readOnly?: boolean;
  readonly closable?: boolean;
  readonly disabled?: boolean;
}

export interface UiTabsOptions {
  ariaLabel: string;
  tabs: readonly UiTabSpec[];
  defaultValue?: string;
  tabClassName?: string;
  onChange?: (tabId: string) => void;
  onClose?: (tabId: string) => void;
}

export interface UiTabsHandle {
  readonly element: UiTabsElement;
  readonly list: HTMLElement;
  getValue(): string | null;
  select(tabId: string): void;
  setTabLabel(tabId: string, label: string): void;
  setTabs(tabs: readonly UiTabSpec[], activeId?: string | null): void;
  getTabButton(tabId: string): HTMLButtonElement | undefined;
}

function formatTabLabel(tab: UiTabSpec): string {
  return tab.dirty ? `${tab.label} •` : tab.label;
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
  let suppressChangeEvent = false;

  const renderTabs = (tabs: readonly UiTabSpec[]) => {
    list.replaceChildren();
    buttons.clear();

    for (const tab of tabs) {
      const tabEl = document.createElement("ui-tabs-tab");
      tabEl.setAttribute("value", tab.id);
      if (tab.disabled) {
        tabEl.setAttribute("disabled", "");
      }

      const button = document.createElement("button");
      button.type = "button";
      button.textContent = formatTabLabel(tab);
      button.dataset["tabId"] = tab.id;
      if (tab.title) {
        button.title = tab.title;
      }
      if (tab.dirty) {
        button.dataset["dirty"] = "true";
      }
      if (tab.readOnly) {
        button.dataset["readonly"] = "true";
      }
      if (options.tabClassName) {
        button.className = options.tabClassName;
      }
      button.addEventListener("click", () => {
        if (currentValue !== tab.id) {
          currentValue = tab.id;
          syncSelectedAttribute();
          options.onChange?.(tab.id);
        }
      });

      tabEl.appendChild(button);

      if (tab.closable && options.onClose) {
        const closeBtn = document.createElement("button");
        closeBtn.type = "button";
        closeBtn.className = "gl-tab-close";
        closeBtn.textContent = "×";
        closeBtn.setAttribute("aria-label", `Close ${tab.label}`);
        closeBtn.dataset["closeTab"] = tab.id;
        closeBtn.addEventListener("click", (event) => {
          event.stopPropagation();
          options.onClose?.(tab.id);
        });
        tabEl.appendChild(closeBtn);
      }

      list.appendChild(tabEl);
      buttons.set(tab.id, button);
    }
    syncSelectedAttribute();
  };

  const syncSelectedAttribute = () => {
    for (const [id, button] of buttons.entries()) {
      if (id === currentValue) {
        button.dataset["selected"] = "";
      } else {
        delete button.dataset["selected"];
      }
    }
  };

  renderTabs(options.tabs);
  root.appendChild(list);

  root.addEventListener("valuechange", (event) => {
    if (suppressChangeEvent) {
      return;
    }
    const next = event.detail.value;
    if (typeof next === "string") {
      currentValue = next;
      syncSelectedAttribute();
      options.onChange?.(next);
    }
  });

  const selectInternal = (tabId: string, emit: boolean) => {
    suppressChangeEvent = !emit;
    try {
      if (root.api && typeof root.api.select === "function") {
        root.api.select(tabId);
        currentValue = tabId;
        syncSelectedAttribute();
      } else {
        currentValue = tabId;
        syncSelectedAttribute();
        root.setAttribute("value", tabId);
        if (emit) {
          options.onChange?.(tabId);
        }
      }
    } finally {
      suppressChangeEvent = false;
    }
  };

  return {
    element: root,
    list,
    getValue() {
      const live = root.value;
      return typeof live === "string" ? live : currentValue;
    },
    select(tabId: string) {
      // Programmatic sync (e.g. after a tab switch): never emit onChange, or
      // the caller re-enters its own activation with a stale document.
      selectInternal(tabId, false);
    },
    setTabLabel(tabId: string, label: string) {
      const btn = buttons.get(tabId);
      if (btn) {
        btn.textContent = label;
      }
    },
    setTabs(tabs: readonly UiTabSpec[], activeId?: string | null) {
      renderTabs(tabs);
      const nextActive =
        activeId !== undefined
          ? activeId
          : currentValue && tabs.some((tab) => tab.id === currentValue)
            ? currentValue
            : (tabs[0]?.id ?? null);
      currentValue = nextActive;
      syncSelectedAttribute();
      if (nextActive) {
        selectInternal(nextActive, false);
      }
    },
    getTabButton(tabId: string) {
      return buttons.get(tabId);
    },
  };
}
