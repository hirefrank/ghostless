import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChecksSummaryResult, RulesSummaryResult } from "../ipc.ts";
import {
  countPendingDecisions,
  createRulesChecksDialog,
  normalizeChecksSummary,
  normalizeRulesSummary,
} from "../rules-checks-dialog.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

function sampleRules(): RulesSummaryResult {
  return {
    minimumSupport: 3,
    hypotheses: [
      {
        id: "cut:delve",
        kind: "cut",
        word: "delve",
        support: 4,
        minimumSupport: 3,
        pieces: ["a", "b", "c", "d"],
        receipts: ["r1", "r2", "r3", "r4"],
        sections: ["notes"],
        origins: ["ai-first"],
        examples: [
          {
            slug: "a",
            receipt: "r1",
            before_snippet: "We delve into this topic.",
            after_snippet: "We examine this topic.",
          },
        ],
        counterexamples: [],
      },
    ],
    confirmed: [
      {
        id: "cut:tapestry",
        kind: "cut",
        word: "tapestry",
        support: 3,
        minimumSupport: 3,
        pieces: ["a", "b", "c"],
        receipts: ["r1", "r2", "r3"],
        sections: ["essays"],
        origins: ["ai-first"],
        examples: [],
        counterexamples: [],
        scope: "essays",
        confirmedAt: "2026-12-09T12:00:00Z",
      },
    ],
    rejected: [
      {
        id: "cut:seamless",
        kind: "cut",
        word: "seamless",
        status: "rejected",
        at: "2026-12-08T12:00:00Z",
      },
    ],
    retired: [
      {
        id: "add:honestly",
        kind: "add",
        word: "honestly",
        status: "retired",
        at: "2026-12-08T13:00:00Z",
      },
    ],
  };
}

function sampleChecks(): ChecksSummaryResult {
  return {
    pending: [
      {
        id: "check:cut-opener-123456",
        text: 'Cut "Level 9:" from openers.',
        span: "Level 9:",
        polarity: "forbid",
        pair: "2026-12-09-notes",
        section: "notes",
      },
    ],
    confirmed: [
      {
        id: "check:keep-plain-abcdef",
        text: 'Keep "plain example" in intros.',
        span: "plain example",
        polarity: "require",
        pair: "2026-12-08-essays",
        section: null,
      },
    ],
    rejected: [
      {
        id: "check:nope-999999",
        text: 'Never say "totally".',
        span: "totally",
        polarity: "forbid",
        pair: "2026-12-07-notes",
        status: "rejected",
      },
    ],
  };
}

