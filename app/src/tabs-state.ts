import { parseFrontmatterFields } from "./editor/markdown-decor.ts";
import type { ExternalConflictInfo, FileKind, JudgeTextResult } from "./ipc.ts";

export interface CachedJudgeReport {
  readonly voiceProject: string;
  readonly generation: number;
  readonly judgeEpoch: number;
  readonly section: string;
  readonly report: JudgeTextResult;
}

export interface ApplyJudgeReportParams {
  readonly docId: string;
  readonly voiceProject: string;
  readonly requestId: number;
  readonly generation: number;
  readonly judgeEpoch: number;
  readonly section: string;
  readonly report: JudgeTextResult;
}

/**
 * Pure tab ownership and document lifecycle state enforcing `AGENTS.md` and
 * `editor/AGENTS.md` invariants:
 *
 * 1. One open editor tab owns a `(voiceProject, sessionId)` pair. Opening that
 *    session again focuses the existing tab.
 * 2. One open tab owns a writable `mirrorPath`. A linked file already open in
 *    another tab (either directly or as another tab's `mirrorPath`) forces the
 *    session tab to stay a session-local copy (`mirrorPath = null`,
 *    `sessionLocalOnly = true`).
 * 3. Opening a workspace file that is already mirrored by an open session tab
 *    focuses that owning session tab rather than creating a competing writer.
 * 4. Read-only tabs cannot be mutated through state updates, and failed saves
 *    preserve dirty state until a write succeeds.
 */

export interface DocumentTab {
  readonly id: string;
  readonly title: string;
  readonly path: string;
  readonly relPath?: string;
  readonly kind?: FileKind;
  readonly readOnly: boolean;
  /** Backing file on disk (false for initial in-memory welcome/stub tabs). */
  readonly backedByDisk: boolean;
  /** Last loaded or saved SHA-256 hash on disk, used for conflict checking. */
  diskSha256: string | null;
  content: string;
  savedContent: string;
  dirty: boolean;
  readonly voiceProject: string | null;
  readonly sessionId: string | null;
  readonly beforePath?: string | null;
  beforeContent?: string | null;
  readonly sessionOrigin?: string | null;
  readonly sessionSection?: string | null;
  sessionFinished: boolean;
  mirrorPath: string | null;
  /** SHA-256 baseline the autosave mirror must still match before writing. */
  mirrorExpectedSha256: string | null;
  sessionLocalOnly: boolean;
  lastSaveError: string | null;
  externalConflict: ExternalConflictInfo | null;
  previousExternalContent: string | null;
  generation: number;
  judgeEpoch: number;
  sectionOverride: string | null;
  latestJudgeRequestId: number | null;
  cachedJudge: CachedJudgeReport | null;
}

export interface InitialTabInput {
  readonly id: string;
  readonly title: string;
  readonly path: string;
  readonly relPath?: string;
  readonly kind?: FileKind;
  readonly readOnly?: boolean;
  readonly backedByDisk?: boolean;
  readonly diskSha256?: string | null;
  readonly content: string;
  readonly voiceProject?: string | null;
  readonly sessionId?: string | null;
  readonly beforePath?: string | null;
  readonly beforeContent?: string | null;
  readonly sessionOrigin?: string | null;
  readonly sessionSection?: string | null;
  readonly sessionFinished?: boolean;
  readonly mirrorPath?: string | null;
}

export interface OpenFileTabInput {
  readonly path: string;
  readonly title: string;
  readonly relPath?: string;
  readonly kind?: FileKind;
  readonly readOnly: boolean;
  readonly content: string;
  readonly sha256: string;
}

export interface OpenSessionTabInput {
  readonly voiceProject: string;
  readonly sessionId: string;
  readonly title: string;
  readonly afterPath: string;
  readonly content: string;
  readonly sha256: string;
  readonly readOnly: boolean;
  readonly beforePath?: string | null;
  readonly beforeContent?: string | null;
  readonly sessionOrigin?: string | null;
  readonly sessionSection?: string | null;
  readonly sessionFinished?: boolean;
  /** Requested writable workspace file to mirror edits into, if any. */
  readonly mirrorPath?: string | null;
  /** SHA-256 of `mirrorPath` when it still matched the session baseline. */
  readonly mirrorExpectedSha256?: string | null;
}

export interface OpenTabOutcome {
  readonly tab: DocumentTab;
  readonly action: "opened" | "focused";
  readonly notice: string | null;
}

export function normalizePathKey(path: string): string {
  if (path === "/") {
    return "/";
  }
  return path.replace(/\/+$/, "");
}

