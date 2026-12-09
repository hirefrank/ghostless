import {
  createUiCommand,
  createUiDialog,
  createUiScrollArea,
  rankCommandItems,
  type UiCommandItemSpec,
} from "./ui/index.ts";

export interface PaletteCommandEntry {
  readonly id: string;
  readonly name: string;
  readonly shortcut?: string;
  readonly keywords?: readonly string[];
  readonly enabled: boolean;
  /**
   * When true, choosing this command opens another overlay/modal, so the
   * palette must not force focus back to the document surface after executing.
   */
  readonly keepsOverlayFocus?: boolean;
  readonly run: () => Promise<void> | void;
}

export interface CommandPaletteHandlers {
  readonly onDismiss: () => void;
}

export interface CommandPaletteHandle {
  readonly element: HTMLElement;
  open(commands: readonly PaletteCommandEntry[]): void;
  close(options?: { suppressDismiss?: boolean }): void;
  isOpen(): boolean;
  setQuery(query: string): void;
  getVisibleCommands(): readonly PaletteCommandEntry[];
  getHighlightedId(): string | null;
  destroy(): void;
}

/**
 * Filter and rank palette commands using UI SDK `fuzzyScore`.
 * Preserves disabled commands in the ranked output (matching `editor/src/state/commands.rs`),
 * while UI navigation skips disabled entries.
 */
export function filterPaletteCommands(
  commands: readonly PaletteCommandEntry[],
  query: string,
): PaletteCommandEntry[] {
  const byId = new Map(commands.map((cmd) => [cmd.id, cmd]));
  const specs: UiCommandItemSpec[] = commands.map((cmd) => ({
    id: cmd.id,
    label: cmd.name,
    ...(cmd.keywords ? { keywords: cmd.keywords } : {}),
    ...(cmd.shortcut ? { shortcut: cmd.shortcut } : {}),
    disabled: !cmd.enabled,
  }));
  return rankCommandItems(specs, query)
    .map((spec) => byId.get(spec.id))
    .filter((cmd): cmd is PaletteCommandEntry => cmd !== undefined);
}

export function createCommandPaletteDialog(
  parent: HTMLElement,
  handlers: CommandPaletteHandlers,
): CommandPaletteHandle {
  let commandById = new Map<string, PaletteCommandEntry>();
  let suppressNextDismiss = false;

  const dialog = createUiDialog({
    title: "Command Palette",
    className: "gl-search-dialog gl-command-palette-dialog",
    contentTestId: "command-palette-dialog",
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
    inputLabel: "Search commands",
    placeholder: "Type a command",
    listLabel: "Commands",
    filterMode: "fuzzy",
    highlightMode: "fuzzy",
    emptyMessage: "No matching commands",
    inputTestId: "command-palette-input",
    listTestId: "command-palette-list",
    onSelect: (spec) => {
      const entry = commandById.get(spec.id);
      if (!entry || !entry.enabled) {
        return;
      }
      suppressNextDismiss = true;
      dialog.close();
      void Promise.resolve(entry.run()).finally(() => {
        if (!entry.keepsOverlayFocus) {
          handlers.onDismiss();
        }
      });
    },
    onEscape: () => {
      dialog.close();
    },
  });

  const scrollArea = createUiScrollArea({
    ariaLabel: "Command palette results",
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
    open(commands: readonly PaletteCommandEntry[]) {
      commandById = new Map(commands.map((entry) => [entry.id, entry]));
      command.reset(
        commands.map((entry) => ({
          id: entry.id,
          label: entry.name,
          ...(entry.keywords ? { keywords: entry.keywords } : {}),
          ...(entry.shortcut ? { shortcut: entry.shortcut } : {}),
          disabled: !entry.enabled,
          highlightTarget: "label",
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
    getVisibleCommands() {
      return command
        .getVisibleItems()
        .map((spec) => commandById.get(spec.id))
        .filter((entry): entry is PaletteCommandEntry => entry !== undefined);
    },
    getHighlightedId() {
      return command.getHighlightedId();
    },
    destroy() {
      command.destroy();
      dialog.destroy();
    },
  };
}
