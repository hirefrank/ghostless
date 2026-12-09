import {
  closeSearchPanel,
  findNext,
  findPrevious,
  getSearchQuery,
  openSearchPanel,
  replaceAll,
  replaceNext,
  search,
  searchKeymap,
  searchPanelOpen,
  SearchQuery,
  setSearchQuery,
} from "@codemirror/search";
import {
  EditorState,
  StateEffect,
  StateField,
  type Extension,
} from "@codemirror/state";
import {
  keymap,
  type EditorView,
  type KeyBinding,
  type Panel,
  type ViewUpdate,
} from "@codemirror/view";
import { isComposing } from "../ui/index.ts";

export interface FindPanelMeta {
  readonly showReplace: boolean;
  readonly notice: string | null;
}

export interface FindMatchSummary {
  readonly total: number;
  readonly current: number | null;
  readonly ranges: ReadonlyArray<{ readonly from: number; readonly to: number }>;
}

export interface OpenFindOptions {
  readonly replace?: boolean;
  readonly query?: string;
  readonly caseSensitive?: boolean;
  readonly wholeWord?: boolean;
  readonly notice?: string | null;
}

export interface GhostlessSearchOptions {
  readonly onClose?: () => void;
}

export const setFindPanelMetaEffect = StateEffect.define<Partial<FindPanelMeta>>();

export const findPanelMetaField = StateField.define<FindPanelMeta>({
  create() {
    return { showReplace: false, notice: null };
  },
  update(value, tr) {
    let next = value;
    for (const effect of tr.effects) {
      if (effect.is(setFindPanelMetaEffect)) {
        next = {
          showReplace: effect.value.showReplace ?? next.showReplace,
          notice:
            effect.value.notice !== undefined ? effect.value.notice : next.notice,
        };
      }
    }
    if (tr.state.readOnly && next.showReplace) {
      next = { ...next, showReplace: false };
    }
    return next;
  },
});

const MAX_COUNTED_MATCHES = 5000;

/**
 * Compute total match count and 0-based index of the match covering the main selection,
 * driven directly by `@codemirror/search`'s `SearchQuery.getCursor` (single source of truth).
 */
export function summarizeSearchMatches(
  state: EditorState,
  query: SearchQuery,
): FindMatchSummary {
  if (!query.valid || query.search.length === 0) {
    return { total: 0, current: null, ranges: [] };
  }

  const sel = state.selection.main;
  const cursor = query.getCursor(state.doc);
  const ranges: Array<{ from: number; to: number }> = [];
  let current: number | null = null;

  for (let i = 0; i < MAX_COUNTED_MATCHES; i++) {
    const step = cursor.next();
    if (step.done) {
      break;
    }
    const { from, to } = step.value;
    if (sel.from === from && sel.to === to) {
      current = ranges.length;
    }
    ranges.push({ from, to });
  }

  return {
    total: ranges.length,
    current,
    ranges,
  };
}

export function formatFindCount(queryText: string, summary: FindMatchSummary): string {
  if (queryText.length === 0) {
    return "";
  }
  if (summary.current !== null) {
    return `${summary.current + 1} / ${summary.total}`;
  }
  if (summary.total > 0) {
    return `${summary.total} ${summary.total === 1 ? "match" : "matches"}`;
  }
  return "No matches";
}

function buildSearchQuery(
  base: SearchQuery,
  overrides: {
    search?: string;
    replace?: string;
    caseSensitive?: boolean;
    wholeWord?: boolean;
  },
): SearchQuery {
  return new SearchQuery({
    search: overrides.search ?? base.search,
    replace: overrides.replace ?? base.replace,
    caseSensitive: overrides.caseSensitive ?? base.caseSensitive,
    wholeWord: overrides.wholeWord ?? base.wholeWord,
    literal: true,
    regexp: false,
  });
}

