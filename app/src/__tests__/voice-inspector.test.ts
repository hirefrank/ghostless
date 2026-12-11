import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import {
  createIpcClient,
  IPC_COMMANDS,
  STUDIO_EVENTS,
  type JudgeTextResult,
} from "../ipc.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function createEventBus() {
  const listeners = new Map<string, Set<(payload: unknown) => void>>();
  const subscribe = vi.fn(
    async (eventName: string, handler: (payload: unknown) => void) => {
      let set = listeners.get(eventName);
      if (!set) {
        set = new Set();
        listeners.set(eventName, set);
      }
      set.add(handler);
      return () => {
        set?.delete(handler);
      };
    },
  );
  const emit = (eventName: string, payload: unknown) => {
    for (const handler of listeners.get(eventName) ?? []) {
      handler(payload);
    }
  };
  return { subscribe, emit };
}

function aiIshReport(overrides: Partial<JudgeTextResult> = {}): JudgeTextResult {
  return {
    ok: false,
    score: 26,
    failUnder: 70,
    reviewRequired: true,
    assessment: "mechanical-only",
    section: "all",
    checks: [
      {
        metric: "medianSentenceLength",
        label: "median sentence length",
        target: 9,
        actual: 20,
        low: 5,
        high: 13,
        status: "high",
        penalty: 10,
      },
      {
        metric: "contractionsPer1k",
        label: "contractions per 1k",
        target: 40,
        actual: 38.5,
        low: 20,
        high: 60,
        status: "ok",
        penalty: 0,
      },
    ],
    banned: [
      { tell: "delve", count: 1 },
      { tell: "seamless", count: 1 },
    ],
    confirmedRules: [
      { id: "cut:elevate", word: "elevate", scope: null, count: 1 },
    ],
    structure: [
      { kind: "not-x-its-y", excerpt: "not a note, it's a framework" },
      { kind: "em-dash", excerpt: "12.0 per 1k vs target 0" },
    ],
    placeholders: ["[WRITER: add story]"],
    confidence: {
      level: "low",
      trustworthy: false,
      pieces: 3,
      words: 220,
      writtenWords: 180,
      sentences: 22,
      note: "Add more gold writing.",
    },
    lowConfidence: true,
    stale: false,
    staleSources: [],
    availableSections: ["archive", "notes"],
    confirmedChecks: [
      {
        id: "chk-1",
        text: "Avoid framework jargon",
        span: "framework",
        polarity: "avoid",
        section: null,
        pass: false,
      },
    ],
    ...overrides,
  };
}

