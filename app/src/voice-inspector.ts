import {
  extractHeadings,
  findPlaceholderRanges,
} from "./editor/markdown-decor.ts";
import type { JudgeCheckMetric, JudgeTextResult } from "./ipc.ts";
import { createUiScrollArea, createUiTabs } from "./ui/index.ts";

export type InspectorTabId = "voice" | "outline";

export interface VoiceInspectorState {
  readonly hasVoiceProject: boolean;
  readonly voiceLensEnabled: boolean;
  readonly section: string;
  readonly text: string;
  readonly placeholderToken?: string;
  readonly report: JudgeTextResult | null;
  readonly building?: boolean;
  readonly pendingDecisionCount?: number;
}

export interface VoiceInspectorCallbacks {
  readonly onSectionChange: (section: string) => void;
  readonly onToggleVoiceLens: (enabled: boolean) => void;
  readonly onNextPlaceholder: () => void;
  readonly onBuildVoice: () => void;
  readonly onJumpRange: (from: number, to: number) => void;
  readonly onJumpWord: (word: string) => void;
  readonly onJumpExcerpt: (excerpt: string) => void;
  readonly onJumpCheck: (query: string, detail: string) => void;
  readonly onSaveNote?: (kind: "style" | "audience", text: string) => void | Promise<void>;
  readonly onOpenRulesChecks?: () => void;
}

export interface VoiceInspectorHandle {
  readonly element: HTMLElement;
  update(state: VoiceInspectorState): void;
  setActiveTab(tab: InspectorTabId): void;
  getActiveTab(): InspectorTabId;
  setVisible(visible: boolean): void;
  isVisible(): boolean;
  destroy(): void;
}

/**
 * Count out-of-range checks in a judge report, matching
 * `editor/src/bridge.rs::JudgeReport::gap_count`.
 */
export function countReportGaps(report: JudgeTextResult): number {
  return (report.checks ?? []).filter((check) => check.status !== "ok").length;
}

/**
 * Format the score header line, matching `editor/src/ui/inspector.rs::report_body`.
 */
export function formatScoreSummary(report: JudgeTextResult): string {
  const score = report.score ?? 0;
  const gaps = countReportGaps(report);
  if (gaps === 0) {
    return `Score ${score}`;
  }
  if (gaps === 1) {
    return `Score ${score} · 1 gap`;
  }
  return `Score ${score} · ${gaps} gaps`;
}

function createQuietLabel(text: string): HTMLElement {
  const el = document.createElement("div");
  el.className = "gl-inspector-quiet";
  el.textContent = text;
  return el;
}

function createActionButton(
  label: string,
  options: {
    className?: string;
    testId?: string;
    title?: string;
    disabled?: boolean;
    dataset?: Record<string, string>;
    onClick: () => void;
  },
): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = options.className ?? "gl-inspector-item-btn";
  btn.textContent = label;
  if (options.testId) {
    btn.dataset["testid"] = options.testId;
  }
  if (options.title) {
    btn.title = options.title;
  }
  if (options.disabled) {
    btn.disabled = true;
  }
  if (options.dataset) {
    for (const [k, v] of Object.entries(options.dataset)) {
      btn.dataset[k] = v;
    }
  }
  btn.addEventListener("click", options.onClick);
  return btn;
}