function createGhostlessSearchPanel(
  view: EditorView,
  options: GhostlessSearchOptions,
): Panel {
  const dom = document.createElement("div");
  dom.className = "gl-find-bar";
  dom.dataset["testid"] = "find-bar";
  dom.setAttribute("role", "search");
  dom.setAttribute("aria-label", "Find and replace");

  // Row 1: Find query, count, flags, prev/next, replace toggle, close
  const findRow = document.createElement("div");
  findRow.className = "gl-find-row";

  const queryInput = document.createElement("input");
  queryInput.type = "text";
  queryInput.className = "gl-find-input";
  queryInput.setAttribute("main-field", "true");
  queryInput.setAttribute("aria-label", "Find");
  queryInput.placeholder = "Find in file";
  queryInput.dataset["testid"] = "find-query";

  const countLabel = document.createElement("span");
  countLabel.className = "gl-find-count";
  countLabel.dataset["testid"] = "find-count";
  countLabel.setAttribute("aria-live", "polite");

  const caseBtn = document.createElement("button");
  caseBtn.type = "button";
  caseBtn.className = "gl-find-btn";
  caseBtn.textContent = "Aa";
  caseBtn.setAttribute("aria-label", "Match case");
  caseBtn.title = "Match case";
  caseBtn.dataset["testid"] = "find-case";

  const wordBtn = document.createElement("button");
  wordBtn.type = "button";
  wordBtn.className = "gl-find-btn";
  wordBtn.textContent = "\\b";
  wordBtn.setAttribute("aria-label", "Whole word");
  wordBtn.title = "Whole word";
  wordBtn.dataset["testid"] = "find-whole-word";

  const prevBtn = document.createElement("button");
  prevBtn.type = "button";
  prevBtn.className = "gl-find-btn";
  prevBtn.textContent = "↑";
  prevBtn.setAttribute("aria-label", "Previous match");
  prevBtn.title = "Previous match (Shift+Enter)";
  prevBtn.dataset["testid"] = "find-prev";

  const nextBtn = document.createElement("button");
  nextBtn.type = "button";
  nextBtn.className = "gl-find-btn";
  nextBtn.textContent = "↓";
  nextBtn.setAttribute("aria-label", "Next match");
  nextBtn.title = "Next match (Enter)";
  nextBtn.dataset["testid"] = "find-next";

  const toggleReplaceBtn = document.createElement("button");
  toggleReplaceBtn.type = "button";
  toggleReplaceBtn.className = "gl-find-btn";
  toggleReplaceBtn.textContent = "Replace";
  toggleReplaceBtn.dataset["testid"] = "find-toggle-replace";

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "gl-find-btn gl-find-close";
  closeBtn.textContent = "×";
  closeBtn.setAttribute("aria-label", "Close find bar");
  closeBtn.dataset["testid"] = "find-close";

  findRow.append(
    queryInput,
    countLabel,
    caseBtn,
    wordBtn,
    prevBtn,
    nextBtn,
    toggleReplaceBtn,
    closeBtn,
  );

  // Row 2: Replace input, Replace, Replace All (hidden on read-only tabs or when collapsed)
  const replaceRow = document.createElement("div");
  replaceRow.className = "gl-find-row gl-find-replace-row";
  replaceRow.dataset["testid"] = "find-replace-row";

  const replaceInput = document.createElement("input");
  replaceInput.type = "text";
  replaceInput.className = "gl-find-input";
  replaceInput.setAttribute("aria-label", "Replacement");
  replaceInput.placeholder = "Replace with";
  replaceInput.dataset["testid"] = "find-replacement";

  const replaceOneBtn = document.createElement("button");
  replaceOneBtn.type = "button";
  replaceOneBtn.className = "gl-find-btn";
  replaceOneBtn.textContent = "Replace";
  replaceOneBtn.dataset["testid"] = "find-replace-one";

  const replaceAllBtn = document.createElement("button");
  replaceAllBtn.type = "button";
  replaceAllBtn.className = "gl-find-btn";
  replaceAllBtn.textContent = "Replace All";
  replaceAllBtn.dataset["testid"] = "find-replace-all";

  replaceRow.append(replaceInput, replaceOneBtn, replaceAllBtn);

  // Row 3: Optional status notice (e.g. "File changed. Showing the closest match.")
  const noticeEl = document.createElement("div");
  noticeEl.className = "gl-find-notice";
  noticeEl.dataset["testid"] = "find-notice";
  noticeEl.hidden = true;

  dom.append(findRow, replaceRow, noticeEl);

  const commitQuery = (overrides: {
    search?: string;
    replace?: string;
    caseSensitive?: boolean;
    wholeWord?: boolean;
  }) => {
    const current = getSearchQuery(view.state);
    const next = buildSearchQuery(current, overrides);
    if (!next.eq(current)) {
      view.dispatch({
        effects: [
          setSearchQuery.of(next),
          setFindPanelMetaEffect.of({ notice: null }),
        ],
      });
    }
  };

  const closePanel = () => {
    closeSearchPanel(view);
    view.dispatch({ effects: setFindPanelMetaEffect.of({ notice: null }) });
    view.focus();
    options.onClose?.();
  };

  const syncFromState = (state: EditorState) => {
    const query = getSearchQuery(state);
    const meta = state.field(findPanelMetaField);
    const canReplace = !state.readOnly;
    const summary = summarizeSearchMatches(state, query);

    if (queryInput.value !== query.search) {
      queryInput.value = query.search;
    }
    if (replaceInput.value !== query.replace) {
      replaceInput.value = query.replace;
    }

    countLabel.textContent = formatFindCount(query.search, summary);

    caseBtn.setAttribute("aria-pressed", query.caseSensitive ? "true" : "false");
    caseBtn.dataset["active"] = query.caseSensitive ? "true" : "false";

    wordBtn.setAttribute("aria-pressed", query.wholeWord ? "true" : "false");
    wordBtn.dataset["active"] = query.wholeWord ? "true" : "false";

    prevBtn.disabled = summary.total === 0;
    nextBtn.disabled = summary.total === 0;

    toggleReplaceBtn.hidden = !canReplace;
    toggleReplaceBtn.dataset["active"] = canReplace && meta.showReplace ? "true" : "false";
    replaceRow.hidden = !(canReplace && meta.showReplace);

    replaceOneBtn.disabled = !canReplace || summary.total === 0;
    replaceAllBtn.disabled = !canReplace || summary.total === 0;

    if (meta.notice) {
      noticeEl.textContent = meta.notice;
      noticeEl.hidden = false;
    } else {
      noticeEl.textContent = "";
      noticeEl.hidden = true;
    }
  };

  queryInput.addEventListener("input", () => {
    commitQuery({ search: queryInput.value });
  });

  queryInput.addEventListener("keydown", (event) => {
    if (isComposing(event)) {
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closePanel();
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      view.dispatch({ effects: setFindPanelMetaEffect.of({ notice: null }) });
      if (event.shiftKey) {
        findPrevious(view);
      } else {
        findNext(view);
      }
    }
  });

  replaceInput.addEventListener("input", () => {
    commitQuery({ replace: replaceInput.value });
  });

  replaceInput.addEventListener("keydown", (event) => {
    if (isComposing(event)) {
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closePanel();
      return;
    }
    if (event.key === "Enter" && !view.state.readOnly) {
      event.preventDefault();
      replaceNext(view);
    }
  });

  caseBtn.addEventListener("click", () => {
    const current = getSearchQuery(view.state);
    commitQuery({ caseSensitive: !current.caseSensitive });
  });

  wordBtn.addEventListener("click", () => {
    const current = getSearchQuery(view.state);
    commitQuery({ wholeWord: !current.wholeWord });
  });

  prevBtn.addEventListener("click", () => {
    view.dispatch({ effects: setFindPanelMetaEffect.of({ notice: null }) });
    findPrevious(view);
  });

  nextBtn.addEventListener("click", () => {
    view.dispatch({ effects: setFindPanelMetaEffect.of({ notice: null }) });
    findNext(view);
  });

  toggleReplaceBtn.addEventListener("click", () => {
    if (view.state.readOnly) {
      return;
    }
    const meta = view.state.field(findPanelMetaField);
    view.dispatch({
      effects: setFindPanelMetaEffect.of({ showReplace: !meta.showReplace }),
    });
  });

  replaceOneBtn.addEventListener("click", () => {
    if (view.state.readOnly) {
      return;
    }
    commitQuery({ replace: replaceInput.value });
    replaceNext(view);
  });

  replaceAllBtn.addEventListener("click", () => {
    if (view.state.readOnly) {
      return;
    }
    commitQuery({ replace: replaceInput.value });
    replaceAll(view);
  });

  closeBtn.addEventListener("click", closePanel);

  syncFromState(view.state);

  return {
    dom,
    top: true,
    update(update: ViewUpdate) {
      syncFromState(update.state);
    },
    mount() {
      syncFromState(view.state);
    },
  };
}