describe("Voice Inspector panel and Voice Lens app integration", () => {
  it("renders score, range bars, tells, placeholders, live checks, outline, and jumps to prose ranges", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const draftText = [
      "---",
      "section: notes",
      "---",
      "# Opening Heading",
      "",
      "It's not a note, it's a framework. We delve into a seamless plan to elevate [WRITER: add story].",
      "",
      "## Second Section",
      "",
      "Closing line with [WRITER: second note].",
      "",
    ].join("\n");

    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === IPC_COMMANDS.judgeText) {
        const sec = typeof args?.["section"] === "string" ? args["section"] : "all";
        return aiIshReport({
          section: sec,
          score: sec === "notes" ? 31 : 26,
          stale: sec === "all",
        });
      }
      if (cmd === IPC_COMMANDS.build) {
        return {
          goldPieces: 3,
          counts: { gold: 3 },
          bronzeFormatOnly: false,
          warnings: [],
          generatedAt: "2026-12-09T00:00:00Z",
        };
      }
      return {};
    });

    const app = mountApp(root, {
      ipc: createIpcClient(invoker),
      voiceProject: "/writing/voice",
      initialTabs: [
        {
          id: "ai-ish.md",
          title: "ai-ish.md",
          path: "/writing/drafts/ai-ish.md",
          content: draftText,
        },
      ],
    });

    // Auto-detects `section: notes` from YAML frontmatter on judgeActiveTab.
    await app.judgeActiveTab();
    expect(invoker).toHaveBeenCalledWith("judge_text", {
      project: "/writing/voice",
      text: draftText,
      section: "notes",
    });

    expect(root.querySelector('[data-testid="inspector-score"]')?.textContent).toBe(
      "Score 31 · 1 gap",
    );
    expect(
      root.querySelector('[data-testid="inspector-confidence"]')?.textContent,
    ).toBe("Confidence: low");
    expect(root.querySelectorAll(".gl-range-row")).toHaveLength(2);
    expect(
      root.querySelector('[data-testid="structure-em-dash-1"]')?.textContent,
    ).toBe("Em dash · 12.0 per 1k vs target 0");
    expect(
      root.querySelector('[data-testid="jump-check-0"]')?.textContent,
    ).toBe("fail · Avoid framework jargon");

    // Voice Lens underlines rendered in CodeMirror for banned, confirmed rule, and structure excerpt.
    expect(root.querySelectorAll(".cm-gl-lens-danger")).toHaveLength(2); // delve, seamless
    expect(root.querySelectorAll(".cm-gl-lens-warning")).toHaveLength(2); // elevate, not a note...

    // Clicking a banned tell button selects its prose occurrence in CodeMirror.
    root.querySelector<HTMLButtonElement>('[data-testid="jump-banned-0"]')?.click();
    const sel = app.editor.view.state.selection.main;
    expect(draftText.slice(sel.from, sel.to)).toBe("delve");

    // Clicking a structural excerpt button selects the excerpt.
    root.querySelector<HTMLButtonElement>('[data-testid="jump-structure-0"]')?.click();
    const structSel = app.editor.view.state.selection.main;
    expect(draftText.slice(structSel.from, structSel.to)).toBe(
      "not a note, it's a framework",
    );

    // Next placeholder (F8) jumps through both placeholders and wraps.
    app.root.dispatchEvent(new KeyboardEvent("keydown", { key: "F8", bubbles: true }));
    const ph1 = app.editor.view.state.selection.main;
    expect(draftText.slice(ph1.from, ph1.to)).toBe("[WRITER: add story]");
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Placeholder 1 of 2",
    );

    app.root.dispatchEvent(new KeyboardEvent("keydown", { key: "F8", bubbles: true }));
    const ph2 = app.editor.view.state.selection.main;
    expect(draftText.slice(ph2.from, ph2.to)).toBe("[WRITER: second note]");
    expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
      "Placeholder 2 of 2",
    );

    // Switching section dropdown to `all` omits `section` from IPC call and shows stale banner.
    const select = root.querySelector<HTMLSelectElement>(
      '[data-testid="inspector-section-select"]',
    );
    expect(select).not.toBeNull();
    select!.value = "all";
    select!.dispatchEvent(new Event("change", { bubbles: true }));

    await vi.waitFor(() => {
      expect(root.querySelector('[data-testid="inspector-score"]')?.textContent).toBe(
        "Score 26 · 1 gap",
      );
    });
    expect(invoker).toHaveBeenCalledWith("judge_text", {
      project: "/writing/voice",
      text: draftText,
    });
    expect(root.querySelector('[data-testid="inspector-stale-banner"]')).not.toBeNull();

    // Toggling Voice Lens via Ctrl+L clears underlines; pressing again restores them.
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "l", ctrlKey: true, bubbles: true }),
    );
    expect(app.isVoiceLensEnabled()).toBe(false);
    expect(root.querySelectorAll(".cm-gl-lens")).toHaveLength(0);

    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "l", ctrlKey: true, bubbles: true }),
    );
    expect(app.isVoiceLensEnabled()).toBe(true);
    expect(root.querySelectorAll(".cm-gl-lens")).toHaveLength(4);

    // Outline tab lists headings and jumps from Preview back to Write on click.
    app.setViewMode("preview");
    app.inspector.setActiveTab("outline");
    expect(root.querySelectorAll('[data-testid^="jump-heading-"]')).toHaveLength(2);
    root.querySelector<HTMLButtonElement>('[data-testid="jump-heading-1"]')?.click();
    expect(app.getViewMode()).toBe("write");
    expect(app.editor.getCursor().line).toBe(8);

    // Ctrl+J toggles inspector visibility.
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "j", ctrlKey: true, bubbles: true }),
    );
    expect(app.isInspectorVisible()).toBe(false);
    expect(
      root.querySelector<HTMLElement>('[data-testid="voice-inspector"]')?.hidden,
    ).toBe(true);

    app.destroy();
  });

  it("handles needsBuild -> Build voice guide flow, drops stale in-flight judge replies, and invalidates on voice watcher changes", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const bus = createEventBus();
    let built = false;
    const slowFirst = createDeferred<JudgeTextResult>();
    let judgeCallCount = 0;

    const invoker = vi.fn(async (cmd: string) => {
      if (cmd === IPC_COMMANDS.build) {
        built = true;
        return {
          goldPieces: 2,
          counts: { gold: 2 },
          bronzeFormatOnly: false,
          warnings: [],
          generatedAt: "2026-12-09T00:00:00Z",
        };
      }
      if (cmd === IPC_COMMANDS.judgeText) {
        judgeCallCount += 1;
        if (!built) {
          return {
            needsBuild: true,
            error: "No voice-stats.json yet. Run build first.",
          };
        }
        if (judgeCallCount === 2) {
          // Return after build completes, immediately.
          return aiIshReport({ score: 84, checks: [], banned: [], confirmedRules: [], structure: [] });
        }
        if (judgeCallCount === 3) {
          // Deliberately slow response to test stale-reply dropping.
          return slowFirst.promise;
        }
        return aiIshReport({ score: 95, checks: [], banned: [], confirmedRules: [], structure: [] });
      }
      return {};
    });

    const app = mountApp(root, {
      ipc: createIpcClient(invoker, bus.subscribe),
      voiceProject: "/writing/voice",
      judgeDelayMs: 5000,
      initialTabs: [
        {
          id: "draft.md",
          title: "draft.md",
          path: "/writing/drafts/draft.md",
          content: "First draft.",
        },
      ],
    });

    // 1. Before build: shows needsBuild message and Build button.
    await app.judgeActiveTab();
    expect(root.querySelector('[data-testid="inspector-voice-tab"]')?.textContent).toContain(
      "No voice guide yet.",
    );

    // Clicking Build calls `build` IPC and re-judges automatically.
    root.querySelector<HTMLButtonElement>('[data-testid="inspector-build-voice"]')?.click();
    await vi.waitFor(() => {
      expect(root.querySelector('[data-testid="inspector-score"]')?.textContent).toBe(
        "Score 84",
      );
    });
    expect(invoker).toHaveBeenCalledWith("build", { project: "/writing/voice" });

    // 2. Start a slow judge request (call #3), then edit the doc and run a newer judge (call #4).
    const slowPromise = app.judgeActiveTab();
    app.editor.view.dispatch({
      changes: { from: 0, to: app.editor.getValue().length, insert: "Updated clean draft." },
    });
    await app.judgeActiveTab();
    expect(root.querySelector('[data-testid="inspector-score"]')?.textContent).toBe(
      "Score 95",
    );

    // Resolve the superseded slow request: must be dropped unconditionally!
    slowFirst.resolve(aiIshReport({ score: 11 }));
    await slowPromise;
    expect(root.querySelector('[data-testid="inspector-score"]')?.textContent).toBe(
      "Score 95",
    );

    // 3. Watcher voiceDataChanged invalidates cached judge report immediately.
    bus.emit(STUDIO_EVENTS.event, {
      kind: "workspaceChanged",
      generation: 1,
      treeChanged: false,
      voiceDataChanged: true,
    });
    expect(root.querySelector('[data-testid="inspector-score"]')).toBeNull();
    expect(root.querySelector('[data-testid="inspector-voice-tab"]')?.textContent).toContain(
      "Voice score appears after the draft settles.",
    );

    app.destroy();
  });

  it("keeps an in-progress voice note and its caret across inspector updates", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const invoker = vi.fn(async (cmd: string) => {
      if (cmd === IPC_COMMANDS.judgeText) {
        return aiIshReport();
      }
      return {};
    });

    const app = mountApp(root, {
      ipc: createIpcClient(invoker),
      voiceProject: "/writing/voice",
      initialTabs: [
        {
          id: "draft.md",
          title: "draft.md",
          path: "/writing/drafts/draft.md",
          content: "Draft text.",
        },
      ],
    });

    await app.judgeActiveTab();
    const note = root.querySelector<HTMLTextAreaElement>(
      '[data-testid="inspector-note-input"]',
    );
    expect(note).not.toBeNull();
    note!.focus();
    note!.value = "Prefer concrete verbs.";
    note!.setSelectionRange(8, 8);
    note!.dispatchEvent(new Event("input"));

    // Toggling the voice lens sits right above the note box and re-renders.
    app.setVoiceLensEnabled(false);
    const afterToggle = root.querySelector<HTMLTextAreaElement>(
      '[data-testid="inspector-note-input"]',
    );
    expect(afterToggle).not.toBe(note);
    expect(afterToggle?.value).toBe("Prefer concrete verbs.");
    expect(document.activeElement).toBe(afterToggle);
    expect(afterToggle?.selectionStart).toBe(8);

    // Every draft keystroke re-renders the panel too.
    app.editor.view.dispatch({ changes: { from: 0, to: 0, insert: "x" } });
    expect(
      root.querySelector<HTMLTextAreaElement>('[data-testid="inspector-note-input"]')
        ?.value,
    ).toBe("Prefer concrete verbs.");

    // Saving the note clears the draft.
    root
      .querySelector<HTMLButtonElement>('[data-testid="inspector-save-style-note"]')
      ?.click();
    expect(
      root.querySelector<HTMLTextAreaElement>('[data-testid="inspector-note-input"]')
        ?.value,
    ).toBe("");

    app.destroy();
  });
});