/**
 * Matches `editor/src/state/voice.rs::judge_target`: skip project/session JSON metadata files.
 */
export function isJudgeTarget(tab: Pick<DocumentTab, "path">): boolean {
  const name = tab.path.split("/").pop() ?? "";
  return name !== "manifest.json" && name !== "receipt.json";
}

/**
 * Resolve the active judge section for a document, checking explicit user override
 * first and YAML frontmatter `section:` second (`editor/src/state/voice.rs::section_for_document`).
 */
export function sectionForDocument(
  tab: Pick<DocumentTab, "content" | "sectionOverride">,
): string {
  if (tab.sectionOverride !== null) {
    return tab.sectionOverride.length > 0 ? tab.sectionOverride : "all";
  }
  const fm = parseFrontmatterFields(tab.content).find((f) => f.key === "section");
  if (fm && fm.value.length > 0) {
    return fm.value;
  }
  return "all";
}

function sessionKey(voiceProject: string, sessionId: string): string {
  return `${normalizePathKey(voiceProject)}::${sessionId}`;
}

export function verifyTabInvariants(tabs: readonly DocumentTab[]): string[] {
  const violations: string[] = [];
  const seenSessions = new Set<string>();
  const seenMirrors = new Set<string>();
  const tabPaths = new Map<string, string>();

  for (const tab of tabs) {
    tabPaths.set(tab.id, normalizePathKey(tab.path));
  }

  for (const tab of tabs) {
    if (tab.voiceProject !== null && tab.sessionId !== null) {
      const key = sessionKey(tab.voiceProject, tab.sessionId);
      if (seenSessions.has(key)) {
        violations.push(`Duplicate session tab for (${tab.voiceProject}, ${tab.sessionId})`);
      }
      seenSessions.add(key);
    }

    if (tab.mirrorPath !== null) {
      if (tab.readOnly) {
        violations.push(`Read-only tab ${tab.id} cannot own writable mirrorPath ${tab.mirrorPath}`);
      }
      const mirrorKey = normalizePathKey(tab.mirrorPath);
      if (seenMirrors.has(mirrorKey)) {
        violations.push(`Duplicate writable mirrorPath ${tab.mirrorPath}`);
      }
      seenMirrors.add(mirrorKey);

      for (const [otherId, otherPath] of tabPaths.entries()) {
        if (otherId !== tab.id && otherPath === mirrorKey) {
          violations.push(
            `Tab ${tab.id} owns mirrorPath ${tab.mirrorPath} while another tab (${otherId}) owns that file`,
          );
        }
      }
    }
  }

  return violations;
}

export class TabManager {
  private readonly tabs: DocumentTab[] = [];
  private activeTabId: string | null = null;
  private nextIdCounter = 1;

  constructor(initialTabs: readonly InitialTabInput[] = []) {
    for (const input of initialTabs) {
      const readOnly = input.readOnly ?? false;
      const requestedMirror =
        !readOnly && input.mirrorPath ? normalizePathKey(input.mirrorPath) : null;
      const canClaimMirror =
        requestedMirror !== null && !this.isFileOwnedByOtherTab(requestedMirror, null);

      const tab: DocumentTab = {
        id: input.id,
        title: input.title,
        path: input.path,
        ...(input.relPath !== undefined ? { relPath: input.relPath } : {}),
        ...(input.kind !== undefined ? { kind: input.kind } : {}),
        readOnly,
        backedByDisk: input.backedByDisk ?? false,
        diskSha256: input.diskSha256 ?? null,
        content: input.content,
        savedContent: input.content,
        dirty: false,
        voiceProject: input.voiceProject ?? null,
        sessionId: input.sessionId ?? null,
        ...(input.beforePath !== undefined ? { beforePath: input.beforePath } : {}),
        beforeContent: input.beforeContent ?? null,
        ...(input.sessionOrigin !== undefined ? { sessionOrigin: input.sessionOrigin } : {}),
        ...(input.sessionSection !== undefined ? { sessionSection: input.sessionSection } : {}),
        sessionFinished: input.sessionFinished ?? false,
        mirrorPath: canClaimMirror ? requestedMirror : null,
        mirrorExpectedSha256: null,
        sessionLocalOnly:
          input.sessionId !== undefined &&
          input.sessionId !== null &&
          requestedMirror !== null &&
          !canClaimMirror,
        lastSaveError: null,
        externalConflict: null,
        previousExternalContent: null,
        generation: 0,
        judgeEpoch: 0,
        sectionOverride: null,
        latestJudgeRequestId: null,
        cachedJudge: null,
      };
      this.tabs.push(tab);
    }
    this.activeTabId = this.tabs[0]?.id ?? null;
  }

