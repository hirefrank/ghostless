import type {
  CheckRecord,
  ChecksSummaryResult,
  ConfirmedRule,
  RuleCandidate,
  RulesSummaryResult,
  SuppressedRule,
} from "./ipc.ts";
import {
  createUiButton,
  createUiDialog,
  createUiScrollArea,
  createUiTabs,
  type UiDialogHandle,
} from "./ui/index.ts";

export const ALL_SECTIONS = "All sections";

export type RulesChecksTabId = "rules" | "checks";

export interface RuleDecisionAction {
  readonly action: "confirm" | "reject" | "retire";
  readonly ruleId: string;
  readonly section?: string;
  readonly global?: boolean;
}

export interface CheckDecisionAction {
  readonly action: "confirm" | "reject";
  readonly target: string;
  readonly section?: string;
  readonly global?: boolean;
}

export interface RulesChecksState {
  readonly rules: RulesSummaryResult | null;
  readonly checks: ChecksSummaryResult | null;
  readonly availableSections?: readonly string[];
  readonly loading?: boolean;
  readonly deciding?: boolean;
  readonly building?: boolean;
  readonly needsRebuild?: boolean;
  readonly error?: string | null;
}

export interface RulesChecksDialogCallbacks {
  readonly onRuleDecide: (decision: RuleDecisionAction) => void | Promise<void>;
  readonly onCheckDecide: (decision: CheckDecisionAction) => void | Promise<void>;
  readonly onRebuild: () => void | Promise<void>;
  readonly onDismiss?: () => void;
}

export interface RulesChecksDialogHandle {
  readonly dialog: UiDialogHandle;
  open(state: RulesChecksState): void;
  update(state: RulesChecksState): void;
  close(): void;
  isOpen(): boolean;
  getActiveTab(): RulesChecksTabId;
  setActiveTab(tab: RulesChecksTabId): void;
  destroy(): void;
}

/**
 * Normalize a `RulesSummaryResult` enforcing Ghostless decision precedence
 * unconditionally: `rejected > retired > confirmed` (`AGENTS.md`, `SCHEMA.md`).
 *
 * No rule present in `rejected` can appear in `retired`, `confirmed`, or
 * `hypotheses`; no rule present in `retired` can appear in `confirmed` or
 * `hypotheses`; no confirmed rule can appear in `hypotheses`.
 */
export function normalizeRulesSummary(summary: RulesSummaryResult): RulesSummaryResult {
  const rejectedIds = new Set<string>();
  const rejected: SuppressedRule[] = [];
  for (const item of summary.rejected ?? []) {
    if (!rejectedIds.has(item.id)) {
      rejectedIds.add(item.id);
      rejected.push(item);
    }
  }

  const retiredIds = new Set<string>();
  const retired: SuppressedRule[] = [];
  for (const item of summary.retired ?? []) {
    if (!rejectedIds.has(item.id) && !retiredIds.has(item.id)) {
      retiredIds.add(item.id);
      retired.push(item);
    }
  }

  const confirmedIds = new Set<string>();
  const confirmed: ConfirmedRule[] = [];
  for (const item of summary.confirmed ?? []) {
    if (!rejectedIds.has(item.id) && !retiredIds.has(item.id) && !confirmedIds.has(item.id)) {
      confirmedIds.add(item.id);
      confirmed.push(item);
    }
  }

  const hypothesisIds = new Set<string>();
  const hypotheses: RuleCandidate[] = [];
  for (const item of summary.hypotheses ?? []) {
    if (
      !rejectedIds.has(item.id) &&
      !retiredIds.has(item.id) &&
      !confirmedIds.has(item.id) &&
      !hypothesisIds.has(item.id)
    ) {
      hypothesisIds.add(item.id);
      hypotheses.push(item);
    }
  }

  return {
    minimumSupport: summary.minimumSupport,
    confirmed,
    hypotheses,
    rejected,
    retired,
  };
}

/**
 * Normalize a `ChecksSummaryResult` enforcing `rejected > confirmed` precedence.
 *
 * A rejected check stays rejected and cannot appear in `confirmed` or `pending`.
 */
