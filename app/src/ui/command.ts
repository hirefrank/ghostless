import { isComposing } from "@ui-sdk/core";
import {
  fuzzyScore,
  matchRanges,
  matchSegments,
  type MatchRange,
  type MatchSegment,
} from "@ui-sdk/core/text-match";
import "@ui-sdk/web/command";
import type { UiCommandElement } from "@ui-sdk/web/command";

export { fuzzyScore, isComposing, matchRanges, matchSegments };
export type { MatchRange, MatchSegment };

export type UiCommandFilterMode = "fuzzy" | "external";
export type UiCommandHighlightMode = "fuzzy" | "contains" | "startsWith";

export interface UiCommandItemSpec {
  readonly id: string;
  readonly label: string;
  readonly subtitle?: string;
  readonly keywords?: readonly string[];
  readonly shortcut?: string;
  readonly disabled?: boolean;
  readonly highlightTarget?: "label" | "subtitle" | "both" | "none";
}

export interface UiCommandOptions {
  readonly inputLabel: string;
  readonly placeholder: string;
  readonly listLabel?: string;
  readonly filterMode?: UiCommandFilterMode;
  readonly highlightMode?: UiCommandHighlightMode;
  readonly tieBreakById?: boolean;
  readonly emptyMessage?: string;
  readonly className?: string;
  readonly inputTestId?: string;
  readonly listTestId?: string;
  readonly statusTestId?: string;
  readonly onQueryChange?: (query: string) => void;
  readonly onSelect?: (item: UiCommandItemSpec) => void;
  readonly onEscape?: () => void;
}

export interface UiCommandHandle {
  readonly element: UiCommandElement;
  readonly input: HTMLInputElement;
  readonly list: HTMLElement;
  readonly statusElement: HTMLElement;
  readonly emptyElement: HTMLElement;
  setItems(items: readonly UiCommandItemSpec[]): void;
  setQuery(query: string, options?: { notify?: boolean }): void;
  reset(items: readonly UiCommandItemSpec[], query?: string): void;
  getQuery(): string;
  setStatus(message: string): void;
  setEmptyMessage(message: string): void;
  getVisibleItems(): readonly UiCommandItemSpec[];
  getHighlightedId(): string | null;
  focusInput(): void;
  destroy(): void;
}

/**
 * Score a command/switcher item using `@ui-sdk/core/text-match`'s `fuzzyScore`.
 * Favors primary label (e.g. filename or command name) over subtitle/path/keywords.
 */
export function scoreCommandItem(item: UiCommandItemSpec, query: string): number {
  const trimmed = query.trim();
  if (trimmed.length === 0) {
    return 1;
  }

  let best = fuzzyScore(item.label, trimmed);

  if (item.subtitle) {
    const subScore = fuzzyScore(item.subtitle, trimmed) * 0.85;
    if (subScore > best) {
      best = subScore;
    }
    const combinedScore = fuzzyScore(`${item.subtitle} ${item.label}`, trimmed) * 0.8;
    if (combinedScore > best) {
      best = combinedScore;
    }
  }

  if (item.keywords) {
    for (const kw of item.keywords) {
      const kwScore = fuzzyScore(kw, trimmed) * 0.9;
      if (kwScore > best) {
        best = kwScore;
      }
    }
  }

  return best;
}

/**
 * Filter and rank items using `fuzzyScore`, preserving original order when query is empty.
 */
export function rankCommandItems(
  items: readonly UiCommandItemSpec[],
  query: string,
  options: { tieBreakById?: boolean } = {},
): UiCommandItemSpec[] {
  const trimmed = query.trim();
  if (trimmed.length === 0) {
    return [...items];
  }

  const scored: Array<{ score: number; index: number; item: UiCommandItemSpec }> = [];
  for (let index = 0; index < items.length; index++) {
    const item = items[index]!;
    const score = scoreCommandItem(item, trimmed);
    if (score > 0) {
      scored.push({ score, index, item });
    }
  }

  scored.sort((a, b) => {
    if (b.score !== a.score) {
      return b.score - a.score;
    }
    if (options.tieBreakById) {
      return a.item.id.localeCompare(b.item.id);
    }
    return a.index - b.index;
  });

  return scored.map((entry) => entry.item);
}

/**
 * Render `text` into `container` with `<mark class="gl-match-mark">` around
 * ranges computed by `@ui-sdk/core/text-match`'s `matchRanges` + `matchSegments`.
 */
export function renderHighlightedText(
  container: HTMLElement,
  text: string,
  query: string,
  mode: UiCommandHighlightMode = "fuzzy",
): void {
  container.replaceChildren();
  const trimmed = query.trim();
  if (trimmed.length === 0 || text.length === 0) {
    container.textContent = text;
    return;
  }

  const ranges = matchRanges(text, trimmed, mode);
  if (ranges.length === 0) {
    container.textContent = text;
    return;
  }

  const segments = matchSegments(text, ranges);
  for (const segment of segments) {
    if (segment.match) {
      const mark = document.createElement("mark");
      mark.className = "gl-match-mark";
      mark.textContent = segment.text;
      container.appendChild(mark);
    } else {
      container.appendChild(document.createTextNode(segment.text));
    }
  }
}