function renderRangeBar(check: JudgeCheckMetric): HTMLElement {
  const values = [check.low, check.high, check.actual, 0];
  const finite = values.filter(Number.isFinite);
  const min = finite.length > 0 ? Math.min(...finite) : 0;
  const max = finite.length > 0 ? Math.max(...finite) : 1;
  const span = Math.max(max - min, 1e-6);

  const pct = (value: number): number => {
    if (!Number.isFinite(value)) {
      return 0;
    }
    return ((value - min) / span) * 100;
  };

  const bandLo = Math.min(check.low, check.high);
  const bandHi = Math.max(check.low, check.high);
  const bandLeft = Math.max(0, Math.min(100, pct(bandLo)));
  const bandWidth = Math.max(2, Math.min(100 - bandLeft, pct(bandHi) - bandLeft));
  const dotLeft = Math.max(0, Math.min(100, pct(check.actual)));
  const ok = check.status === "ok";

  const row = document.createElement("div");
  row.className = "gl-range-row";
  row.dataset["metric"] = check.metric;
  row.dataset["status"] = check.status;

  const header = document.createElement("div");
  header.className = "gl-range-header";

  const label = document.createElement("span");
  label.className = "gl-range-label";
  label.textContent = check.label;

  const actual = document.createElement("span");
  actual.className = "gl-range-actual";
  actual.textContent = Number.isFinite(check.actual) ? check.actual.toFixed(1) : "—";

  header.appendChild(label);
  header.appendChild(actual);

  const track = document.createElement("div");
  track.className = "gl-range-track";
  track.setAttribute(
    "aria-label",
    `${check.label}: ${actual.textContent}, target ${check.low.toFixed(1)} to ${check.high.toFixed(1)} (${check.status})`,
  );

  const band = document.createElement("div");
  band.className = ok ? "gl-range-band gl-range-band-ok" : "gl-range-band gl-range-band-warn";
  band.style.left = `${bandLeft.toFixed(2)}%`;
  band.style.width = `${bandWidth.toFixed(2)}%`;

  const dot = document.createElement("div");
  dot.className = ok ? "gl-range-dot gl-range-dot-ok" : "gl-range-dot gl-range-dot-danger";
  dot.style.left = `${dotLeft.toFixed(2)}%`;

  track.appendChild(band);
  track.appendChild(dot);

  row.appendChild(header);
  row.appendChild(track);
  return row;
}

