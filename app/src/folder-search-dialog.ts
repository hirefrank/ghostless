import { SearchQuery } from "@codemirror/search";
import { Text } from "@codemirror/state";
import type { FolderSearchMatch, FolderSearchResult } from "./ipc.ts";
import {
  createUiCommand,
  createUiDialog,
  createUiScrollArea,
  type UiCommandItemSpec,
} from "./ui/index.ts";

export interface LocatedFolderMatch {
  readonly from: number;
  readonly to: number;
  readonly sameLine: boolean;
}

/**
 * Locate a `FolderSearchMatch` inside the currently loaded document text,
 * mirroring `editor/src/quick_open.rs::FolderMatch::locate`.
 *
 * Returns UTF-16 CodeMirror offsets `{ from, to, sameLine }`, or `null` if
 * the query no longer matches anywhere in `text`.
 */
export function locateFolderMatch(
  text: string,
  query: string,
  hit: FolderSearchMatch,
): LocatedFolderMatch | null {
  if (query.length === 0) {
    return null;
  }
  const rawLines = text.split(/\r\n?|\n/);
  const doc = Text.of(rawLines);
  const sq = new SearchQuery({
    search: query,
    caseSensitive: false,
    wholeWord: false,
    literal: true,
    regexp: false,
  });
  const matches: Array<{ from: number; to: number }> = [];
  const cursor = sq.getCursor(doc);
  for (;;) {
    const step = cursor.next();
    if (step.done) {
      break;
    }
    matches.push({ from: step.value.from, to: step.value.to });
  }
  if (matches.length === 0) {
    return null;
  }

  // Compute expected UTF-16 column from hit's UTF-8 byte_column within hit.sourceLine.
  let expectedUtf16Col: number | null = null;
  if (hit.byteColumn >= 0) {
    const bytes = new TextEncoder().encode(hit.sourceLine);
    if (hit.byteColumn <= bytes.length) {
      const prefix = new TextDecoder().decode(bytes.slice(0, hit.byteColumn));
      expectedUtf16Col = prefix.length;
    }
  }

  let bestMoved: { distance: number; match: { from: number; to: number } } | null = null;
  let offset = 0;
  for (let lineIdx = 0; lineIdx < rawLines.length; lineIdx++) {
    const trimmedLine = rawLines[lineIdx]!;
    if (trimmedLine === hit.sourceLine && expectedUtf16Col !== null) {
      const targetStart = offset + expectedUtf16Col;
      const exact = matches.find((m) => m.from === targetStart);
      if (exact) {
        const distance = Math.abs(lineIdx + 1 - hit.lineNo);
        if (distance === 0) {
          return { from: exact.from, to: exact.to, sameLine: true };
        }
        if (bestMoved === null || distance < bestMoved.distance) {
          bestMoved = { distance, match: exact };
        }
      }
    }
    offset += trimmedLine.length + 1;
  }

  if (bestMoved !== null) {
    return { from: bestMoved.match.from, to: bestMoved.match.to, sameLine: false };
  }

  // Adjust Rust's raw CRLF UTF-16 offset into CodeMirror's LF-normalized offset space.
  let crBefore = 0;
  const limit = Math.min(hit.utf16Offset, text.length);
  for (let i = 0; i < limit; i++) {
    if (text.charCodeAt(i) === 13 && text.charCodeAt(i + 1) === 10) {
      crBefore += 1;
    }
  }
  const normalizedHitOffset = Math.max(0, hit.utf16Offset - crBefore);

  let closest = matches[0]!;
  let closestDist = Math.abs(closest.from - normalizedHitOffset);
  for (let i = 1; i < matches.length; i++) {
    const candidate = matches[i]!;
    const dist = Math.abs(candidate.from - normalizedHitOffset);
    if (dist < closestDist) {
      closest = candidate;
      closestDist = dist;
    }
  }
  return { from: closest.from, to: closest.to, sameLine: false };
}

export interface FolderSearchDialogHandlers {
  readonly debounceMs?: number;
  readonly onSearch: (query: string, requestId: number) => Promise<FolderSearchResult>;
  readonly onCancel: () => Promise<unknown> | void;
  readonly onSelectMatch: (
    hit: FolderSearchMatch,
    query: string,
  ) => Promise<boolean | string>;
  readonly onDismiss: () => void;
}

export interface FolderSearchDialogHandle {
  readonly element: HTMLElement;
  open(): void;
  close(options?: { suppressDismiss?: boolean }): void;
  isOpen(): boolean;
  setQuery(query: string): void;
  getMatches(): readonly FolderSearchMatch[];
  getStatusText(): string;
  destroy(): void;
}