export function createUiCommand(options: UiCommandOptions): UiCommandHandle {
  const filterMode: UiCommandFilterMode = options.filterMode ?? "fuzzy";
  const highlightMode: UiCommandHighlightMode =
    options.highlightMode ?? (filterMode === "external" ? "contains" : "fuzzy");

  const root = document.createElement("ui-command") as UiCommandElement;
  root.className = options.className ? `gl-command ${options.className}` : "gl-command";
  // Disable built-in string-only filtering so our fuzzyScore / external Rust search owns ranking.
  root.filter = false;

  const inputWrap = document.createElement("ui-command-input");
  inputWrap.className = "gl-command-input-wrap";

  const input = document.createElement("input");
  input.type = "text";
  input.className = "gl-command-input";
  input.autocomplete = "off";
  input.spellcheck = false;
  input.setAttribute("aria-label", options.inputLabel);
  input.placeholder = options.placeholder;
  if (options.inputTestId) {
    input.dataset["testid"] = options.inputTestId;
  }
  inputWrap.appendChild(input);

  const statusElement = document.createElement("ui-command-status");
  statusElement.className = "gl-command-status";
  statusElement.hidden = true;
  if (options.statusTestId) {
    statusElement.dataset["testid"] = options.statusTestId;
  }

  const list = document.createElement("ui-command-list");
  list.className = "gl-command-list";
  list.setAttribute("role", "listbox");
  list.setAttribute("aria-label", options.listLabel ?? options.inputLabel);
  if (options.listTestId) {
    list.dataset["testid"] = options.listTestId;
  }

  const emptyElement = document.createElement("ui-command-empty");
  emptyElement.className = "gl-command-empty";
  emptyElement.textContent = options.emptyMessage ?? "No matches";
  emptyElement.hidden = true;

  root.appendChild(inputWrap);
  root.appendChild(statusElement);
  root.appendChild(list);
  root.appendChild(emptyElement);

  let sourceItems: readonly UiCommandItemSpec[] = [];
  let visibleItems: UiCommandItemSpec[] = [];
  let highlightedIndex: number = -1;
  let query = "";
  let statusText = "";
  let emptyText = options.emptyMessage ?? "No matches";
  const renderedRows: HTMLElement[] = [];

  const firstEnabledIndex = (): number =>
    visibleItems.findIndex((item) => !item.disabled);

  const lastEnabledIndex = (): number => {
    for (let i = visibleItems.length - 1; i >= 0; i--) {
      if (!visibleItems[i]?.disabled) {
        return i;
      }
    }
    return -1;
  };

  const syncHighlightDom = () => {
    for (let i = 0; i < renderedRows.length; i++) {
      const row = renderedRows[i]!;
      const active = i === highlightedIndex && !visibleItems[i]?.disabled;
      row.toggleAttribute("data-highlighted", active);
      row.setAttribute("aria-selected", active ? "true" : "false");
    }
    const activeRow =
      highlightedIndex >= 0 && highlightedIndex < renderedRows.length
        ? renderedRows[highlightedIndex]
        : null;
    if (activeRow && typeof activeRow.scrollIntoView === "function") {
      activeRow.scrollIntoView({ block: "nearest" });
    }
  };

  const stepHighlight = (delta: 1 | -1) => {
    const enabledIndices: number[] = [];
    for (let i = 0; i < visibleItems.length; i++) {
      if (!visibleItems[i]?.disabled) {
        enabledIndices.push(i);
      }
    }
    if (enabledIndices.length === 0) {
      highlightedIndex = -1;
      syncHighlightDom();
      return;
    }
    const pos = enabledIndices.indexOf(highlightedIndex);
    if (pos === -1) {
      highlightedIndex = delta > 0 ? enabledIndices[0]! : enabledIndices[enabledIndices.length - 1]!;
    } else {
      const nextPos = (pos + delta + enabledIndices.length) % enabledIndices.length;
      highlightedIndex = enabledIndices[nextPos]!;
    }
    syncHighlightDom();
  };

  const renderList = () => {
    visibleItems =
      filterMode === "fuzzy"
        ? rankCommandItems(sourceItems, query, {
            ...(options.tieBreakById ? { tieBreakById: true } : {}),
          })
        : [...sourceItems];

    // Remove existing rows cleanly before creating replacements.
    for (const existing of renderedRows) {
      existing.removeAttribute("value");
      existing.remove();
    }
    list.replaceChildren();
    renderedRows.length = 0;

    for (let index = 0; index < visibleItems.length; index++) {
      const item = visibleItems[index]!;
      const row = document.createElement("ui-command-item");
      row.className = "gl-command-item";
      row.setAttribute("role", "option");
      row.setAttribute("value", item.id);
      row.setAttribute("label", item.label);
      row.dataset["itemId"] = item.id;
      if (item.disabled) {
        row.setAttribute("disabled", "");
        row.setAttribute("aria-disabled", "true");
      }

      const highlightTarget =
        item.highlightTarget ?? (filterMode === "external" ? "subtitle" : "both");

      const primary = document.createElement("div");
      primary.className = "gl-command-item-main";

      const labelEl = document.createElement("ui-command-item-text");
      labelEl.className = "gl-command-item-label";
      if (highlightTarget === "label" || highlightTarget === "both") {
        renderHighlightedText(labelEl, item.label, query, highlightMode);
      } else {
        labelEl.textContent = item.label;
      }
      primary.appendChild(labelEl);

      if (item.subtitle) {
        const subEl = document.createElement("span");
        subEl.className = "gl-command-item-subtitle";
        if (highlightTarget === "subtitle" || highlightTarget === "both") {
          renderHighlightedText(subEl, item.subtitle, query, highlightMode);
        } else {
          subEl.textContent = item.subtitle;
        }
        primary.appendChild(subEl);
      }

      row.appendChild(primary);

      if (item.shortcut) {
        const shortcutEl = document.createElement("ui-command-shortcut");
        shortcutEl.className = "gl-command-shortcut";
        shortcutEl.textContent = item.shortcut;
        row.appendChild(shortcutEl);
      }

      row.addEventListener("pointerenter", () => {
        if (!item.disabled) {
          highlightedIndex = index;
          syncHighlightDom();
        }
      });

      row.addEventListener("click", (event) => {
        event.preventDefault();
        if (!item.disabled) {
          highlightedIndex = index;
          syncHighlightDom();
          options.onSelect?.(item);
        }
      });

      list.appendChild(row);
      renderedRows.push(row);
    }

    highlightedIndex = firstEnabledIndex();
    syncHighlightDom();

    const showEmpty = visibleItems.length === 0 && emptyText.length > 0 && statusText.length === 0;
    emptyElement.textContent = emptyText;
    emptyElement.hidden = !showEmpty;
  };

  const handleInput = () => {
    query = input.value;
    renderList();
    options.onQueryChange?.(query);
  };

  const handleKeyDown = (event: KeyboardEvent) => {
    if (isComposing(event)) {
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      stepHighlight(1);
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      stepHighlight(-1);
      return;
    }
    if (event.key === "Home") {
      event.preventDefault();
      highlightedIndex = firstEnabledIndex();
      syncHighlightDom();
      return;
    }
    if (event.key === "End") {
      event.preventDefault();
      highlightedIndex = lastEnabledIndex();
      syncHighlightDom();
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      const selected =
        highlightedIndex >= 0 && highlightedIndex < visibleItems.length
          ? visibleItems[highlightedIndex]
          : null;
      if (selected && !selected.disabled) {
        options.onSelect?.(selected);
      }
      return;
    }
    if (event.key === "Escape" && options.onEscape) {
      event.preventDefault();
      event.stopPropagation();
      options.onEscape();
    }
  };

  input.addEventListener("input", handleInput);
  input.addEventListener("keydown", handleKeyDown);

  return {
    element: root,
    input,
    list,
    statusElement,
    emptyElement,
    setItems(items: readonly UiCommandItemSpec[]) {
      sourceItems = items;
      renderList();
    },
    setQuery(nextQuery: string, setOpts?: { notify?: boolean }) {
      const changed = query !== nextQuery;
      query = nextQuery;
      if (input.value !== nextQuery) {
        input.value = nextQuery;
      }
      if (changed || renderedRows.length === 0) {
        renderList();
      }
      if (setOpts?.notify) {
        options.onQueryChange?.(query);
      }
    },
    reset(items: readonly UiCommandItemSpec[], nextQuery = "") {
      sourceItems = items;
      query = nextQuery;
      if (input.value !== nextQuery) {
        input.value = nextQuery;
      }
      renderList();
    },
    getQuery() {
      return query;
    },
    setStatus(message: string) {
      statusText = message;
      statusElement.textContent = message;
      statusElement.hidden = message.length === 0;
      const showEmpty =
        visibleItems.length === 0 && emptyText.length > 0 && statusText.length === 0;
      emptyElement.hidden = !showEmpty;
    },
    setEmptyMessage(message: string) {
      emptyText = message;
      emptyElement.textContent = message;
      const showEmpty =
        visibleItems.length === 0 && emptyText.length > 0 && statusText.length === 0;
      emptyElement.hidden = !showEmpty;
    },
    getVisibleItems() {
      return visibleItems;
    },
    getHighlightedId() {
      if (highlightedIndex < 0 || highlightedIndex >= visibleItems.length) {
        return null;
      }
      const item = visibleItems[highlightedIndex];
      return item && !item.disabled ? item.id : null;
    },
    focusInput() {
      input.focus();
      input.select();
    },
    destroy() {
      input.removeEventListener("input", handleInput);
      input.removeEventListener("keydown", handleKeyDown);
      root.remove();
    },
  };
}