/**
 * Open the Ghostless `@codemirror/search` find/replace bar, enforcing read-only guards
 * and seeding the query from any single-line selection (matching `editor/src/state/search_state.rs`).
 */
export function openGhostlessFind(
  view: EditorView,
  options: OpenFindOptions = {},
): boolean {
  const wasOpen = searchPanelOpen(view.state);
  const current = getSearchQuery(view.state);
  const canReplace = !view.state.readOnly;
  const showReplace = Boolean(options.replace) && canReplace;

  let nextSearch = options.query;
  if (nextSearch === undefined && !wasOpen) {
    const sel = view.state.selection.main;
    if (!sel.empty) {
      const selected = view.state.sliceDoc(sel.from, sel.to);
      if (!selected.includes("\n") && !selected.includes("\r")) {
        nextSearch = selected;
      }
    }
  }

  const nextQuery = buildSearchQuery(current, {
    ...(nextSearch !== undefined ? { search: nextSearch } : {}),
    ...(options.caseSensitive !== undefined
      ? { caseSensitive: options.caseSensitive }
      : {}),
    ...(options.wholeWord !== undefined ? { wholeWord: options.wholeWord } : {}),
  });

  const opened = openSearchPanel(view);
  const afterOpenQuery = getSearchQuery(view.state);

  const effects: StateEffect<unknown>[] = [
    setFindPanelMetaEffect.of({
      showReplace,
      ...(options.notice !== undefined ? { notice: options.notice } : {}),
    }),
  ];
  if (!nextQuery.eq(afterOpenQuery)) {
    effects.push(setSearchQuery.of(nextQuery));
  }
  view.dispatch({ effects });

  const input = view.dom.querySelector<HTMLInputElement>(
    '[data-testid="find-query"]',
  );
  if (input) {
    input.focus();
    input.select();
  }

  return opened;
}

export function closeGhostlessFind(view: EditorView): boolean {
  const closed = closeSearchPanel(view);
  view.dispatch({ effects: setFindPanelMetaEffect.of({ notice: null }) });
  view.focus();
  return closed;
}

export function ghostlessSearchExtension(
  options: GhostlessSearchOptions = {},
): Extension {
  // Keep Mod-d free for Ghostless's Compare shortcut (`docs/EDITOR.md`).
  const filteredSearchKeymap: KeyBinding[] = searchKeymap.filter(
    (binding) => binding.key !== "Mod-d" && binding.key !== "Mod-f",
  );

  return [
    findPanelMetaField,
    search({
      top: true,
      literal: true,
      createPanel: (view) => createGhostlessSearchPanel(view, options),
    }),
    keymap.of([
      {
        key: "Mod-f",
        run: (view) => openGhostlessFind(view, { replace: false }),
        scope: "editor search-panel",
      },
      {
        key: "Mod-h",
        run: (view) => openGhostlessFind(view, { replace: true }),
        scope: "editor search-panel",
      },
      ...filteredSearchKeymap,
    ]),
  ];
}

export { searchPanelOpen };
