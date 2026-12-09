import { countWords, type CursorPosition } from "./editor/markdown-editor.ts";
import type { JudgeTextResult } from "./ipc.ts";
import type { DocumentTab } from "./tabs-state.ts";
import { countReportGaps } from "./voice-inspector.ts";

export interface StatusBarCallbacks {
  readonly onToggleInspector: () => void;
  readonly onToggleAutosave: () => void;
}

export interface StatusBarState {
  readonly activeTab: DocumentTab | null;
  readonly viewMode: "write" | "preview" | "compare";
  readonly statusMessage: string;
  readonly cursor: CursorPosition;
  readonly voiceProject: string | null;
  readonly judgeReport: JudgeTextResult | null;
  readonly autosaveEnabled: boolean;
}

export interface StatusBarHandle {
  readonly element: HTMLElement;
  update(state: StatusBarState): void;
  setStatusMessage(message: string): void;
  setCursor(cursor: CursorPosition): void;
  destroy(): void;
}

/** Estimate reading time in minutes (200 wpm, minimum 1 min when non-empty). */
export function estimateReadingMinutes(wordCount: number): number {
  if (wordCount <= 0) {
    return 0;
  }
  return Math.max(1, Math.round(wordCount / 200));
}

/**
 * Format the clickable Voice pill label, matching
 * `editor/src/state/voice.rs::voice_pill_label`.
 */
export function formatVoicePillLabel(
  voiceProject: string | null,
  report: JudgeTextResult | null,
): string | null {
  if (voiceProject === null) {
    return null;
  }
  const projectName = voiceProject.split("/").filter(Boolean).pop() ?? "voice";
  if (!report) {
    return `Voice: ${projectName}`;
  }
  if (report.needsBuild) {
    return "Build voice";
  }
  if (report.error && (report.checks?.length ?? 0) === 0) {
    return `Voice: ${projectName}`;
  }
  const score = report.score ?? 0;
  const gaps = countReportGaps(report);
  if (gaps === 0) {
    return `Voice: ${score}`;
  }
  if (gaps === 1) {
    return `Voice: ${score} · 1 gap`;
  }
  return `Voice: ${score} · ${gaps} gaps`;
}

/**
 * Bottom status bar matching `editor/src/ui/status_bar.rs` while preserving
 * existing test IDs (`status-bar`, `status-doc`, `status-message`,
 * `status-cursor`, `status-words`) and adding session badge, reading time,
 * clickable Voice pill, and Auto-save toggle.
 */
export function createStatusBar(callbacks: StatusBarCallbacks): StatusBarHandle {
  const bar = document.createElement("footer");
  bar.className = "gl-statusbar";
  bar.dataset["testid"] = "status-bar";
  bar.setAttribute("role", "status");

  const left = document.createElement("div");
  left.className = "gl-statusbar-group";

  const docEl = document.createElement("span");
  docEl.className = "gl-statusbar-item";
  docEl.dataset["testid"] = "status-doc";

  const sessionEl = document.createElement("span");
  sessionEl.className = "gl-statusbar-pill";
  sessionEl.dataset["testid"] = "status-session";
  sessionEl.hidden = true;

  const messageEl = document.createElement("span");
  messageEl.className = "gl-statusbar-item";
  messageEl.dataset["testid"] = "status-message";

  left.appendChild(docEl);
  left.appendChild(sessionEl);
  left.appendChild(messageEl);

  const right = document.createElement("div");
  right.className = "gl-statusbar-group";

  const cursorEl = document.createElement("span");
  cursorEl.className = "gl-statusbar-item";
  cursorEl.dataset["testid"] = "status-cursor";

  const wordsEl = document.createElement("span");
  wordsEl.className = "gl-statusbar-item";
  wordsEl.dataset["testid"] = "status-words";

  const readEl = document.createElement("span");
  readEl.className = "gl-statusbar-item gl-statusbar-faint";
  readEl.dataset["testid"] = "status-read-time";

  const voicePillBtn = document.createElement("button");
  voicePillBtn.type = "button";
  voicePillBtn.className = "gl-statusbar-btn";
  voicePillBtn.dataset["testid"] = "status-voice-pill";
  voicePillBtn.title = "Toggle Voice Inspector";
  voicePillBtn.hidden = true;
  const onVoiceClick = () => callbacks.onToggleInspector();
  voicePillBtn.addEventListener("click", onVoiceClick);

  const autosaveBtn = document.createElement("button");
  autosaveBtn.type = "button";
  autosaveBtn.className = "gl-statusbar-btn";
  autosaveBtn.dataset["testid"] = "status-autosave";
  autosaveBtn.title = "Toggle automatic saving for workspace files";
  autosaveBtn.textContent = "Auto-save: On";
  const onAutosaveClick = () => callbacks.onToggleAutosave();
  autosaveBtn.addEventListener("click", onAutosaveClick);

  right.appendChild(cursorEl);
  right.appendChild(wordsEl);
  right.appendChild(readEl);
  right.appendChild(voicePillBtn);
  right.appendChild(autosaveBtn);

  bar.appendChild(left);
  bar.appendChild(right);

  const setCursor = (cursor: CursorPosition) => {
    cursorEl.textContent = `Ln ${cursor.line}, Col ${cursor.col}`;
  };

  const setStatusMessage = (message: string) => {
    messageEl.textContent = message;
  };

  const update = (state: StatusBarState) => {
    const tab = state.activeTab;
    if (tab) {
      const mode =
        state.viewMode === "preview"
          ? "Preview"
          : state.viewMode === "compare"
            ? "Compare"
            : tab.externalConflict
              ? "Disk conflict — resolve above"
              : tab.lastSaveError
                ? `Save failed`
                : tab.readOnly
                  ? "Read-only"
                  : tab.dirty
                    ? "Modified"
                    : "Write";
      const displayPath = tab.relPath ?? tab.path;
      const suffix = tab.sessionLocalOnly ? " · Session copy" : "";
      docEl.textContent = `${displayPath} · ${mode}${suffix}`;

      const words = countWords(tab.content);
      wordsEl.textContent = `${words} ${words === 1 ? "word" : "words"}`;
      const mins = estimateReadingMinutes(words);
      readEl.textContent = mins > 0 ? `~${mins} min read` : "";
      readEl.hidden = mins === 0;

      if (tab.sessionId !== null) {
        sessionEl.textContent =
          tab.sessionFinished || tab.readOnly ? "Session: finished" : "Session: editing";
        sessionEl.hidden = false;
      } else {
        sessionEl.hidden = true;
      }
    } else {
      docEl.textContent = "";
      wordsEl.textContent = "";
      readEl.hidden = true;
      sessionEl.hidden = true;
    }

    setStatusMessage(state.statusMessage);
    setCursor(state.cursor);

    const pillLabel = formatVoicePillLabel(state.voiceProject, state.judgeReport);
    if (pillLabel !== null) {
      voicePillBtn.textContent = pillLabel;
      voicePillBtn.hidden = false;
    } else {
      voicePillBtn.hidden = true;
    }

    autosaveBtn.textContent = state.autosaveEnabled ? "Auto-save: On" : "Auto-save: Off";
    autosaveBtn.setAttribute("aria-pressed", String(state.autosaveEnabled));
  };

  return {
    element: bar,
    update,
    setStatusMessage,
    setCursor,
    destroy() {
      voicePillBtn.removeEventListener("click", onVoiceClick);
      autosaveBtn.removeEventListener("click", onAutosaveClick);
      bar.remove();
    },
  };
}
