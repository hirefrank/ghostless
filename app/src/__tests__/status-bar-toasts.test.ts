import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import { createIpcClient, IPC_COMMANDS } from "../ipc.ts";
import {
  createStatusBar,
  estimateReadingMinutes,
  formatVoicePillLabel,
} from "../status-bar.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Status bar, toast notifications, and Studio voice workflows", () => {
  it("renders status bar states, reading time, voice pill, and interactive toggles", () => {
    const onToggleInspector = vi.fn();
    const onToggleAutosave = vi.fn();
    const bar = createStatusBar({ onToggleInspector, onToggleAutosave });
    document.body.appendChild(bar.element);

    expect(estimateReadingMinutes(0)).toBe(0);
    expect(estimateReadingMinutes(40)).toBe(1);
    expect(estimateReadingMinutes(410)).toBe(2);

    expect(formatVoicePillLabel(null, null)).toBeNull();
    expect(formatVoicePillLabel("/w/voice", { needsBuild: true })).toBe("Build voice");
    expect(
      formatVoicePillLabel("/w/voice", {
        score: 88,
        checks: [
          {
            metric: "medianSentenceWords",
            label: "Sentence length",
            target: 14,
            actual: 22,
            low: 10,
            high: 18,
            status: "high",
            penalty: 8,
          },
        ],
      }),
    ).toBe("Voice: 88 · 1 gap");

    bar.update({
      activeTab: {
        id: "session:/w/voice::2026-12-09-notes",
        title: "draft.md",
        path: "/w/voice/sessions/2026-12-09-notes/after.md",
        readOnly: false,
        backedByDisk: true,
        diskSha256: "abc",
        content: "One two three four five.",
        savedContent: "One two three.",
        dirty: true,
        voiceProject: "/w/voice",
        sessionId: "2026-12-09-notes",
        sessionFinished: false,
        mirrorPath: null,
        mirrorExpectedSha256: null,
        sessionLocalOnly: true,
        lastSaveError: null,
        externalConflict: null,
        previousExternalContent: null,
        generation: 1,
        judgeEpoch: 0,
        sectionOverride: null,
        latestJudgeRequestId: null,
        cachedJudge: null,
      },
      viewMode: "write",
      statusMessage: "Ready",
      cursor: { line: 2, col: 5, offset: 10 },
      voiceProject: "/w/voice",
      judgeReport: { score: 92, checks: [] },
      autosaveEnabled: true,
    });

    expect(bar.element.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "Modified · Session copy",
    );
    expect(bar.element.querySelector('[data-testid="status-session"]')?.textContent).toBe(
      "Session: editing",
    );
    expect(bar.element.querySelector('[data-testid="status-words"]')?.textContent).toBe("5 words");
    expect(bar.element.querySelector('[data-testid="status-read-time"]')?.textContent).toBe(
      "~1 min read",
    );
    expect(bar.element.querySelector('[data-testid="status-voice-pill"]')?.textContent).toBe(
      "Voice: 92",
    );

    bar.element.querySelector<HTMLButtonElement>('[data-testid="status-voice-pill"]')?.click();
    bar.element.querySelector<HTMLButtonElement>('[data-testid="status-autosave"]')?.click();
    expect(onToggleInspector).toHaveBeenCalledTimes(1);
    expect(onToggleAutosave).toHaveBeenCalledTimes(1);

    bar.destroy();
  });

  it("wires Rules/Checks decisions, Finish & Learn, promote toast action, and save_note end-to-end", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    let ruleConfirmed = false;
    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      switch (cmd) {
        case IPC_COMMANDS.rulesList:
          return ruleConfirmed
            ? {
                minimumSupport: 3,
                hypotheses: [],
                confirmed: [
                  {
                    id: "cut:delve",
                    kind: "cut",
                    word: "delve",
                    support: 3,
                    minimumSupport: 3,
                    pieces: ["a", "b", "c"],
                    receipts: ["r1", "r2", "r3"],
                    sections: ["notes"],
                    origins: ["ai-first"],
                    examples: [],
                    counterexamples: [],
                    scope: "notes",
                  },
                ],
                rejected: [],
                retired: [],
              }
            : {
                minimumSupport: 3,
                hypotheses: [
                  {
                    id: "cut:delve",
                    kind: "cut",
                    word: "delve",
                    support: 3,
                    minimumSupport: 3,
                    pieces: ["a", "b", "c"],
                    receipts: ["r1", "r2", "r3"],
                    sections: ["notes"],
                    origins: ["ai-first"],
                    examples: [],
                    counterexamples: [],
                  },
                ],
                confirmed: [],
                rejected: [],
                retired: [],
              };
        case IPC_COMMANDS.checksList:
          return {
            pending: [
              {
                id: "check:cut-filler-111111",
                text: 'Cut "delve into" from openings.',
                span: "delve into",
                polarity: "forbid",
                pair: "2026-12-09-notes",
                section: "notes",
              },
            ],
            confirmed: [],
            rejected: [],
          };
        case IPC_COMMANDS.rulesDecide:
          if (args?.["action"] === "confirm") {
            ruleConfirmed = true;
          }
          return { id: args?.["ruleId"], status: "confirmed" };
        case IPC_COMMANDS.checksDecide:
          return { id: args?.["target"], status: "confirmed" };
        case IPC_COMMANDS.build:
          return {
            goldPieces: 3,
            counts: { gold: 3 },
            bronzeFormatOnly: false,
            warnings: [],
            generatedAt: "2026-12-09T22:00:00Z",
          };
        case IPC_COMMANDS.judgeText:
          return {
            ok: true,
            score: 91,
            failUnder: 70,
            section: "all",
            checks: [],
            banned: [],
            confirmedRules: [],
            structure: [],
            placeholders: [],
            availableSections: ["notes"],
            confirmedChecks: [],
          };
        case IPC_COMMANDS.openFile: {
          const path = String(args?.["path"] ?? "");
          if (path.endsWith("before.md")) {
            return {
              path,
              name: "before.md",
              content: "We should delve into this seamless tapestry.\n",
              sha256: "sha-before",
              readOnly: true,
              kind: "readOnlyImmutable",
            };
          }
          return {
            path,
            name: "after.md",
            content: "Start with the concrete point.\n",
            sha256: "sha-after",
            readOnly: false,
            kind: "writing",
          };
        }
        case IPC_COMMANDS.sessionFinish:
          return {
            sessionId: args?.["session"],
            origin: "ai-first",
            learnedPath: "gold/2026-12-09-notes",
            tier: "edited",
            rebuilt: Boolean(args?.["rebuild"]),
          };
        case IPC_COMMANDS.promote:
          return {
            slug: args?.["slug"],
            tier: args?.["demote"] ? "edited" : "gold",
          };
        case IPC_COMMANDS.saveNote:
          return {
            path: `/writing/voice/${args?.["kind"] === "audience" ? "AUDIENCE.md" : "STYLE.md"}`,
            created: false,
            appended: true,
          };
        case IPC_COMMANDS.setAutosaveEnabled:
          return Boolean(args?.["enabled"]);
        default:
          return {};
      }
    });

    const app = mountApp(root, {
      ipc: createIpcClient(invoker),
      voiceProject: "/writing/voice",
      judgeDelayMs: 60_000,
    });

    // 1. Open Rules & Checks modal, confirm a rule, and trigger Rebuild from the Toast action.
    await app.openRulesChecks();
    expect(app.rulesChecksDialog.isOpen()).toBe(true);
    const scopeSelect = document.querySelector<HTMLSelectElement>(
      '[data-testid="scope-select-cut:delve"]',
    )!;
    scopeSelect.value = "notes";
    scopeSelect.dispatchEvent(new Event("change"));
    document.querySelector<HTMLButtonElement>('[data-testid="rule-confirm-cut:delve"]')?.click();

    await vi.waitFor(() => {
      expect(invoker).toHaveBeenCalledWith("rules_decide", {
        project: "/writing/voice",
        action: "confirm",
        ruleId: "cut:delve",
        section: "notes",
      });
    });

    await vi.waitFor(() => {
      const actionBtn = root.querySelector<HTMLButtonElement>(
        '[data-testid="toast-region"] ui-toast-action button',
      );
      expect(actionBtn?.textContent).toBe("Rebuild");
    });

    root
      .querySelector<HTMLButtonElement>('[data-testid="toast-region"] ui-toast-action button')
      ?.click();
    await vi.waitFor(() => {
      expect(invoker).toHaveBeenCalledWith("build", { project: "/writing/voice" });
    });

    app.rulesChecksDialog.close();

    // 2. Open an AI-first edit session, finish it without promoting, then click Promote to gold in the toast.
    await app.openSession({
      voiceProject: "/writing/voice",
      sessionId: "2026-12-09-notes",
      afterPath: "/writing/voice/sessions/2026-12-09-notes/after.md",
      beforePath: "/writing/voice/sessions/2026-12-09-notes/before.md",
      origin: "ai-first",
      section: "notes",
      title: "notes-draft.md",
      readOnly: false,
    });

    expect(root.querySelector('[data-testid="status-session"]')?.textContent).toBe(
      "Session: editing",
    );

    const openedFinish = await app.openFinishSession();
    expect(openedFinish).toBe(true);
    expect(app.finishDialog.isOpen()).toBe(true);

    const notesInput = document.querySelector<HTMLTextAreaElement>('[data-testid="finish-notes"]')!;
    const checkInput = document.querySelector<HTMLInputElement>('[data-testid="finish-check"]')!;
    notesInput.value = "Cut opener fluff";
    checkInput.value = 'Cut "seamless tapestry" from openings.';

    document.querySelector<HTMLButtonElement>('[data-testid="confirm-finish"]')?.click();

    await vi.waitFor(() => {
      expect(invoker).toHaveBeenCalledWith("session_finish", {
        project: "/writing/voice",
        session: "2026-12-09-notes",
        rebuild: true,
        promote: false,
        note: "Cut opener fluff",
        checks: ['Cut "seamless tapestry" from openings.'],
      });
    });

    await vi.waitFor(() => {
      expect(app.finishDialog.isOpen()).toBe(false);
      expect(app.getActiveTab()?.readOnly).toBe(true);
      expect(root.querySelector('[data-testid="status-session"]')?.textContent).toBe(
        "Session: finished",
      );
    });

    // Toast offers Promote to gold for the finished AI-first session.
    await vi.waitFor(() => {
      const promoteToastBtn = Array.from(
        root.querySelectorAll<HTMLButtonElement>(
          '[data-testid="toast-region"] ui-toast-action button',
        ),
      ).find((b) => b.textContent === "Promote to gold");
      expect(promoteToastBtn).toBeDefined();
      promoteToastBtn?.click();
    });

    await vi.waitFor(() => {
      expect(invoker).toHaveBeenCalledWith("promote", {
        project: "/writing/voice",
        slug: "2026-12-09-notes",
        demote: false,
      });
    });

    // 3. Save a durable voice note via save_note and verify status + toast notification.
    const saved = await app.saveVoiceNote("style", "Lead with the example.");
    expect(saved?.path).toBe("/writing/voice/STYLE.md");
    expect(invoker).toHaveBeenCalledWith("save_note", {
      project: "/writing/voice",
      kind: "style",
      text: "Lead with the example.",
    });
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Saved note to STYLE.md",
    );

    // 4. Status bar auto-save toggle updates label and invokes set_autosave_enabled.
    root.querySelector<HTMLButtonElement>('[data-testid="status-autosave"]')?.click();
    await vi.waitFor(() => {
      expect(invoker).toHaveBeenCalledWith("set_autosave_enabled", { enabled: false });
      expect(root.querySelector('[data-testid="status-autosave"]')?.textContent).toBe(
        "Auto-save: Off",
      );
    });

    app.destroy();
  });
});