export function createFolderSearchDialog(
  parent: HTMLElement,
  handlers: FolderSearchDialogHandlers,
): FolderSearchDialogHandle {
  const debounceMs = handlers.debounceMs ?? 200;

  let activeRequestSeq = 0;
  let pendingTimer: ReturnType<typeof setTimeout> | null = null;
  let inFlightRequestId: number | null = null;
  let currentMatches: FolderSearchMatch[] = [];
  let customMessage: string | null = null;
  let truncated = false;
  let suppressNextDismiss = false;
  let destroyed = false;

  const clearTimer = () => {
    if (pendingTimer !== null) {
      clearTimeout(pendingTimer);
      pendingTimer = null;
    }
  };

  const cancelActiveSearch = () => {
    clearTimer();
    activeRequestSeq += 1;
    inFlightRequestId = null;
    void Promise.resolve(handlers.onCancel()).catch(() => {});
  };

  const toCommandItems = (matches: readonly FolderSearchMatch[]): UiCommandItemSpec[] =>
    matches.map((hit, index) => ({
      id: `${index}:${hit.relPath}:${hit.lineNo}:${hit.byteOffset}`,
      label: `${hit.relPath}:${hit.lineNo}`,
      subtitle: hit.preview,
      highlightTarget: "subtitle",
    }));

  const updateStatus = () => {
    const query = command.getQuery();
    if (pendingTimer !== null || inFlightRequestId !== null) {
      command.setStatus("Searching…");
      return;
    }
    if (customMessage) {
      command.setStatus(customMessage);
      return;
    }
    if (Array.from(query).length < 2) {
      command.setStatus("Type at least two characters");
      return;
    }
    if (currentMatches.length === 0) {
      command.setStatus("No matches");
      return;
    }
    const label = `${currentMatches.length} ${currentMatches.length === 1 ? "match" : "matches"}`;
    command.setStatus(truncated ? `${label} (limit reached)` : label);
  };

  const runSearch = async (query: string, requestId: number) => {
    inFlightRequestId = requestId;
    updateStatus();
    try {
      const result = await handlers.onSearch(query, requestId);
      if (
        destroyed ||
        !dialog.isOpen() ||
        inFlightRequestId !== requestId ||
        result.requestId !== requestId ||
        result.cancelled
      ) {
        return;
      }
      inFlightRequestId = null;
      currentMatches = [...result.matches];
      truncated = result.truncated;
      customMessage = null;
      command.setItems(toCommandItems(currentMatches));
      updateStatus();
    } catch (error) {
      if (destroyed || !dialog.isOpen() || inFlightRequestId !== requestId) {
        return;
      }
      inFlightRequestId = null;
      currentMatches = [];
      truncated = false;
      customMessage = error instanceof Error ? error.message : String(error);
      command.setItems([]);
      updateStatus();
    }
  };

  const scheduleSearch = (query: string) => {
    cancelActiveSearch();
    currentMatches = [];
    truncated = false;
    customMessage = null;
    command.setItems([]);

    if (Array.from(query).length < 2) {
      updateStatus();
      return;
    }

    const requestId = activeRequestSeq;
    if (debounceMs <= 0) {
      void runSearch(query, requestId);
      return;
    }
    pendingTimer = setTimeout(() => {
      pendingTimer = null;
      if (!destroyed && dialog.isOpen() && activeRequestSeq === requestId) {
        void runSearch(query, requestId);
      }
    }, debounceMs);
    updateStatus();
  };

  const dialog = createUiDialog({
    title: "Search in Workspace",
    className: "gl-search-dialog gl-folder-search-dialog",
    contentTestId: "folder-search-dialog",
    onOpenChange: (open) => {
      if (!open) {
        cancelActiveSearch();
        currentMatches = [];
        truncated = false;
        customMessage = null;
        const suppress = suppressNextDismiss;
        suppressNextDismiss = false;
        if (!suppress) {
          handlers.onDismiss();
        }
      }
    },
  });

  const command = createUiCommand({
    inputLabel: "Search in workspace",
    placeholder: "Search text in files",
    listLabel: "Workspace search results",
    filterMode: "external",
    highlightMode: "contains",
    emptyMessage: "",
    inputTestId: "folder-search-input",
    listTestId: "folder-search-list",
    statusTestId: "folder-search-status",
    onQueryChange: (query) => {
      scheduleSearch(query);
    },
    onSelect: (item) => {
      const idx = Number.parseInt(item.id.split(":")[0] ?? "-1", 10);
      const hit = Number.isInteger(idx) && idx >= 0 ? currentMatches[idx] : undefined;
      if (!hit) {
        return;
      }
      const query = command.getQuery();
      void handlers.onSelectMatch(hit, query).then((outcome) => {
        if (destroyed || !dialog.isOpen()) {
          return;
        }
        if (outcome === true) {
          suppressNextDismiss = true;
          dialog.close();
          handlers.onDismiss();
        } else {
          const message =
            typeof outcome === "string" && outcome.length > 0
              ? outcome
              : "That match is no longer in the file.";
          scheduleSearch(query);
          customMessage = message;
          updateStatus();
        }
      });
    },
    onEscape: () => {
      dialog.close();
    },
  });

  const scrollArea = createUiScrollArea({
    ariaLabel: "Workspace search matches",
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
    open() {
      cancelActiveSearch();
      currentMatches = [];
      truncated = false;
      customMessage = null;
      command.reset([], "");
      dialog.open();
      updateStatus();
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
    getMatches() {
      return currentMatches;
    },
    getStatusText() {
      return command.statusElement.textContent ?? "";
    },
    destroy() {
      destroyed = true;
      cancelActiveSearch();
      command.destroy();
      dialog.destroy();
    },
  };
}