export function createVoiceInspector(
  callbacks: VoiceInspectorCallbacks,
): VoiceInspectorHandle {
  const aside = document.createElement("aside");
  aside.className = "gl-inspector";
  aside.dataset["testid"] = "voice-inspector";
  aside.setAttribute("aria-label", "Voice Inspector");

  let activeTab: InspectorTabId = "voice";
  let visible = true;
  // The note draft lives in the panel state, not the textarea node: every
  // update() rebuilds the body, and typed text must survive that.
  let pendingNote = "";
  let lastState: VoiceInspectorState = {
    hasVoiceProject: false,
    voiceLensEnabled: true,
    section: "all",
    text: "",
    report: null,
  };

  const tabs = createUiTabs({
    ariaLabel: "Inspector views",
    defaultValue: "voice",
    tabClassName: "gl-inspector-tab-btn",
    tabs: [
      { id: "voice", label: "Voice" },
      { id: "outline", label: "Outline" },
    ],
    onChange: (nextId) => {
      activeTab = nextId === "outline" ? "outline" : "voice";
      render();
    },
  });

  const scrollArea = createUiScrollArea({
    ariaLabel: "Inspector content",
    className: "gl-inspector-scroll",
  });

  const body = document.createElement("div");
  body.className = "gl-inspector-body";
  body.dataset["testid"] = "inspector-body";
  scrollArea.content.appendChild(body);

  aside.appendChild(tabs.element);
  aside.appendChild(scrollArea.element);

  const renderVoiceTab = (state: VoiceInspectorState): HTMLElement => {
    const col = document.createElement("div");
    col.className = "gl-inspector-section";
    col.dataset["testid"] = "inspector-voice-tab";

    // Section selector (matching editor/src/ui/inspector.rs::section_select)
    const sectionGroup = document.createElement("label");
    sectionGroup.className = "gl-inspector-field";
    sectionGroup.appendChild(createQuietLabel("Section"));

    const select = document.createElement("select");
    select.className = "gl-inspector-select";
    select.dataset["testid"] = "inspector-section-select";
    select.setAttribute("aria-label", "Judge section");

    const options: string[] = ["all"];
    for (const sec of state.report?.availableSections ?? []) {
      if (!options.includes(sec)) {
        options.push(sec);
      }
    }
    const currentSection = state.section.length > 0 ? state.section : "all";
    if (!options.includes(currentSection)) {
      options.push(currentSection);
    }
    for (const opt of options) {
      const optionEl = document.createElement("option");
      optionEl.value = opt;
      optionEl.textContent = opt;
      optionEl.selected = opt === currentSection;
      select.appendChild(optionEl);
    }
    select.addEventListener("change", () => {
      callbacks.onSectionChange(select.value);
    });
    sectionGroup.appendChild(select);
    col.appendChild(sectionGroup);

    // Voice lens toggle
    const lensRow = document.createElement("label");
    lensRow.className = "gl-inspector-switch";
    const lensInput = document.createElement("input");
    lensInput.type = "checkbox";
    lensInput.setAttribute("role", "switch");
    lensInput.checked = state.voiceLensEnabled;
    lensInput.dataset["testid"] = "voice-lens-toggle";
    lensInput.addEventListener("change", () => {
      callbacks.onToggleVoiceLens(lensInput.checked);
    });
    const lensLabel = document.createElement("span");
    lensLabel.textContent = "Voice lens";
    lensRow.appendChild(lensInput);
    lensRow.appendChild(lensLabel);
    col.appendChild(lensRow);

    // Next placeholder (F8)
    col.appendChild(
      createActionButton("Next placeholder (F8)", {
        testId: "inspector-next-placeholder",
        className: "gl-inspector-ghost-btn",
        onClick: callbacks.onNextPlaceholder,
      }),
    );

    const report = state.report;
    if (report?.needsBuild) {
      col.appendChild(createQuietLabel("No voice guide yet."));
      col.appendChild(
        createActionButton(state.building ? "Building…" : "Build voice guide", {
          testId: "inspector-build-voice",
          className: "gl-inspector-primary-btn",
          disabled: Boolean(state.building),
          onClick: callbacks.onBuildVoice,
        }),
      );
      return col;
    }

    if (!report) {
      col.appendChild(
        createQuietLabel(
          state.hasVoiceProject
            ? "Voice score appears after the draft settles."
            : "Open a voice project to score drafts.",
        ),
      );
      if (state.hasVoiceProject) {
        col.appendChild(
          createActionButton(state.building ? "Building…" : "Build voice guide", {
            testId: "inspector-build-voice",
            className: "gl-inspector-primary-btn",
            disabled: Boolean(state.building),
            onClick: callbacks.onBuildVoice,
          }),
        );
      }
      return col;
    }

    // Score & gaps header
    const scoreEl = document.createElement("div");
    scoreEl.className = "gl-inspector-score";
    scoreEl.dataset["testid"] = "inspector-score";
    scoreEl.textContent = formatScoreSummary(report);
    col.appendChild(scoreEl);

    if (report.confidence) {
      const confEl = document.createElement("div");
      confEl.className = "gl-inspector-meta";
      confEl.dataset["testid"] = "inspector-confidence";
      confEl.textContent = `Confidence: ${report.confidence.level}`;
      col.appendChild(confEl);
    }

    if (report.stale) {
      const staleBox = document.createElement("div");
      staleBox.className = "gl-inspector-stale";
      staleBox.dataset["testid"] = "inspector-stale-banner";
      const staleText = document.createElement("div");
      staleText.textContent =
        "Voice guide is stale. Rebuild before trusting this score.";
      staleBox.appendChild(staleText);
      staleBox.appendChild(
        createActionButton(state.building ? "Building…" : "Build voice guide", {
          testId: "inspector-build-voice",
          className: "gl-inspector-primary-btn",
          disabled: Boolean(state.building),
          onClick: callbacks.onBuildVoice,
        }),
      );
      col.appendChild(staleBox);
    }

    if (report.error) {
      const errEl = document.createElement("div");
      errEl.className = "gl-inspector-error";
      errEl.dataset["testid"] = "inspector-error";
      errEl.textContent = report.error;
      col.appendChild(errEl);
    }

    // Metric range bars
    if ((report.checks ?? []).length > 0) {
      const checksBox = document.createElement("div");
      checksBox.className = "gl-inspector-group";
      checksBox.dataset["testid"] = "inspector-checks";
      for (const check of report.checks ?? []) {
        checksBox.appendChild(renderRangeBar(check));
      }
      col.appendChild(checksBox);
    }

    // Placeholders
    const phBox = document.createElement("div");
    phBox.className = "gl-inspector-group";
    phBox.dataset["testid"] = "inspector-placeholders";
    phBox.appendChild(createQuietLabel("Placeholders"));
    const placeholderRanges = findPlaceholderRanges(state.text, state.placeholderToken);
    if (placeholderRanges.length === 0) {
      phBox.appendChild(createQuietLabel("None in this draft."));
    } else {
      for (let i = 0; i < placeholderRanges.length; i += 1) {
        const range = placeholderRanges[i]!;
        const label = state.text.slice(range.from, range.to);
        phBox.appendChild(
          createActionButton(label, {
            testId: `jump-placeholder-${i}`,
            onClick: () => callbacks.onJumpRange(range.from, range.to),
          }),
        );
      }
    }
    col.appendChild(phBox);

    // Banned tells
    const bannedBox = document.createElement("div");
    bannedBox.className = "gl-inspector-group";
    bannedBox.dataset["testid"] = "inspector-banned";
    bannedBox.appendChild(createQuietLabel("Banned tells"));
    const banned = report.banned ?? [];
    if (banned.length === 0) {
      bannedBox.appendChild(createQuietLabel("None."));
    } else {
      for (let i = 0; i < banned.length; i += 1) {
        const hit = banned[i]!;
        const label = hit.count > 1 ? `${hit.tell} (${hit.count})` : hit.tell;
        bannedBox.appendChild(
          createActionButton(label, {
            testId: `jump-banned-${i}`,
            dataset: { tell: hit.tell },
            onClick: () => callbacks.onJumpWord(hit.tell),
          }),
        );
      }
    }
    col.appendChild(bannedBox);

    // Confirmed rules
    const rulesBox = document.createElement("div");
    rulesBox.className = "gl-inspector-group";
    rulesBox.dataset["testid"] = "inspector-confirmed-rules";
    rulesBox.appendChild(createQuietLabel("Confirmed rules"));
    const rules = report.confirmedRules ?? [];
    if (rules.length === 0) {
      rulesBox.appendChild(createQuietLabel("None."));
    } else {
      for (let i = 0; i < rules.length; i += 1) {
        const hit = rules[i]!;
        const label = hit.count > 1 ? `${hit.word} (${hit.count})` : hit.word;
        rulesBox.appendChild(
          createActionButton(label, {
            testId: `jump-rule-${i}`,
            dataset: { word: hit.word },
            onClick: () => callbacks.onJumpWord(hit.word),
          }),
        );
      }
    }
    col.appendChild(rulesBox);

    // Structure
    const structBox = document.createElement("div");
    structBox.className = "gl-inspector-group";
    structBox.dataset["testid"] = "inspector-structure";
    structBox.appendChild(createQuietLabel("Structure"));
    const structure = report.structure ?? [];
    if (structure.length === 0) {
      structBox.appendChild(createQuietLabel("None."));
    } else {
      for (let i = 0; i < structure.length; i += 1) {
        const hit = structure[i]!;
        if (hit.kind === "em-dash") {
          const summary = document.createElement("div");
          summary.className = "gl-inspector-meta";
          summary.dataset["testid"] = `structure-em-dash-${i}`;
          summary.textContent = `Em dash · ${hit.excerpt}`;
          structBox.appendChild(summary);
          continue;
        }
        const label = hit.excerpt.length > 0 ? hit.excerpt : hit.kind;
        structBox.appendChild(
          createActionButton(label, {
            testId: `jump-structure-${i}`,
            title: `Structural tell: ${hit.kind}`,
            onClick: () => callbacks.onJumpExcerpt(hit.excerpt),
          }),
        );
      }
    }
    col.appendChild(structBox);

    // Live checks
    const liveBox = document.createElement("div");
    liveBox.className = "gl-inspector-group";
    liveBox.dataset["testid"] = "inspector-live-checks";
    liveBox.appendChild(createQuietLabel("Live checks"));
    const liveChecks = report.confirmedChecks ?? [];
    if (liveChecks.length === 0) {
      liveBox.appendChild(createQuietLabel("None confirmed."));
    } else {
      for (let i = 0; i < liveChecks.length; i += 1) {
        const check = liveChecks[i]!;
        const mark = check.pass ? "pass" : "fail";
        const detail = check.text ?? check.span;
        const query = check.span.length > 0 ? check.span : detail;
        liveBox.appendChild(
          createActionButton(`${mark} · ${detail}`, {
            testId: `jump-check-${i}`,
            dataset: { pass: String(check.pass) },
            onClick: () => callbacks.onJumpCheck(query, detail),
          }),
        );
      }
    }
    col.appendChild(liveBox);

    if (callbacks.onOpenRulesChecks) {
      const reviewBox = document.createElement("div");
      reviewBox.className = "gl-inspector-group";
      const pending = state.pendingDecisionCount ?? 0;
      const reviewLabel =
        pending > 0 ? `Rules & Checks (${pending})` : "Rules & Checks";
      reviewBox.appendChild(
        createActionButton(reviewLabel, {
          className: "gl-inspector-action-btn",
          testId: "inspector-open-rules-checks",
          onClick: () => callbacks.onOpenRulesChecks?.(),
        }),
      );
      col.appendChild(reviewBox);
    }

    if (callbacks.onSaveNote) {
      const noteBox = document.createElement("div");
      noteBox.className = "gl-inspector-group";
      noteBox.dataset["testid"] = "inspector-save-note";
      noteBox.appendChild(createQuietLabel("Save voice note"));

      const noteInput = document.createElement("textarea");
      noteInput.className = "gl-inspector-note-input";
      noteInput.rows = 2;
      noteInput.placeholder = "Save a durable rule (STYLE.md) or reader note (AUDIENCE.md)…";
      noteInput.dataset["testid"] = "inspector-note-input";
      noteInput.value = pendingNote;
      noteInput.addEventListener("input", () => {
        pendingNote = noteInput.value;
      });
      noteBox.appendChild(noteInput);

      const noteActions = document.createElement("div");
      noteActions.className = "gl-inspector-note-actions";
      noteActions.appendChild(
        createActionButton("Save to STYLE.md", {
          className: "gl-inspector-action-btn",
          testId: "inspector-save-style-note",
          onClick: () => {
            const text = noteInput.value.trim();
            if (text.length === 0) {
              return;
            }
            pendingNote = "";
            noteInput.value = "";
            void callbacks.onSaveNote?.("style", text);
          },
        }),
      );
      noteActions.appendChild(
        createActionButton("Save to AUDIENCE.md", {
          className: "gl-inspector-action-btn",
          testId: "inspector-save-audience-note",
          onClick: () => {
            const text = noteInput.value.trim();
            if (text.length === 0) {
              return;
            }
            pendingNote = "";
            noteInput.value = "";
            void callbacks.onSaveNote?.("audience", text);
          },
        }),
      );
      noteBox.appendChild(noteActions);
      col.appendChild(noteBox);
    }

    return col;
  };

  const renderOutlineTab = (state: VoiceInspectorState): HTMLElement => {
    const col = document.createElement("div");
    col.className = "gl-inspector-section";
    col.dataset["testid"] = "inspector-outline";
    col.appendChild(createQuietLabel("Document outline"));

    const headings = extractHeadings(state.text);
    if (headings.length === 0) {
      col.appendChild(createQuietLabel("No headings yet."));
      return col;
    }

    for (let i = 0; i < headings.length; i += 1) {
      const heading = headings[i]!;
      const indent = "  ".repeat(Math.max(0, heading.level - 1));
      col.appendChild(
        createActionButton(`${indent}${heading.title}`, {
          testId: `jump-heading-${i}`,
          onClick: () => callbacks.onJumpRange(heading.offset, heading.offset),
        }),
      );
    }
    return col;
  };

  const noteInputIn = (): HTMLTextAreaElement | null =>
    body.querySelector<HTMLTextAreaElement>('[data-testid="inspector-note-input"]');

  const render = () => {
    const focusedNote = noteInputIn();
    const hadNoteFocus = focusedNote !== null && focusedNote === document.activeElement;
    const caret = hadNoteFocus ? focusedNote.selectionStart : 0;
    body.replaceChildren(
      activeTab === "outline" ? renderOutlineTab(lastState) : renderVoiceTab(lastState),
    );
    if (hadNoteFocus) {
      const nextNote = noteInputIn();
      if (nextNote) {
        nextNote.focus();
        const offset = Math.min(caret, nextNote.value.length);
        nextNote.setSelectionRange(offset, offset);
      }
    }
  };

  render();

  return {
    element: aside,
    update(state: VoiceInspectorState) {
      lastState = state;
      render();
    },
    setActiveTab(tab: InspectorTabId) {
      activeTab = tab;
      tabs.select(tab);
      render();
    },
    getActiveTab() {
      return activeTab;
    },
    setVisible(nextVisible: boolean) {
      visible = nextVisible;
      aside.hidden = !nextVisible;
    },
    isVisible() {
      return visible;
    },
    destroy() {
      aside.remove();
    },
  };
}