describe("Rules & Checks decisions dialog", () => {
  it("enforces decision precedence rejected > retired > confirmed in summary normalization", () => {
    const overlappingRules: RulesSummaryResult = {
      minimumSupport: 3,
      hypotheses: [
        {
          id: "cut:delve",
          kind: "cut",
          word: "delve",
          support: 3,
          minimumSupport: 3,
          pieces: [],
          receipts: [],
          sections: [],
          origins: [],
          examples: [],
          counterexamples: [],
        },
        {
          id: "add:plain",
          kind: "add",
          word: "plain",
          support: 3,
          minimumSupport: 3,
          pieces: [],
          receipts: [],
          sections: [],
          origins: [],
          examples: [],
          counterexamples: [],
        },
        {
          id: "cut:fresh",
          kind: "cut",
          word: "fresh",
          support: 3,
          minimumSupport: 3,
          pieces: [],
          receipts: [],
          sections: [],
          origins: [],
          examples: [],
          counterexamples: [],
        },
      ],
      confirmed: [
        {
          id: "cut:delve",
          kind: "cut",
          word: "delve",
          support: 3,
          minimumSupport: 3,
          pieces: [],
          receipts: [],
          sections: [],
          origins: [],
          examples: [],
          counterexamples: [],
          scope: null,
        },
        {
          id: "add:plain",
          kind: "add",
          word: "plain",
          support: 3,
          minimumSupport: 3,
          pieces: [],
          receipts: [],
          sections: [],
          origins: [],
          examples: [],
          counterexamples: [],
          scope: "notes",
        },
      ],
      retired: [
        { id: "cut:delve", kind: "cut", word: "delve", status: "retired" },
        { id: "add:plain", kind: "add", word: "plain", status: "retired" },
      ],
      rejected: [{ id: "cut:delve", kind: "cut", word: "delve", status: "rejected" }],
    };

    const normalizedRules = normalizeRulesSummary(overlappingRules);
    expect(normalizedRules.rejected.map((r) => r.id)).toEqual(["cut:delve"]);
    expect(normalizedRules.retired.map((r) => r.id)).toEqual(["add:plain"]);
    expect(normalizedRules.confirmed).toEqual([]);
    expect(normalizedRules.hypotheses.map((r) => r.id)).toEqual(["cut:fresh"]);

    const overlappingChecks: ChecksSummaryResult = {
      pending: [
        { id: "check:a", text: "A" },
        { id: "check:b", text: "B" },
      ],
      confirmed: [{ id: "check:a", text: "A" }],
      rejected: [{ id: "check:a", text: "A", status: "rejected" }],
    };
    const normalizedChecks = normalizeChecksSummary(overlappingChecks);
    expect(normalizedChecks.rejected.map((c) => c.id)).toEqual(["check:a"]);
    expect(normalizedChecks.confirmed).toEqual([]);
    expect(normalizedChecks.pending.map((c) => c.id)).toEqual(["check:b"]);

    expect(countPendingDecisions(overlappingRules, overlappingChecks)).toBe(2);
  });

  it("handles rule confirm/reject/retire with scope selection, check decisions, read-only history, and focus restore", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const onRuleDecide = vi.fn();
    const onCheckDecide = vi.fn();
    const onRebuild = vi.fn();
    const onDismiss = vi.fn();

    const dialog = createRulesChecksDialog(root, {
      onRuleDecide,
      onCheckDecide,
      onRebuild,
      onDismiss,
    });

    dialog.open({
      rules: sampleRules(),
      checks: sampleChecks(),
      availableSections: ["notes", "essays"],
      needsRebuild: true,
    });
    await Promise.resolve();

    expect(dialog.isOpen()).toBe(true);
    expect(document.querySelector('[data-testid="rules-min-support"]')?.textContent).toBe(
      "Minimum support: 3",
    );
    expect(
      document.querySelector<HTMLElement>('[data-testid="rules-rebuild-notice"]')?.hidden,
    ).toBe(false);

    // Confirm hypothesis with chosen section scope.
    const hypScope = document.querySelector<HTMLSelectElement>(
      '[data-testid="scope-select-cut:delve"]',
    )!;
    hypScope.value = "notes";
    hypScope.dispatchEvent(new Event("change"));
    document.querySelector<HTMLButtonElement>('[data-testid="rule-confirm-cut:delve"]')?.click();
    expect(onRuleDecide).toHaveBeenLastCalledWith({
      action: "confirm",
      ruleId: "cut:delve",
      section: "notes",
    });

    // Reject hypothesis sends no section/global.
    document.querySelector<HTMLButtonElement>('[data-testid="rule-reject-cut:delve"]')?.click();
    expect(onRuleDecide).toHaveBeenLastCalledWith({
      action: "reject",
      ruleId: "cut:delve",
    });

    // Apply global scope to a confirmed rule, then retire it.
    const confScope = document.querySelector<HTMLSelectElement>(
      '[data-testid="scope-select-cut:tapestry"]',
    )!;
    confScope.value = "All sections";
    confScope.dispatchEvent(new Event("change"));
    document
      .querySelector<HTMLButtonElement>('[data-testid="rule-apply-scope-cut:tapestry"]')
      ?.click();
    expect(onRuleDecide).toHaveBeenLastCalledWith({
      action: "confirm",
      ruleId: "cut:tapestry",
      global: true,
    });

    document.querySelector<HTMLButtonElement>('[data-testid="rule-retire-cut:tapestry"]')?.click();
    expect(onRuleDecide).toHaveBeenLastCalledWith({
      action: "retire",
      ruleId: "cut:tapestry",
    });

    // Rejected and retired history expands read-only (no confirm button).
    document.querySelector<HTMLButtonElement>('[data-testid="history-toggle-rules"]')?.click();
    const historyList = document.querySelector('[data-testid="rules-history-list"]');
    expect(historyList?.textContent).toContain("Rejected · cut:seamless");
    expect(historyList?.textContent).toContain("Retired · add:honestly");
    expect(historyList?.querySelectorAll("button")).toHaveLength(0);

    // Switch to Edit Checks tab and confirm/reject checks.
    dialog.setActiveTab("checks");
    document
      .querySelector<HTMLButtonElement>('[data-testid="check-confirm-check:cut-opener-123456"]')
      ?.click();
    expect(onCheckDecide).toHaveBeenLastCalledWith({
      action: "confirm",
      target: "check:cut-opener-123456",
      section: "notes",
    });

    document
      .querySelector<HTMLButtonElement>('[data-testid="check-reject-check:keep-plain-abcdef"]')
      ?.click();
    expect(onCheckDecide).toHaveBeenLastCalledWith({
      action: "reject",
      target: "check:keep-plain-abcdef",
    });

    document.querySelector<HTMLButtonElement>('[data-testid="history-toggle-checks"]')?.click();
    const checkHistory = document.querySelector('[data-testid="checks-history-list"]');
    expect(checkHistory?.textContent).toContain('Never say "totally".');
    expect(checkHistory?.querySelectorAll("button")).toHaveLength(0);

    // Rebuild button triggers onRebuild.
    document.querySelector<HTMLButtonElement>('[data-testid="rules-rebuild-btn"]')?.click();
    expect(onRebuild).toHaveBeenCalledTimes(1);

    // Escape closes dialog and restores focus via onDismiss.
    dialog.dialog.content.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    expect(dialog.isOpen()).toBe(false);
    expect(onDismiss).toHaveBeenCalledTimes(1);

    dialog.destroy();
  });
});
