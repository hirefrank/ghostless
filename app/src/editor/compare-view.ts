import { markdown } from "@codemirror/lang-markdown";
import { MergeView, unifiedMergeView } from "@codemirror/merge";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { readStyleNonce } from "../csp-nonce.ts";
import type { DiffHunksResult } from "../ipc.ts";
import {
  createUiButton,
  createUiSegmentedControl,
  type UiButtonHandle,
} from "../ui/index.ts";
import { markdownDecorationsExtension } from "./markdown-decor.ts";

export type CompareLayout = "split" | "unified";

export interface CompareViewInput {
  readonly heading: string;
  readonly before: string;
  readonly after: string;
  readonly showRevert: boolean;
  readonly canRevert: boolean;
  readonly diff: DiffHunksResult | null;
  readonly busy?: boolean;
}

export interface CompareViewOptions {
  readonly parent: HTMLElement;
  readonly initialLayout?: CompareLayout;
  readonly onLayoutChange?: (layout: CompareLayout) => void;
  readonly onRevertHunk?: (index: number) => void | Promise<void>;
  readonly onRevertToOriginal?: () => void | Promise<void>;
}

export interface CompareViewHandle {
  readonly element: HTMLElement;
  readonly body: HTMLElement;
  update(input: CompareViewInput): void;
  getLayout(): CompareLayout;
  setLayout(layout: CompareLayout): void;
  getHunkCount(): number;
  isSplitMounted(): boolean;
  isUnifiedMounted(): boolean;
  focus(): void;
  destroy(): void;
}

function readOnlyMergeExtensions(ariaLabel: string) {
  return [
    EditorState.readOnly.of(true),
    EditorView.editable.of(false),
    EditorView.lineWrapping,
    // @codemirror/merge adds style-mod rules to every diff view.
    EditorView.cspNonce.of(readStyleNonce()),
    markdown(),
    markdownDecorationsExtension(),
    EditorView.contentAttributes.of({
      "aria-label": ariaLabel,
    }),
  ];
}

function formatSignedDelta(delta: number): string {
  return delta > 0 ? `+${delta}` : String(delta);
}

/**
 * Compare view supporting Split (`MergeView`) and Unified (`unifiedMergeView`)
 * modes via `@codemirror/merge`, backed by Rust `diff_hunks` / `revert_hunk`
 * logic ported from `editor/src/hunks.rs` and `editor/src/ui/compare.rs`.
 */