  list(): readonly DocumentTab[] {
    return this.tabs;
  }

  getActiveTabId(): string | null {
    return this.activeTabId;
  }

  getActiveTab(): DocumentTab | null {
    if (!this.activeTabId) {
      return null;
    }
    return this.tabs.find((tab) => tab.id === this.activeTabId) ?? null;
  }

  getTab(tabId: string): DocumentTab | undefined {
    return this.tabs.find((tab) => tab.id === tabId);
  }

  findByFilePath(path: string): DocumentTab | undefined {
    const key = normalizePathKey(path);
    return this.tabs.find(
      (tab) =>
        normalizePathKey(tab.path) === key ||
        (tab.mirrorPath !== null && normalizePathKey(tab.mirrorPath) === key),
    );
  }

  findBySession(voiceProject: string, sessionId: string): DocumentTab | undefined {
    const targetProject = normalizePathKey(voiceProject);
    return this.tabs.find(
      (tab) =>
        tab.voiceProject !== null &&
        normalizePathKey(tab.voiceProject) === targetProject &&
        tab.sessionId === sessionId,
    );
  }

  select(tabId: string): DocumentTab | null {
    const found = this.tabs.find((tab) => tab.id === tabId);
    if (!found) {
      return null;
    }
    this.activeTabId = found.id;
    return found;
  }

  openFileTab(input: OpenFileTabInput): OpenTabOutcome {
    const existing = this.findByFilePath(input.path);
    if (existing) {
      this.activeTabId = existing.id;
      return { tab: existing, action: "focused", notice: null };
    }

    const id = `file:${normalizePathKey(input.path)}`;
    const uniqueId = this.tabs.some((tab) => tab.id === id)
      ? `${id}#${this.nextIdCounter++}`
      : id;

    const tab: DocumentTab = {
      id: uniqueId,
      title: input.title,
      path: input.path,
      ...(input.relPath !== undefined ? { relPath: input.relPath } : {}),
      ...(input.kind !== undefined ? { kind: input.kind } : {}),
      readOnly: input.readOnly,
      backedByDisk: true,
      diskSha256: input.sha256,
      content: input.content,
      savedContent: input.content,
      dirty: false,
      voiceProject: null,
      sessionId: null,
      beforeContent: null,
      sessionFinished: false,
      mirrorPath: null,
      mirrorExpectedSha256: null,
      sessionLocalOnly: false,
      lastSaveError: null,
      externalConflict: null,
      previousExternalContent: null,
      generation: 0,
      judgeEpoch: 0,
      sectionOverride: null,
      latestJudgeRequestId: null,
      cachedJudge: null,
    };

    this.tabs.push(tab);
    this.activeTabId = tab.id;
    return { tab, action: "opened", notice: null };
  }

  openSessionTab(input: OpenSessionTabInput): OpenTabOutcome {
    const existing = this.findBySession(input.voiceProject, input.sessionId);
    if (existing) {
      this.activeTabId = existing.id;
      return { tab: existing, action: "focused", notice: null };
    }

    let mirrorPath: string | null = null;
    let mirrorExpectedSha256: string | null = null;
    let sessionLocalOnly = false;
    let notice: string | null = null;

    if (!input.readOnly && input.mirrorPath) {
      const normalizedMirror = normalizePathKey(input.mirrorPath);
      if (this.isFileOwnedByOtherTab(normalizedMirror, null)) {
        mirrorPath = null;
        sessionLocalOnly = true;
        notice =
          "The linked workspace file is open in another tab. Editing the session copy.";
      } else {
        mirrorPath = normalizedMirror;
        mirrorExpectedSha256 = input.mirrorExpectedSha256 ?? null;
      }
    }

    const id = `session:${sessionKey(input.voiceProject, input.sessionId)}`;
    const tab: DocumentTab = {
      id,
      title: input.title,
      path: input.afterPath,
      kind: input.readOnly ? "readOnlyImmutable" : "writing",
      readOnly: input.readOnly,
      backedByDisk: true,
      diskSha256: input.sha256,
      content: input.content,
      savedContent: input.content,
      dirty: false,
      voiceProject: normalizePathKey(input.voiceProject),
      sessionId: input.sessionId,
      ...(input.beforePath !== undefined ? { beforePath: input.beforePath } : {}),
      beforeContent: input.beforeContent ?? null,
      ...(input.sessionOrigin !== undefined ? { sessionOrigin: input.sessionOrigin } : {}),
      ...(input.sessionSection !== undefined ? { sessionSection: input.sessionSection } : {}),
      sessionFinished: input.sessionFinished ?? input.readOnly,
      mirrorPath,
      mirrorExpectedSha256,
      sessionLocalOnly,
      lastSaveError: null,
      externalConflict: null,
      previousExternalContent: null,
      generation: 0,
      judgeEpoch: 0,
      sectionOverride: null,
      latestJudgeRequestId: null,
      cachedJudge: null,
    };

    this.tabs.push(tab);
    this.activeTabId = tab.id;
    return { tab, action: "opened", notice };
  }

