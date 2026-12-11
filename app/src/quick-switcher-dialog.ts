import {
  createUiCommand,
  createUiDialog,
  createUiScrollArea,
  rankCommandItems,
  type UiCommandItemSpec,
} from "./ui/index.ts";

export type QuickSwitcherTarget =
  | { readonly kind: "file"; readonly absPath: string }
  | {
      readonly kind: "session";
      readonly voiceProject: string;
      readonly sessionId: string;
      readonly afterPath: string;
      readonly beforePath?: string | null;
      readonly origin?: string | null;
      readonly section?: string | null;
      readonly title?: string;
      readonly readOnly?: boolean;
    };

export interface QuickSwitcherItem {
  readonly id: string;
  readonly title: string;
  readonly subtitle: string;
  readonly target: QuickSwitcherTarget;
}

export interface QuickSwitcherHandlers {
  readonly onSelect: (item: QuickSwitcherItem) => Promise<void> | void;
  readonly onDismiss: () => void;
}

export interface QuickSwitcherHandle {
  readonly element: HTMLElement;
  open(items: readonly QuickSwitcherItem[]): void;
  close(options?: { suppressDismiss?: boolean }): void;
  isOpen(): boolean;
  setQuery(query: string): void;
  getVisibleItems(): readonly QuickSwitcherItem[];
  destroy(): void;
}

/**
 * Filter and rank quick switcher items using UI SDK `fuzzyScore`.
 */
export function filterQuickSwitcherItems(
  items: readonly QuickSwitcherItem[],
  query: string,
): QuickSwitcherItem[] {
  const byId = new Map(items.map((item) => [item.id, item]));
  const specs: UiCommandItemSpec[] = items.map((item) => ({
    id: item.id,
    label: item.title,
    subtitle: item.subtitle,
  }));
  return rankCommandItems(specs, query, { tieBreakById: true })
    .map((spec) => byId.get(spec.id))
    .filter((item): item is QuickSwitcherItem => item !== undefined);
}

export function createQuickSwitcherDialog(
  parent: HTMLElement,
  handlers: QuickSwitcherHandlers,
): QuickSwitcherHandle {
  let itemById = new Map<string, QuickSwitcherItem>();
  let suppressNextDismiss = false;

  const dialog = createUiDialog({
    title: "Go to File or Session",
    className: "gl-search-dialog gl-quick-switcher-dialog",
    contentTestId: "quick-switcher-dialog",
    onOpenChange: (open) => {
      if (!open) {
        const suppress = suppressNextDismiss;
        suppressNextDismiss = false;
        if (!suppress) {
          handlers.onDismiss();
        }
      }
    },
  });

  const command = createUiCommand({
    inputLabel: "Go to file or session",
    placeholder: "Search files and sessions",
    listLabel: "Files and sessions",
    filterMode: "fuzzy",
    highlightMode: "fuzzy",
    tieBreakById: true,
    emptyMessage: "No matching files or sessions",
    inputTestId: "quick-switcher-input",
    listTestId: "quick-switcher-list",
    onSelect: (spec) => {
      const item = itemById.get(spec.id);
      if (!item) {
        return;
      }
      suppressNextDismiss = true;
      dialog.close();
      void Promise.resolve(handlers.onSelect(item)).finally(() => {
        handlers.onDismiss();
      });
    },
    onEscape: () => {
      dialog.close();
    },
  });

  const scrollArea = createUiScrollArea({
    ariaLabel: "Files and sessions list",
    className: "gl-command-scroll",
  });
  scrollArea.content.appendChild(command.list);
  scrollArea.content.appendChild(command.emptyElement);
  command.element.appendChild(scrollArea.element);

  dialog.body.appendChild(command.element);
  dialog.footer.hidden = true;
  parent.appendChild(dialog.element);

  return {
    element: dialog.element,
    open(items: readonly QuickSwitcherItem[]) {
      itemById = new Map(items.map((item) => [item.id, item]));
      command.reset(
        items.map((item) => ({
          id: item.id,
          label: item.title,
          subtitle: item.subtitle,
        })),
        "",
      );
      dialog.open();
      command.focusInput();
    },
    close(closeOpts) {
      if (closeOpts?.suppressDismiss) {
        suppressNextDismiss = true;
      }
      dialog.close();
    },
    isOpen() {
      return dialog.isOpen();
    },
    setQuery(query: string) {
      command.setQuery(query, { notify: true });
    },
    getVisibleItems() {
      return command
        .getVisibleItems()
        .map((spec) => itemById.get(spec.id))
        .filter((item): item is QuickSwitcherItem => item !== undefined);
    },
    destroy() {
      command.destroy();
      dialog.destroy();
    },
  };
}