export function normalizeChecksSummary(summary: ChecksSummaryResult): ChecksSummaryResult {
  const rejectedIds = new Set<string>();
  const rejected: CheckRecord[] = [];
  for (const item of summary.rejected ?? []) {
    if (!rejectedIds.has(item.id)) {
      rejectedIds.add(item.id);
      rejected.push(item);
    }
  }

  const confirmedIds = new Set<string>();
  const confirmed: CheckRecord[] = [];
  for (const item of summary.confirmed ?? []) {
    if (!rejectedIds.has(item.id) && !confirmedIds.has(item.id)) {
      confirmedIds.add(item.id);
      confirmed.push(item);
    }
  }

  const pendingIds = new Set<string>();
  const pending: CheckRecord[] = [];
  for (const item of summary.pending ?? []) {
    if (!rejectedIds.has(item.id) && !confirmedIds.has(item.id) && !pendingIds.has(item.id)) {
      pendingIds.add(item.id);
      pending.push(item);
    }
  }

  return { confirmed, pending, rejected };
}

/** Count rule hypotheses + pending checks awaiting a writer decision. */
export function countPendingDecisions(
  rules: RulesSummaryResult | null,
  checks: ChecksSummaryResult | null,
): number {
  const normalizedRules = rules ? normalizeRulesSummary(rules) : null;
  const normalizedChecks = checks ? normalizeChecksSummary(checks) : null;
  return (normalizedRules?.hypotheses.length ?? 0) + (normalizedChecks?.pending.length ?? 0);
}

function collectSections(
  state: RulesChecksState,
  rules: RulesSummaryResult | null,
  checks: ChecksSummaryResult | null,
): string[] {
  const set = new Set<string>();
  for (const sec of state.availableSections ?? []) {
    if (sec && sec !== ALL_SECTIONS && sec !== "all") {
      set.add(sec);
    }
  }
  if (rules) {
    for (const rule of [...rules.hypotheses, ...rules.confirmed]) {
      for (const sec of rule.sections ?? []) {
        if (sec && sec !== ALL_SECTIONS && sec !== "all") {
          set.add(sec);
        }
      }
      if ("scope" in rule && typeof rule.scope === "string" && rule.scope.length > 0) {
        set.add(rule.scope);
      }
    }
  }
  if (checks) {
    for (const check of [...checks.pending, ...checks.confirmed]) {
      if (typeof check.section === "string" && check.section.length > 0) {
        set.add(check.section);
      }
    }
  }
  return [ALL_SECTIONS, ...Array.from(set).sort()];
}

function createMuted(text: string, className = "gl-rc-muted"): HTMLDivElement {
  const el = document.createElement("div");
  el.className = className;
  el.textContent = text;
  return el;
}

/**
 * Rules & Checks decisions modal built on UI SDK `Dialog`, `Tabs`, `ScrollArea`,
 * and `Button` (`editor/src/ui/voice_studio.rs`, `docs/EDITOR.md`).
 */