  /**
   * Attempt to assign a writable `mirrorPath` to an existing session tab.
   * Refuses (keeping `mirrorPath = null`, `sessionLocalOnly = true`) when the
   * tab is read-only or when another open tab already owns that path.
   */
  claimMirrorPath(tabId: string, mirrorPath: string): boolean {
    const tab = this.getTab(tabId);
    if (!tab || tab.readOnly) {
      return false;
    }
    const normalized = normalizePathKey(mirrorPath);
    if (this.isFileOwnedByOtherTab(normalized, tab.id)) {
      tab.mirrorPath = null;
      tab.mirrorExpectedSha256 = null;
      tab.sessionLocalOnly = true;
      return false;
    }
    tab.mirrorPath = normalized;
    tab.mirrorExpectedSha256 = null;
    tab.sessionLocalOnly = false;
    return true;
  }

  /**
   * Release mirror ownership (e.g. when a session finishes or its linked file
   * diverges/disappears).
   */
  releaseMirrorPath(tabId: string): void {
    const tab = this.getTab(tabId);
    if (!tab) {
      return;
    }
    tab.mirrorPath = null;
    tab.mirrorExpectedSha256 = null;
    if (tab.sessionId !== null) {
      tab.sessionLocalOnly = true;
    }
  }

  /**
   * Cache or clear the session baseline (`before.md`) text for a tab.
   */
  setBeforeContent(tabId: string, beforeContent: string | null): void {
    const tab = this.getTab(tabId);
    if (tab) {
      tab.beforeContent = beforeContent;
    }
  }

  /**
   * Archive a finished edit session tab as read-only and release any mirror link.
   */
  markSessionFinished(tabId: string): boolean {
    const tab = this.getTab(tabId);
    if (!tab || tab.sessionId === null) {
      return false;
    }
    (tab as { readOnly: boolean }).readOnly = true;
    (tab as { kind?: FileKind }).kind = "readOnlyImmutable";
    tab.sessionFinished = true;
    tab.mirrorPath = null;
    tab.mirrorExpectedSha256 = null;
    tab.sessionLocalOnly = false;
    tab.dirty = false;
    tab.savedContent = tab.content;
    tab.lastSaveError = null;
    return true;
  }

  /**
   * Enforce editability in state (per `editor/AGENTS.md`): read-only buffers
   * reject mutations unconditionally.
   */
  updateContent(tabId: string, nextContent: string): boolean {
    const tab = this.getTab(tabId);
    if (!tab || tab.readOnly) {
      return false;
    }
    tab.content = nextContent;
    tab.dirty = tab.content !== tab.savedContent;
    tab.generation += 1;
    return true;
  }

  /**
   * Record a successful save. Preserves `dirty = true` if newer edits arrived
   * while the save was in flight (edit-during-save race).
   */
  markSaved(tabId: string, savedContent: string, newSha256: string): void {
    const tab = this.getTab(tabId);
    if (!tab) {
      return;
    }
    tab.savedContent = savedContent;
    tab.diskSha256 = newSha256;
    tab.dirty = tab.content !== tab.savedContent;
    tab.lastSaveError = null;
    tab.externalConflict = null;
  }

  /**
   * Record an external on-disk conflict without discarding the user's dirty buffer.
   */
  setExternalConflict(tabId: string, conflict: ExternalConflictInfo): void {
    const tab = this.getTab(tabId);
    if (!tab) {
      return;
    }
    tab.externalConflict = conflict;
  }

  /**
   * Clear an active external conflict (e.g. after Keep Mine, Reload, or external revert).
   */
  clearExternalConflict(tabId: string): void {
    const tab = this.getTab(tabId);
    if (!tab) {
      return;
    }
    tab.externalConflict = null;
  }

  /**
   * Acknowledge an observed disk SHA-256 (Keep Mine) so the next save replaces disk.
   */
  acknowledgeExternalDiskHash(tabId: string, diskSha256: string): void {
    const tab = this.getTab(tabId);
    if (!tab) {
      return;
    }
    tab.diskSha256 = diskSha256;
    tab.externalConflict = null;
    tab.lastSaveError = null;
  }