export function createCompareView(
  options: CompareViewOptions,
): CompareViewHandle {
  let layout: CompareLayout = options.initialLayout ?? "split";
  let lastInput: CompareViewInput | null = null;
  let renderedBefore: string | null = null;
  let renderedAfter: string | null = null;
  let renderedLayout: CompareLayout | null = null;
  let splitView: MergeView | null = null;
  let unifiedView: EditorView | null = null;
  let destroyed = false;

  const root = document.createElement("section");
  root.className = "gl-compare-view";
  root.dataset["testid"] = "compare-view";

  const header = document.createElement("div");
  header.className = "gl-compare-header";

  const layoutControl = createUiSegmentedControl<CompareLayout>({
    ariaLabel: "Diff layout",
    defaultValue: layout,
    testId: "compare-layout-control",
    options: [
      { value: "split", label: "Split", testId: "compare-layout-split" },
      { value: "unified", label: "Unified", testId: "compare-layout-unified" },
    ],
    onChange: (next) => {
      if (next !== layout) {
        layout = next;
        options.onLayoutChange?.(next);
        if (lastInput) {
          mountOrSyncDiffSurface(lastInput.before, lastInput.after);
        }
      }
    },
  });

  const summaryEl = document.createElement("span");
  summaryEl.className = "gl-compare-summary";
  summaryEl.dataset["testid"] = "compare-summary";

  const revertOriginalBtn: UiButtonHandle = createUiButton({
    label: "Revert to Original",
    ariaLabel: "Revert entire draft to original baseline",
    className: "gl-compare-btn",
    disabled: true,
    onAction: () => {
      if (!lastInput || !lastInput.canRevert || lastInput.busy) {
        return;
      }
      void options.onRevertToOriginal?.();
    },
  });
  revertOriginalBtn.button.dataset["testid"] = "revert-original";

  header.appendChild(layoutControl.element);
  header.appendChild(summaryEl);
  header.appendChild(revertOriginalBtn.element);

  const hunksContainer = document.createElement("div");
  hunksContainer.className = "gl-compare-hunks";
  hunksContainer.dataset["testid"] = "compare-hunks-list";
  hunksContainer.hidden = true;

  const hunksTitle = document.createElement("div");
  hunksTitle.className = "gl-compare-hunks-title";
  hunksTitle.textContent = "Changed hunks";

  const hunksList = document.createElement("div");
  hunksList.className = "gl-compare-hunks-rows";

  hunksContainer.appendChild(hunksTitle);
  hunksContainer.appendChild(hunksList);

  const body = document.createElement("div");
  body.className = "gl-compare-body";
  body.dataset["testid"] = "compare-body";
  body.setAttribute("role", "region");
  body.setAttribute("aria-label", "Draft comparison");
  body.tabIndex = -1;

  root.appendChild(header);
  root.appendChild(hunksContainer);
  root.appendChild(body);
  options.parent.appendChild(root);

  const destroyMergeViews = () => {
    if (splitView) {
      splitView.destroy();
      splitView = null;
    }
    if (unifiedView) {
      unifiedView.destroy();
      unifiedView = null;
    }
    body.replaceChildren();
    renderedBefore = null;
    renderedAfter = null;
    renderedLayout = null;
  };

  const mountOrSyncDiffSurface = (before: string, after: string) => {
    if (destroyed) {
      return;
    }
    if (layout === "split") {
      if (unifiedView) {
        unifiedView.destroy();
        unifiedView = null;
        body.replaceChildren();
      }
      if (!splitView || renderedLayout !== "split") {
        if (splitView) {
          splitView.destroy();
          splitView = null;
        }
        body.replaceChildren();
        splitView = new MergeView({
          parent: body,
          orientation: "a-b",
          highlightChanges: true,
          gutter: true,
          a: {
            doc: before,
            extensions: readOnlyMergeExtensions("Original text"),
          },
          b: {
            doc: after,
            extensions: readOnlyMergeExtensions("Current draft"),
          },
        });
      } else {
        if (renderedBefore !== before) {
          const curA = splitView.a.state.doc.toString();
          if (curA !== before) {
            splitView.a.dispatch({
              changes: { from: 0, to: curA.length, insert: before },
            });
          }
        }
        if (renderedAfter !== after) {
          const curB = splitView.b.state.doc.toString();
          if (curB !== after) {
            splitView.b.dispatch({
              changes: { from: 0, to: curB.length, insert: after },
            });
          }
        }
      }
    } else {
      if (splitView) {
        splitView.destroy();
        splitView = null;
        body.replaceChildren();
      }
      if (
        !unifiedView ||
        renderedLayout !== "unified" ||
        renderedBefore !== before ||
        renderedAfter !== after
      ) {
        if (unifiedView) {
          unifiedView.destroy();
          unifiedView = null;
        }
        body.replaceChildren();
        unifiedView = new EditorView({
          parent: body,
          state: EditorState.create({
            doc: after,
            extensions: [
              ...readOnlyMergeExtensions("Unified draft comparison"),
              unifiedMergeView({
                original: before,
                highlightChanges: true,
                gutter: true,
                mergeControls: false,
                syntaxHighlightDeletions: false,
              }),
            ],
          }),
        });
      }
    }
    renderedBefore = before;
    renderedAfter = after;
    renderedLayout = layout;
  };

  const renderHunkRows = (input: CompareViewInput) => {
    const hunks = input.diff?.hunks ?? [];
    if (hunks.length === 0) {
      hunksContainer.hidden = true;
      hunksList.replaceChildren();
      return;
    }

    hunksContainer.hidden = false;
    hunksList.replaceChildren();

    for (const hunk of hunks) {
      const row = document.createElement("div");
      row.className = "gl-compare-hunk-row";
      row.dataset["testid"] = `compare-hunk-${hunk.index}`;

      const textEl = document.createElement("span");
      textEl.className = "gl-compare-hunk-preview";
      textEl.textContent = `− ${hunk.removedPreview} / + ${hunk.addedPreview}`;
      row.appendChild(textEl);

      if (input.showRevert) {
        const revertBtn = document.createElement("button");
        revertBtn.type = "button";
        revertBtn.className = "gl-compare-hunk-revert";
        revertBtn.textContent = "Revert hunk";
        revertBtn.dataset["testid"] = `revert-hunk-${hunk.index}`;
        revertBtn.disabled = !input.canRevert || Boolean(input.busy);
        revertBtn.addEventListener("click", () => {
          if (!lastInput || !lastInput.canRevert || lastInput.busy) {
            return;
          }
          void options.onRevertHunk?.(hunk.index);
        });
        row.appendChild(revertBtn);
      }

      hunksList.appendChild(row);
    }
  };

  const update = (input: CompareViewInput) => {
    if (destroyed) {
      return;
    }
    lastInput = input;

    if (input.diff) {
      const signed = formatSignedDelta(input.diff.wordDelta);
      summaryEl.textContent = `${input.heading} · Words: ${input.diff.beforeWords} → ${input.diff.afterWords} (${signed}) · Changed hunks: ${input.diff.hunks.length}`;
    } else {
      summaryEl.textContent = `${input.heading} · Comparing…`;
    }

    revertOriginalBtn.element.hidden = !input.showRevert;
    revertOriginalBtn.setDisabled(
      !input.showRevert ||
        !input.canRevert ||
        Boolean(input.busy) ||
        input.before === input.after,
    );

    renderHunkRows(input);
    mountOrSyncDiffSurface(input.before, input.after);
  };

  return {
    element: root,
    body,
    update,
    getLayout() {
      return layout;
    },
    setLayout(next: CompareLayout) {
      if (layout === next) {
        return;
      }
      layout = next;
      layoutControl.setValue(next);
      if (lastInput) {
        mountOrSyncDiffSurface(lastInput.before, lastInput.after);
      }
    },
    getHunkCount() {
      return lastInput?.diff?.hunks.length ?? 0;
    },
    isSplitMounted() {
      return splitView !== null;
    },
    isUnifiedMounted() {
      return unifiedView !== null;
    },
    focus() {
      body.focus();
    },
    destroy() {
      destroyed = true;
      destroyMergeViews();
      layoutControl.destroy();
      revertOriginalBtn.element.remove();
      root.remove();
    },
  };
}