export function createRulesChecksDialog(
  parent: HTMLElement,
  callbacks: RulesChecksDialogCallbacks,
): RulesChecksDialogHandle {
  let activeTab: RulesChecksTabId = "rules";
  let currentState: RulesChecksState = { rules: null, checks: null };
  const chosenScopes = new Map<string, string>();
  const showHistory: Record<RulesChecksTabId, boolean> = {
    rules: false,
    checks: false,
  };

  const dialog = createUiDialog({
    title: "Voice Rules & Checks",
    className: "gl-rc-dialog",
    contentTestId: "rules-checks-dialog",
    onOpenChange: (open) => {
      if (!open) {
        callbacks.onDismiss?.();
      }
    },
  });

  // Top bar inside dialog body: minimum support badge + Rebuild button
  const topBar = document.createElement("div");
  topBar.className = "gl-rc-topbar";

  const minSupportBadge = document.createElement("span");
  minSupportBadge.className = "gl-rc-badge";
  minSupportBadge.dataset["testid"] = "rules-min-support";
  minSupportBadge.hidden = true;

  const rebuildBtn = createUiButton({
    label: "Rebuild Voice Guide",
    ariaLabel: "Rebuild Voice Guide",
    className: "gl-dialog-btn",
    onAction: () => {
      void callbacks.onRebuild();
    },
  });
  rebuildBtn.button.dataset["testid"] = "rules-rebuild-btn";

  topBar.appendChild(minSupportBadge);
  topBar.appendChild(rebuildBtn.element);

  const rebuildNotice = createMuted(
    "Rebuild the guide to apply your decisions.",
    "gl-rc-notice",
  );
  rebuildNotice.dataset["testid"] = "rules-rebuild-notice";
  rebuildNotice.hidden = true;

  const errorBanner = document.createElement("div");
  errorBanner.className = "gl-rc-error";
  errorBanner.dataset["testid"] = "rules-error";
  errorBanner.setAttribute("role", "alert");
  errorBanner.hidden = true;

  const tabs = createUiTabs({
    ariaLabel: "Voice review tabs",
    defaultValue: "rules",
    tabClassName: "gl-inspector-tab-btn",
    tabs: [
      { id: "rules", label: "Voice Rules" },
      { id: "checks", label: "Edit Checks" },
    ],
    onChange: (next) => {
      activeTab = next === "checks" ? "checks" : "rules";
      render();
    },
  });

  const scrollArea = createUiScrollArea({
    ariaLabel: "Rules and checks list",
    className: "gl-rc-scroll",
  });

  const listContainer = document.createElement("div");
  listContainer.className = "gl-rc-list";
  listContainer.dataset["testid"] = "rules-checks-list";
  scrollArea.content.appendChild(listContainer);

  dialog.body.appendChild(topBar);
  dialog.body.appendChild(tabs.element);
  dialog.body.appendChild(rebuildNotice);
  dialog.body.appendChild(errorBanner);
  dialog.body.appendChild(scrollArea.element);

  const closeFooterBtn = createUiButton({
    label: "Close",
    ariaLabel: "Close Rules & Checks",
    className: "gl-dialog-btn",
    onAction: () => dialog.close(),
  });
  closeFooterBtn.button.dataset["testid"] = "rules-close-btn";
  dialog.footer.appendChild(closeFooterBtn.element);

  parent.appendChild(dialog.element);

  const getScopeFor = (id: string, current: string | null | undefined): string => {
    const picked = chosenScopes.get(id);
    if (picked !== undefined) {
      return picked;
    }
    return current && current.length > 0 ? current : ALL_SECTIONS;
  };

  const makeScopeSelect = (
    id: string,
    current: string | null | undefined,
    sections: readonly string[],
    disabled: boolean,
  ): HTMLSelectElement => {
    const select = document.createElement("select");
    select.className = "gl-inspector-select gl-rc-scope-select";
    select.setAttribute("aria-label", `Section scope for ${id}`);
    select.dataset["testid"] = `scope-select-${id}`;
    select.disabled = disabled;

    const selected = getScopeFor(id, current);
    const options = sections.includes(selected) ? sections : [...sections, selected];
    for (const option of options) {
      const opt = document.createElement("option");
      opt.value = option;
      opt.textContent = option;
      select.appendChild(opt);
    }
    select.value = selected;
    select.addEventListener("change", () => {
      chosenScopes.set(id, select.value);
    });
    return select;
  };

  const createActionBtn = (
    label: string,
    primary: boolean,
    disabled: boolean,
    testId: string,
    onClick: () => void,
  ): HTMLButtonElement => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = primary ? "gl-dialog-btn gl-dialog-btn-primary" : "gl-dialog-btn";
    btn.textContent = label;
    btn.disabled = disabled;
    btn.dataset["testid"] = testId;
    btn.addEventListener("click", onClick);
    return btn;
  };

  const createSectionHeader = (title: string, count: number): HTMLElement => {
    const heading = document.createElement("h3");
    heading.className = "gl-rc-section-title";
    heading.textContent = `${title} (${count})`;
    return heading;
  };

  const createHistoryToggle = (tab: RulesChecksTabId, title: string, count: number): HTMLButtonElement => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "gl-rc-history-toggle";
    btn.dataset["testid"] = `history-toggle-${tab}`;
    btn.disabled = count === 0;
    btn.textContent = `${showHistory[tab] ? "▾" : "▸"} ${title} (${count})`;
    btn.addEventListener("click", () => {
      showHistory[tab] = !showHistory[tab];
      render();
    });
    return btn;
  };

  const renderRulesTab = (
    rules: RulesSummaryResult | null,
    sections: readonly string[],
    deciding: boolean,
  ) => {
    if (!rules) {
      listContainer.appendChild(
        createMuted(currentState.loading ? "Loading voice rules…" : "No voice project open."),
      );
      return;
    }

    listContainer.appendChild(createSectionHeader("Hypotheses", rules.hypotheses.length));
    if (rules.hypotheses.length === 0) {
      listContainer.appendChild(createMuted("No hypotheses need a decision."));
    } else {
      for (const rule of rules.hypotheses) {
        const card = document.createElement("article");
        card.className = "gl-rc-card";
        card.dataset["testid"] = `rule-hypothesis-${rule.id}`;

        const title = document.createElement("div");
        title.className = "gl-rc-card-title";
        title.textContent = rule.id;
        card.appendChild(title);

        const secLabel = rule.sections.length > 0 ? rule.sections.join(", ") : ALL_SECTIONS;
        card.appendChild(
          createMuted(
            `${rule.support} pieces · ${rule.counterexamples.length} counterexample(s) · ${secLabel}`,
          ),
        );

        for (const example of rule.examples.slice(0, 2)) {
          const ev = document.createElement("div");
          ev.className = "gl-rc-evidence";
          ev.appendChild(createMuted(`Before · ${example.before_snippet}`));
          ev.appendChild(createMuted(`After · ${example.after_snippet}`));
          card.appendChild(ev);
        }

        const controls = document.createElement("div");
        controls.className = "gl-rc-controls";
        const scopeSelect = makeScopeSelect(rule.id, null, sections, deciding);
        controls.appendChild(scopeSelect);
        controls.appendChild(
          createActionBtn("Confirm", true, deciding, `rule-confirm-${rule.id}`, () => {
            const scope = scopeSelect.value;
            void callbacks.onRuleDecide(
              scope === ALL_SECTIONS
                ? { action: "confirm", ruleId: rule.id, global: true }
                : { action: "confirm", ruleId: rule.id, section: scope },
            );
          }),
        );
        controls.appendChild(
          createActionBtn("Reject", false, deciding, `rule-reject-${rule.id}`, () => {
            void callbacks.onRuleDecide({ action: "reject", ruleId: rule.id });
          }),
        );
        card.appendChild(controls);
        listContainer.appendChild(card);
      }
    }

    listContainer.appendChild(createSectionHeader("Confirmed", rules.confirmed.length));
    if (rules.confirmed.length === 0) {
      listContainer.appendChild(createMuted("No confirmed rules."));
    } else {
      for (const rule of rules.confirmed) {
        const card = document.createElement("article");
        card.className = "gl-rc-card";
        card.dataset["testid"] = `rule-confirmed-${rule.id}`;

        const title = document.createElement("div");
        title.className = "gl-rc-card-title";
        title.textContent = rule.id;
        card.appendChild(title);

        const scopeLabel = rule.scope && rule.scope.length > 0 ? rule.scope : ALL_SECTIONS;
        const confirmedSuffix = rule.confirmedAt ? ` · Confirmed ${rule.confirmedAt}` : "";
        card.appendChild(
          createMuted(`${scopeLabel} · ${rule.receipts.length} receipt(s)${confirmedSuffix}`),
        );

        const controls = document.createElement("div");
        controls.className = "gl-rc-controls";
        const scopeSelect = makeScopeSelect(rule.id, rule.scope, sections, deciding);
        controls.appendChild(scopeSelect);
        controls.appendChild(
          createActionBtn("Apply Scope", true, deciding, `rule-apply-scope-${rule.id}`, () => {
            const scope = scopeSelect.value;
            void callbacks.onRuleDecide(
              scope === ALL_SECTIONS
                ? { action: "confirm", ruleId: rule.id, global: true }
                : { action: "confirm", ruleId: rule.id, section: scope },
            );
          }),
        );
        controls.appendChild(
          createActionBtn("Retire", false, deciding, `rule-retire-${rule.id}`, () => {
            void callbacks.onRuleDecide({ action: "retire", ruleId: rule.id });
          }),
        );
        card.appendChild(controls);
        listContainer.appendChild(card);
      }
    }

    const historyCount = rules.rejected.length + rules.retired.length;
    listContainer.appendChild(createHistoryToggle("rules", "Rejected and retired", historyCount));
    if (showHistory.rules && historyCount > 0) {
      const historyList = document.createElement("div");
      historyList.className = "gl-rc-history-list";
      historyList.dataset["testid"] = "rules-history-list";
      for (const rule of rules.rejected) {
        const row = createMuted(`Rejected · ${rule.id}`);
        row.dataset["testid"] = `rule-rejected-${rule.id}`;
        historyList.appendChild(row);
      }
      for (const rule of rules.retired) {
        const row = createMuted(`Retired · ${rule.id}`);
        row.dataset["testid"] = `rule-retired-${rule.id}`;
        historyList.appendChild(row);
      }
      listContainer.appendChild(historyList);
    }
  };

  const renderCheckCard = (
    check: CheckRecord,
    confirmed: boolean,
    sections: readonly string[],
    deciding: boolean,
  ): HTMLElement => {
    const card = document.createElement("article");
    card.className = "gl-rc-card";
    card.dataset["testid"] = confirmed
      ? `check-confirmed-${check.id}`
      : `check-pending-${check.id}`;

    const title = document.createElement("div");
    title.className = "gl-rc-card-title";
    title.textContent = check.text && check.text.length > 0 ? check.text : check.id;
    card.appendChild(title);

    const polarityVerb = check.polarity === "forbid" ? "Cut" : "Added";
    const spanText = check.span ?? "";
    const pairText = check.pair ?? "";
    const secText = check.section && check.section.length > 0 ? check.section : ALL_SECTIONS;
    card.appendChild(
      createMuted(`${polarityVerb} “${spanText}” · ${pairText} · ${secText}`),
    );

    const controls = document.createElement("div");
    controls.className = "gl-rc-controls";
    const scopeSelect = makeScopeSelect(check.id, check.section, sections, deciding);
    controls.appendChild(scopeSelect);
    controls.appendChild(
      createActionBtn(
        confirmed ? "Apply Scope" : "Confirm",
        true,
        deciding,
        confirmed ? `check-apply-scope-${check.id}` : `check-confirm-${check.id}`,
        () => {
          const scope = scopeSelect.value;
          void callbacks.onCheckDecide(
            scope === ALL_SECTIONS
              ? { action: "confirm", target: check.id, global: true }
              : { action: "confirm", target: check.id, section: scope },
          );
        },
      ),
    );
    controls.appendChild(
      createActionBtn("Reject", false, deciding, `check-reject-${check.id}`, () => {
        void callbacks.onCheckDecide({ action: "reject", target: check.id });
      }),
    );
    card.appendChild(controls);
    return card;
  };

  const renderChecksTab = (
    checks: ChecksSummaryResult | null,
    sections: readonly string[],
    deciding: boolean,
  ) => {
    if (!checks) {
      listContainer.appendChild(
        createMuted(currentState.loading ? "Loading edit checks…" : "No voice project open."),
      );
      return;
    }

    listContainer.appendChild(createSectionHeader("Pending", checks.pending.length));
    if (checks.pending.length === 0) {
      listContainer.appendChild(createMuted("No edit checks need a decision."));
    } else {
      for (const check of checks.pending) {
        listContainer.appendChild(renderCheckCard(check, false, sections, deciding));
      }
    }

    listContainer.appendChild(createSectionHeader("Confirmed", checks.confirmed.length));
    if (checks.confirmed.length === 0) {
      listContainer.appendChild(createMuted("No confirmed checks."));
    } else {
      for (const check of checks.confirmed) {
        listContainer.appendChild(renderCheckCard(check, true, sections, deciding));
      }
    }

    listContainer.appendChild(createHistoryToggle("checks", "Rejected", checks.rejected.length));
    if (showHistory.checks && checks.rejected.length > 0) {
      const historyList = document.createElement("div");
      historyList.className = "gl-rc-history-list";
      historyList.dataset["testid"] = "checks-history-list";
      for (const check of checks.rejected) {
        const label = check.text && check.text.length > 0 ? check.text : check.id;
        const row = createMuted(`Rejected · ${label}`);
        row.dataset["testid"] = `check-rejected-${check.id}`;
        historyList.appendChild(row);
      }
      listContainer.appendChild(historyList);
    }
  };

  const render = () => {
    const normalizedRules = currentState.rules
      ? normalizeRulesSummary(currentState.rules)
      : null;
    const normalizedChecks = currentState.checks
      ? normalizeChecksSummary(currentState.checks)
      : null;

    if (normalizedRules) {
      minSupportBadge.textContent = `Minimum support: ${normalizedRules.minimumSupport}`;
      minSupportBadge.hidden = false;
    } else {
      minSupportBadge.hidden = true;
    }

    const building = Boolean(currentState.building);
    rebuildBtn.setLabel(building ? "Rebuilding…" : "Rebuild Voice Guide");
    rebuildBtn.setDisabled(building || Boolean(currentState.deciding));
    rebuildNotice.hidden = !currentState.needsRebuild;

    if (currentState.error) {
      errorBanner.textContent = currentState.error;
      errorBanner.hidden = false;
    } else {
      errorBanner.textContent = "";
      errorBanner.hidden = true;
    }

    const sections = collectSections(currentState, normalizedRules, normalizedChecks);
    const deciding = Boolean(currentState.deciding);
    listContainer.replaceChildren();
    if (activeTab === "rules") {
      renderRulesTab(normalizedRules, sections, deciding);
    } else {
      renderChecksTab(normalizedChecks, sections, deciding);
    }
  };

  return {
    dialog,
    open(state: RulesChecksState) {
      currentState = state;
      render();
      dialog.open();
    },
    update(state: RulesChecksState) {
      currentState = state;
      render();
    },
    close() {
      dialog.close();
    },
    isOpen() {
      return dialog.isOpen();
    },
    getActiveTab() {
      return activeTab;
    },
    setActiveTab(tab: RulesChecksTabId) {
      activeTab = tab;
      tabs.select(tab);
      render();
    },
    destroy() {
      dialog.destroy();
    },
  };
}