  /**
   * Replace a tab's buffer with external disk content (clean reload or Reload from Disk).
   */
  applyExternalReload(
    tabId: string,
    diskContent: string,
    diskSha256: string,
    previousContent?: string,
  ): boolean {
    const tab = this.getTab(tabId);
    if (!tab) {
      return false;
    }
    tab.previousExternalContent = previousContent ?? tab.content;
    tab.content = diskContent;
    tab.savedContent = diskContent;
    tab.diskSha256 = diskSha256;
    tab.dirty = false;
    tab.lastSaveError = null;
    tab.externalConflict = null;
    tab.generation += 1;
    return true;
  }

  /**
   * Single validated accessor for the active tab's cached judge report
   * (`editor/AGENTS.md`: keyed by `(voiceProject, judgeEpoch, section)`).
   */
  getActiveJudgeReport(voiceProject: string | null): JudgeTextResult | null {
    if (voiceProject === null) {
      return null;
    }
    const tab = this.getActiveTab();
    if (!tab || !isJudgeTarget(tab) || !tab.cachedJudge) {
      return null;
    }
    const cached = tab.cachedJudge;
    if (
      cached.voiceProject !== normalizePathKey(voiceProject) ||
      cached.judgeEpoch !== tab.judgeEpoch ||
      cached.section !== sectionForDocument(tab)
    ) {
      return null;
    }
    return cached.report;
  }

  /**
   * Override a tab's judge section, bumping `judgeEpoch` and invalidating its cache.
   */
  setSectionOverride(tabId: string, section: string): boolean {
    const tab = this.getTab(tabId);
    if (!tab) {
      return false;
    }
    const normalized = section.length > 0 ? section : "all";
    if (sectionForDocument(tab) === normalized) {
      return false;
    }
    tab.sectionOverride = normalized;
    tab.judgeEpoch += 1;
    tab.latestJudgeRequestId = null;
    tab.cachedJudge = null;
    return true;
  }

  /**
   * Invalidate cached judge results across all open tabs (e.g. after `build` or
   * voice project watcher changes).
   */
  invalidateVoiceAnalysis(): void {
    for (const tab of this.tabs) {
      tab.judgeEpoch += 1;
      tab.latestJudgeRequestId = null;
      tab.cachedJudge = null;
    }
  }

  /** Stamp the latest in-flight judge request ID on a tab for stale-reply dropping. */
  recordJudgeRequest(tabId: string, requestId: number): void {
    const tab = this.getTab(tabId);
    if (tab) {
      tab.latestJudgeRequestId = requestId;
    }
  }

  /**
   * Store a judge reply only when `(docId, requestId, generation, judgeEpoch, section)`
   * still match the live tab; stale replies are dropped unconditionally.
   */
  applyJudgeReport(params: ApplyJudgeReportParams): boolean {
    const tab = this.getTab(params.docId);
    if (!tab) {
      return false;
    }
    if (
      tab.generation !== params.generation ||
      tab.judgeEpoch !== params.judgeEpoch ||
      tab.latestJudgeRequestId !== params.requestId ||
      sectionForDocument(tab) !== params.section
    ) {
      return false;
    }
    tab.cachedJudge = {
      voiceProject: normalizePathKey(params.voiceProject),
      generation: params.generation,
      judgeEpoch: params.judgeEpoch,
      section: params.section,
      report: params.report,
    };
    return true;
  }

  /**
   * Record a failed save while preserving the dirty buffer for retry.
   */
  markSaveFailed(tabId: string, errorMessage: string): void {
    const tab = this.getTab(tabId);
    if (!tab) {
      return;
    }
    tab.lastSaveError = errorMessage;
    tab.dirty = true;
  }

  closeTab(tabId: string, options: { force?: boolean } = {}): boolean {
    const index = this.tabs.findIndex((tab) => tab.id === tabId);
    if (index === -1) {
      return false;
    }
    const target = this.tabs[index];
    if (!target) {
      return false;
    }
    if (target.dirty && !options.force) {
      return false;
    }
    this.tabs.splice(index, 1);
    if (this.activeTabId === tabId) {
      const fallback = this.tabs[Math.min(index, this.tabs.length - 1)] ?? null;
      this.activeTabId = fallback ? fallback.id : null;
    }
    return true;
  }

  private isFileOwnedByOtherTab(normalizedPath: string, excludeTabId: string | null): boolean {
    return this.tabs.some((tab) => {
      if (tab.id === excludeTabId) {
        return false;
      }
      if (normalizePathKey(tab.path) === normalizedPath) {
        return true;
      }
      return tab.mirrorPath !== null && normalizePathKey(tab.mirrorPath) === normalizedPath;
    });
  }
}
