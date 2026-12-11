import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { EditorStateStore, UiPrefsPatch } from "./prefs.ts";

export type {
  EditorStateStore,
  FontChoice,
  MeasurePreset,
  SessionLink,
  ThemeMode,
  UiPrefs,
  UiPrefsPatch,
} from "./prefs.ts";

/**
 * Rust Tauri IPC command names mirroring `crates/studio` (workspace/file,
 * autosave/recovery/watcher, and core in-process handlers), `crates/cli/src/bridge.rs`
 * (14 core methods), and startup state (`get_launch_options` from `src-tauri/src/main.rs`).
 */
export const IPC_COMMANDS = {
  getLaunchOptions: "get_launch_options",
  ping: "ping",
  resolveProject: "resolve_project",
  scanWorkspace: "scan_workspace",
  openFile: "open_file",
  saveFile: "save_file",
  registerDocument: "register_document",
  unregisterDocument: "unregister_document",
  documentChanged: "document_changed",
  flushAutosave: "flush_autosave",
  setAutosaveEnabled: "set_autosave_enabled",
  checkRecovery: "check_recovery",
  clearRecovery: "clear_recovery",
  startWatching: "start_watching",
  stopWatching: "stop_watching",
  resolveExternalConflict: "resolve_external_conflict",
  searchWorkspace: "search_workspace",
  cancelWorkspaceSearch: "cancel_workspace_search",
  diffHunks: "diff_hunks",
  revertHunk: "revert_hunk",
  loadEditorState: "load_editor_state",
  updateUiPrefs: "update_ui_prefs",
  recordWorkspace: "record_workspace",
  closeWindow: "close_window",
  openExternal: "open_external",
  judgeText: "judge_text",
  sessionsList: "sessions_list",
  sessionStart: "session_start",
  sessionSnapshot: "session_snapshot",
  sessionFinish: "session_finish",
  build: "build",
  rulesList: "rules_list",
  rulesDecide: "rules_decide",
  checksList: "checks_list",
  checksDecide: "checks_decide",
  saveNote: "save_note",
  promote: "promote",
} as const;

export const STUDIO_EVENTS = {
  event: "studio:event",
  closeBlocked: "studio:close-blocked",
} as const;

export type IpcCommandName = (typeof IPC_COMMANDS)[keyof typeof IPC_COMMANDS];

export type IpcInvoker = (
  cmd: string,
  args?: Record<string, unknown>,
) => Promise<unknown>;

export type LaunchTargetResult =
  | { readonly kind: "default" }
  | { readonly kind: "folder"; readonly folder: string }
  | { readonly kind: "draft"; readonly draft: string; readonly linkDraft: boolean }
  | {
      readonly kind: "session";
      readonly sessionId: string;
      readonly linkDraft?: string | null;
      readonly json: boolean;
    }
  | {
      readonly kind: "edit";
      readonly draft: string;
      readonly section?: string | null;
      readonly origin: string;
      readonly sources: readonly string[];
      readonly json: boolean;
    };

export interface LaunchOptionsResult {
  readonly project: string | null;
  readonly target: LaunchTargetResult;
}

export interface PingResult {
  readonly version: string;
}

export interface ResolveProjectParams {
  readonly path?: string;
}

export interface ResolveProjectResult {
  readonly project: string | null;
  readonly source: string | null;
  readonly name?: string | null;
}

export type FileKind =
  | "writing"
  | "editorialNote"
  | "corpus"
  | "readOnlyImmutable"
  | "other";

export interface WorkspaceTreeNode {
  readonly name: string;
  readonly relPath: string;
  readonly absPath: string;
  readonly dir: boolean;
  readonly kind?: FileKind;
  readonly readOnly: boolean;
  readonly children?: readonly WorkspaceTreeNode[];
}

export interface ScanWorkspaceParams {
  readonly root: string;
  readonly voiceProject?: string;
  readonly showAllFiles?: boolean;
}

export interface WorkspaceTreeResult {
  readonly root: string;
  readonly voiceProject: string | null;
  readonly nodes: readonly WorkspaceTreeNode[];
  readonly defaultExpanded: readonly string[];
}

export interface OpenFileParams {
  readonly path: string;
  readonly workspaceRoot?: string;
  readonly voiceProject?: string;
}

export interface OpenFileResult {
  readonly path: string;
  readonly relPath?: string;
  readonly name: string;
  readonly content: string;
  readonly sha256: string;
  readonly readOnly: boolean;
  readonly kind: FileKind;
}

export interface SaveFileParams {
  readonly path: string;
  readonly content: string;
  readonly expectedSha256?: string;
  readonly workspaceRoot?: string;
  readonly force?: boolean;
}

export interface SaveFileResult {
  readonly path: string;
  readonly sha256: string;
  readonly bytesWritten: number;
}

export type FlushReason = "focusLoss" | "closeRequested" | "tabSwitch" | "manual";

export type ConflictResolution = "keepMine" | "reloadFromDisk" | "compare";

export interface ExternalConflictInfo {
  readonly docId: string;
  readonly path: string;
  readonly title: string;
  readonly localContent: string;
  readonly diskContent: string;
  readonly expectedSha256: string;
  readonly diskSha256: string;
}

export interface DocumentRegistrationParams {
  readonly docId: string;
  readonly path: string;
  readonly title: string;
  readonly content: string;
  readonly sha256: string;
  readonly readOnly?: boolean;
  readonly workspaceRoot?: string;
  readonly voiceProject?: string;
  readonly sessionId?: string;
  readonly notes?: string;
  readonly mirrorPath?: string;
  readonly mirrorExpectedSha256?: string;
}

export interface DocumentChangedParams {
  readonly docId: string;
  readonly content: string;
  readonly notes?: string;
}

export interface DocumentChangeAck {
  readonly docId: string;
  readonly accepted: boolean;
  readonly generation: number;
  readonly dirty: boolean;
  readonly autosaveDelayMs?: number;
  readonly recoveryDelayMs?: number;
}

export interface RecoveryEntry {
  readonly path: string;
  readonly recoveryPath: string;
  readonly isSession: boolean;
  readonly content: string;
  readonly notes?: string;
  readonly sha256: string;
}

export interface CheckRecoveryParams {
  readonly path: string;
  readonly isSession?: boolean;
}

export interface StartWatchingParams {
  readonly workspaceRoot?: string;
  readonly voiceProject?: string;
}

export interface ResolveExternalConflictParams {
  readonly docId: string;
  readonly resolution: ConflictResolution;
}

export interface FolderSearchParams {
  readonly workspaceRoot: string;
  readonly voiceProject?: string;
  readonly showAllFiles?: boolean;
  readonly query: string;
  readonly caseSensitive?: boolean;
  readonly wholeWord?: boolean;
  readonly maxResults?: number;
  readonly openBuffers?: Readonly<Record<string, string | null>>;
  readonly requestId?: number;
}

export interface FolderSearchMatch {
  readonly relPath: string;
  readonly absPath: string;
  readonly lineNo: number;
  readonly byteOffset: number;
  readonly utf16Offset: number;
  readonly utf16End: number;
  readonly byteColumn: number;
  readonly preview: string;
  readonly sourceLine: string;
}

export interface FolderSearchResult {
  readonly requestId: number;
  readonly query: string;
  readonly matches: readonly FolderSearchMatch[];
  readonly cancelled: boolean;
  readonly truncated: boolean;
}

export interface DiffHunksParams {
  readonly before: string;
  readonly after: string;
}

export interface RevertHunkParams {
  readonly before: string;
  readonly after: string;
  readonly index: number;
}

export interface DiffHunkDto {
  readonly index: number;
  readonly beforeStartByte: number;
  readonly beforeEndByte: number;
  readonly afterStartByte: number;
  readonly afterEndByte: number;
  readonly beforeStartUtf16: number;
  readonly beforeEndUtf16: number;
  readonly afterStartUtf16: number;
  readonly afterEndUtf16: number;
  readonly removedPreview: string;
  readonly addedPreview: string;
}

export interface DiffHunksResult {
  readonly hunks: readonly DiffHunkDto[];
  readonly beforeWords: number;
  readonly afterWords: number;
  readonly wordDelta: number;
}

export interface RevertHunkResult {
  readonly reverted: boolean;
  readonly content: string;
  readonly hunks: readonly DiffHunkDto[];
  readonly beforeWords: number;
  readonly afterWords: number;
  readonly wordDelta: number;
}

export interface ConflictResolveResult {
  readonly docId: string;
  readonly resolution: ConflictResolution;
  readonly content: string;
  readonly sha256: string;
  readonly localContent?: string;
  readonly diskContent?: string;
  readonly dirty: boolean;
  readonly saved: boolean;
}

export type StudioEvent =
  | {
      readonly kind: "saved";
      readonly docId: string;
      readonly path: string;
      readonly generation: number;
      readonly sha256: string;
      readonly bytesWritten: number;
      readonly mirrored: boolean;
      readonly warning?: string;
    }
  | {
      readonly kind: "saveFailed";
      readonly docId: string;
      readonly path: string;
      readonly generation: number;
      readonly error: StudioIpcError;
    }
  | {
      readonly kind: "recoveryWritten";
      readonly docId: string;
      readonly path: string;
      readonly recoveryPath: string;
    }
  | {
      readonly kind: "recoveryFailed";
      readonly docId: string;
      readonly path: string;
      readonly message: string;
    }
  | {
      readonly kind: "externalConflict";
      readonly conflict: ExternalConflictInfo;
    }
  | {
      readonly kind: "conflictCleared";
      readonly docId: string;
      readonly path: string;
    }
  | {
      readonly kind: "cleanReload";
      readonly docId: string;
      readonly path: string;
      readonly content: string;
      readonly sha256: string;
      readonly previousContent: string;
    }
  | {
      readonly kind: "workspaceChanged";
      readonly generation: number;
      readonly treeChanged: boolean;
      readonly voiceDataChanged: boolean;
    };

export interface FlushReport {
  readonly reason: FlushReason;
  readonly savedDocIds: readonly string[];
  readonly recoveryDocIds: readonly string[];
  readonly failedDocIds: readonly string[];
  readonly blockedClose: boolean;
  readonly events: readonly StudioEvent[];
}

export type StudioEventSubscriber = (
  eventName: string,
  handler: (payload: unknown) => void,
) => Promise<UnlistenFn>;

export type StudioIpcErrorCode =
  | "project"
  | "notFound"
  | "protectedPath"
  | "outsideWorkspace"
  | "conflict"
  | "invalidInput"
  | "io";

export interface StudioIpcError {
  readonly code: StudioIpcErrorCode;
  readonly message: string;
  readonly expectedSha256?: string;
  readonly actualSha256?: string;
}

const STUDIO_ERROR_CODES: ReadonlySet<string> = new Set([
  "project",
  "notFound",
  "protectedPath",
  "outsideWorkspace",
  "conflict",
  "invalidInput",
  "io",
]);

export function isStudioIpcError(error: unknown): error is StudioIpcError {
  if (typeof error !== "object" || error === null) {
    return false;
  }
  const record = error as Record<string, unknown>;
  return (
    typeof record["code"] === "string" &&
    STUDIO_ERROR_CODES.has(record["code"]) &&
    typeof record["message"] === "string"
  );
}

export interface JudgeTextParams {
  readonly project: string;
  readonly text: string;
  readonly section?: string;
}

export interface JudgeCheckMetric {
  readonly metric: string;
  readonly label: string;
  readonly target: number;
  readonly actual: number;
  readonly low: number;
  readonly high: number;
  readonly status: string;
  readonly penalty: number;
}

export interface BannedHit {
  readonly tell: string;
  readonly count: number;
}

export interface ConfirmedRuleHit {
  readonly id: string;
  readonly word: string;
  readonly scope?: string | null;
  readonly count: number;
}

export interface StructureHit {
  readonly kind: string;
  readonly excerpt: string;
}

export interface CorpusConfidenceInfo {
  readonly level: string;
  readonly trustworthy: boolean;
  readonly pieces: number;
  readonly words: number;
  readonly writtenWords: number;
  readonly sentences: number;
  readonly note?: string | null;
}

export interface LiveCheckResult {
  readonly id: string;
  readonly text?: string | null;
  readonly span: string;
  readonly polarity: string;
  readonly section?: string | null;
  readonly pass: boolean;
}

export interface JudgeTextResult {
  readonly ok?: boolean;
  readonly score?: number;
  readonly failUnder?: number;
  readonly reviewRequired?: boolean;
  readonly assessment?: string;
  readonly section?: string;
  readonly checks?: readonly JudgeCheckMetric[];
  readonly banned?: readonly BannedHit[];
  readonly confirmedRules?: readonly ConfirmedRuleHit[];
  readonly structure?: readonly StructureHit[];
  readonly placeholders?: readonly string[];
  readonly draft?: Readonly<Record<string, unknown>>;
  readonly targets?: Readonly<Record<string, unknown>>;
  readonly confidence?: CorpusConfidenceInfo | null;
  readonly lowConfidence?: boolean;
  readonly needsBuild?: boolean;
  readonly error?: string | null;
  readonly stale?: boolean;
  readonly staleSources?: readonly string[];
  readonly availableSections?: readonly string[];
  readonly confirmedChecks?: readonly LiveCheckResult[];
}

export interface ProjectScopedParams {
  readonly project: string;
}

export interface SessionSummary {
  readonly id: string;
  readonly status: string;
  readonly path: string;
  readonly afterPath?: string;
  readonly beforePath?: string;
  readonly createdAt?: string | null;
  readonly sourceDraftName?: string | null;
  readonly section?: string | null;
  readonly origin?: string | null;
  readonly editRate?: number | null;
  readonly learnedPath?: string | null;
}

export interface SessionStartParams {
  readonly project: string;
  readonly draft: string;
  readonly section?: string;
  readonly origin?: "ai-first" | "writer-first";
  readonly sources?: readonly string[];
}

export interface SessionSnapshotParams {
  readonly project: string;
  readonly session: string;
  readonly after: string;
  readonly notes: string;
}

export interface SessionFinishParams {
  readonly project: string;
  readonly session: string;
  readonly finalPath?: string;
  readonly rebuild?: boolean;
  readonly promote?: boolean;
  readonly note?: string;
  readonly checks?: readonly string[];
}

export interface SessionFinishResult {
  readonly sessionId?: string;
  readonly origin?: string;
  readonly section?: string | null;
  readonly learnedPath?: string | null;
  readonly tier?: string;
  readonly rebuilt?: boolean;
  readonly promotion?: PromoteResult;
  readonly warnings?: readonly string[];
  readonly checks?: readonly CheckRecord[];
  readonly changes?: Readonly<Record<string, unknown>>;
  readonly [key: string]: unknown;
}

export interface BuildSummaryResult {
  readonly goldPieces: number;
  readonly counts: Record<string, number>;
  readonly bronzeFormatOnly: boolean;
  readonly warnings: readonly string[];
  readonly generatedAt: string;
}

export interface RuleExample {
  readonly slug: string;
  readonly receipt: string;
  readonly before_snippet: string;
  readonly after_snippet: string;
}

export interface RuleCounterexample {
  readonly slug: string;
  readonly receipt: string;
  readonly snippet: string;
}

export interface RuleCandidate {
  readonly id: string;
  readonly kind: string;
  readonly word: string;
  readonly support: number;
  readonly minimumSupport: number;
  readonly pieces: readonly string[];
  readonly receipts: readonly string[];
  readonly sections: readonly string[];
  readonly origins: readonly string[];
  readonly examples: readonly RuleExample[];
  readonly counterexamples: readonly RuleCounterexample[];
}

export interface ConfirmedRule extends RuleCandidate {
  readonly scope?: string | null;
  readonly confirmedAt?: string | null;
}

export interface SuppressedRule {
  readonly id: string;
  readonly kind: string;
  readonly word: string;
  readonly status: string;
  readonly at?: string | null;
}

export interface RulesSummaryResult {
  readonly minimumSupport: number;
  readonly confirmed: readonly ConfirmedRule[];
  readonly hypotheses: readonly RuleCandidate[];
  readonly rejected: readonly SuppressedRule[];
  readonly retired: readonly SuppressedRule[];
}

export interface CheckRecord {
  readonly id: string;
  readonly text?: string | null;
  readonly span?: string | null;
  readonly polarity?: string | null;
  readonly pair?: string | null;
  readonly section?: string | null;
  readonly status?: string | null;
  readonly at?: string | null;
}

export interface ChecksSummaryResult {
  readonly confirmed: readonly CheckRecord[];
  readonly pending: readonly CheckRecord[];
  readonly rejected: readonly CheckRecord[];
}

export interface RulesDecideParams {
  readonly project: string;
  readonly action: "confirm" | "reject" | "retire";
  readonly ruleId: string;
  readonly section?: string;
  readonly global?: boolean;
}

export interface ChecksDecideParams {
  readonly project: string;
  readonly action: "confirm" | "reject" | "add";
  readonly target: string;
  readonly section?: string;
  readonly global?: boolean;
  readonly text?: string;
}

export interface SaveNoteParams {
  readonly project: string;
  readonly kind: string;
  readonly text: string;
}

export interface SaveNoteResult {
  readonly path: string;
  readonly created: boolean;
  readonly appended: boolean;
}

export interface PromoteParams {
  readonly project: string;
  readonly slug: string;
  readonly demote?: boolean;
}

export interface PromoteResult {
  readonly slug?: string;
  readonly tier?: string;
  readonly confirmation?: string;
  readonly [key: string]: unknown;
}

function compactRecord(
  entries: Record<string, unknown>,
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(entries)) {
    if (value !== undefined) {
      out[key] = value;
    }
  }
  return out;
}

export interface IpcClient {
  getLaunchOptions(): Promise<LaunchOptionsResult>;
  ping(): Promise<PingResult>;
  resolveProject(params?: ResolveProjectParams): Promise<ResolveProjectResult>;
  scanWorkspace(params: ScanWorkspaceParams): Promise<WorkspaceTreeResult>;
  openFile(params: OpenFileParams): Promise<OpenFileResult>;
  saveFile(params: SaveFileParams): Promise<SaveFileResult>;
  registerDocument(registration: DocumentRegistrationParams): Promise<void>;
  unregisterDocument(params: { readonly docId: string }): Promise<boolean>;
  documentChanged(params: DocumentChangedParams): Promise<DocumentChangeAck>;
  flushAutosave(params?: { readonly reason?: FlushReason }): Promise<FlushReport>;
  setAutosaveEnabled(params: { readonly enabled: boolean }): Promise<boolean>;
  checkRecovery(params: CheckRecoveryParams): Promise<RecoveryEntry | null>;
  clearRecovery(params: CheckRecoveryParams): Promise<boolean>;
  startWatching(params: StartWatchingParams): Promise<number>;
  stopWatching(): Promise<void>;
  resolveExternalConflict(
    params: ResolveExternalConflictParams,
  ): Promise<ConflictResolveResult>;
  searchWorkspace(params: FolderSearchParams): Promise<FolderSearchResult>;
  cancelWorkspaceSearch(): Promise<number>;
  diffHunks(params: DiffHunksParams): Promise<DiffHunksResult>;
  revertHunk(params: RevertHunkParams): Promise<RevertHunkResult>;
  loadEditorState(): Promise<EditorStateStore>;
  updateUiPrefs(patch: UiPrefsPatch): Promise<EditorStateStore>;
  recordWorkspace(params: { readonly path: string }): Promise<EditorStateStore>;
  closeWindow(): Promise<void>;
  openExternal(params: { readonly url: string }): Promise<void>;
  onStudioEvent(handler: (event: StudioEvent) => void): Promise<UnlistenFn>;
  onCloseBlocked(handler: (report: FlushReport) => void): Promise<UnlistenFn>;
  judgeText(params: JudgeTextParams): Promise<JudgeTextResult>;
  sessionsList(params: ProjectScopedParams): Promise<readonly SessionSummary[]>;
  sessionStart(params: SessionStartParams): Promise<Record<string, unknown>>;
  sessionSnapshot(
    params: SessionSnapshotParams,
  ): Promise<Record<string, unknown>>;
  sessionFinish(params: SessionFinishParams): Promise<SessionFinishResult>;
  build(params: ProjectScopedParams): Promise<BuildSummaryResult>;
  rulesList(params: ProjectScopedParams): Promise<RulesSummaryResult>;
  rulesDecide(params: RulesDecideParams): Promise<Record<string, unknown>>;
  checksList(params: ProjectScopedParams): Promise<ChecksSummaryResult>;
  checksDecide(params: ChecksDecideParams): Promise<unknown>;
  saveNote(params: SaveNoteParams): Promise<SaveNoteResult>;
  promote(params: PromoteParams): Promise<PromoteResult>;
}

const defaultEventSubscriber: StudioEventSubscriber = async (eventName, handler) => {
  try {
    return await listen(eventName, (event) => {
      handler(event.payload);
    });
  } catch {
    // Outside a Tauri WebView (e.g. Vite browser preview or headless tests).
    return () => {};
  }
};

export function createIpcClient(
  invoker: IpcInvoker = invoke,
  subscribe: StudioEventSubscriber = defaultEventSubscriber,
): IpcClient {
  return {
    getLaunchOptions() {
      return invoker(IPC_COMMANDS.getLaunchOptions) as Promise<LaunchOptionsResult>;
    },
    ping() {
      return invoker(IPC_COMMANDS.ping) as Promise<PingResult>;
    },
    resolveProject(params = {}) {
      return invoker(
        IPC_COMMANDS.resolveProject,
        compactRecord({ path: params.path }),
      ) as Promise<ResolveProjectResult>;
    },
    scanWorkspace(params) {
      return invoker(
        IPC_COMMANDS.scanWorkspace,
        compactRecord({
          root: params.root,
          voiceProject: params.voiceProject,
          showAllFiles: params.showAllFiles,
        }),
      ) as Promise<WorkspaceTreeResult>;
    },
    openFile(params) {
      return invoker(
        IPC_COMMANDS.openFile,
        compactRecord({
          path: params.path,
          workspaceRoot: params.workspaceRoot,
          voiceProject: params.voiceProject,
        }),
      ) as Promise<OpenFileResult>;
    },
    saveFile(params) {
      return invoker(
        IPC_COMMANDS.saveFile,
        compactRecord({
          path: params.path,
          content: params.content,
          expectedSha256: params.expectedSha256,
          workspaceRoot: params.workspaceRoot,
          force: params.force,
        }),
      ) as Promise<SaveFileResult>;
    },
    registerDocument(registration) {
      return invoker(IPC_COMMANDS.registerDocument, {
        registration: compactRecord({
          docId: registration.docId,
          path: registration.path,
          title: registration.title,
          content: registration.content,
          sha256: registration.sha256,
          readOnly: registration.readOnly,
          workspaceRoot: registration.workspaceRoot,
          voiceProject: registration.voiceProject,
          sessionId: registration.sessionId,
          notes: registration.notes,
          mirrorPath: registration.mirrorPath,
          mirrorExpectedSha256: registration.mirrorExpectedSha256,
        }),
      }) as Promise<void>;
    },
    unregisterDocument(params) {
      return invoker(IPC_COMMANDS.unregisterDocument, {
        docId: params.docId,
      }) as Promise<boolean>;
    },
    documentChanged(params) {
      return invoker(
        IPC_COMMANDS.documentChanged,
        compactRecord({
          docId: params.docId,
          content: params.content,
          notes: params.notes,
        }),
      ) as Promise<DocumentChangeAck>;
    },
    flushAutosave(params = {}) {
      return invoker(
        IPC_COMMANDS.flushAutosave,
        compactRecord({ reason: params.reason }),
      ) as Promise<FlushReport>;
    },
    setAutosaveEnabled(params) {
      return invoker(IPC_COMMANDS.setAutosaveEnabled, {
        enabled: params.enabled,
      }) as Promise<boolean>;
    },
    checkRecovery(params) {
      return invoker(
        IPC_COMMANDS.checkRecovery,
        compactRecord({
          path: params.path,
          isSession: params.isSession,
        }),
      ) as Promise<RecoveryEntry | null>;
    },
    clearRecovery(params) {
      return invoker(
        IPC_COMMANDS.clearRecovery,
        compactRecord({
          path: params.path,
          isSession: params.isSession,
        }),
      ) as Promise<boolean>;
    },
    startWatching(params) {
      return invoker(
        IPC_COMMANDS.startWatching,
        compactRecord({
          workspaceRoot: params.workspaceRoot,
          voiceProject: params.voiceProject,
        }),
      ) as Promise<number>;
    },
    stopWatching() {
      return invoker(IPC_COMMANDS.stopWatching) as Promise<void>;
    },
    resolveExternalConflict(params) {
      return invoker(IPC_COMMANDS.resolveExternalConflict, {
        docId: params.docId,
        resolution: params.resolution,
      }) as Promise<ConflictResolveResult>;
    },
    searchWorkspace(params) {
      return invoker(IPC_COMMANDS.searchWorkspace, {
        request: compactRecord({
          workspaceRoot: params.workspaceRoot,
          voiceProject: params.voiceProject,
          showAllFiles: params.showAllFiles,
          query: params.query,
          caseSensitive: params.caseSensitive,
          wholeWord: params.wholeWord,
          maxResults: params.maxResults,
          openBuffers: params.openBuffers,
          requestId: params.requestId,
        }),
      }) as Promise<FolderSearchResult>;
    },
    cancelWorkspaceSearch() {
      return invoker(IPC_COMMANDS.cancelWorkspaceSearch) as Promise<number>;
    },
    diffHunks(params) {
      return invoker(IPC_COMMANDS.diffHunks, {
        before: params.before,
        after: params.after,
      }) as Promise<DiffHunksResult>;
    },
    revertHunk(params) {
      return invoker(IPC_COMMANDS.revertHunk, {
        before: params.before,
        after: params.after,
        index: params.index,
      }) as Promise<RevertHunkResult>;
    },
    loadEditorState() {
      return invoker(IPC_COMMANDS.loadEditorState) as Promise<EditorStateStore>;
    },
    updateUiPrefs(patch) {
      return invoker(IPC_COMMANDS.updateUiPrefs, {
        patch: compactRecord({
          sidebar_open: patch.sidebar_open,
          sidebar_width: patch.sidebar_width,
          inspector_open: patch.inspector_open,
          inspector_width: patch.inspector_width,
          autosave_workspace_files: patch.autosave_workspace_files,
          theme: patch.theme,
          font_family: patch.font_family,
          font_size: patch.font_size,
          measure: patch.measure,
          show_all_files: patch.show_all_files,
          voice_lens: patch.voice_lens,
          spellcheck: patch.spellcheck,
        }),
      }) as Promise<EditorStateStore>;
    },
    recordWorkspace(params) {
      return invoker(IPC_COMMANDS.recordWorkspace, {
        path: params.path,
      }) as Promise<EditorStateStore>;
    },
    closeWindow() {
      return invoker(IPC_COMMANDS.closeWindow) as Promise<void>;
    },
    openExternal(params) {
      return invoker(IPC_COMMANDS.openExternal, {
        url: params.url,
      }) as Promise<void>;
    },
    onStudioEvent(handler) {
      return subscribe(STUDIO_EVENTS.event, (payload) => {
        handler(payload as StudioEvent);
      });
    },
    onCloseBlocked(handler) {
      return subscribe(STUDIO_EVENTS.closeBlocked, (payload) => {
        handler(payload as FlushReport);
      });
    },
    judgeText(params) {
      return invoker(
        IPC_COMMANDS.judgeText,
        compactRecord({
          project: params.project,
          text: params.text,
          section: params.section,
        }),
      ) as Promise<JudgeTextResult>;
    },
    sessionsList(params) {
      return invoker(IPC_COMMANDS.sessionsList, {
        project: params.project,
      }) as Promise<readonly SessionSummary[]>;
    },
    sessionStart(params) {
      return invoker(
        IPC_COMMANDS.sessionStart,
        compactRecord({
          project: params.project,
          draft: params.draft,
          section: params.section,
          origin: params.origin,
          sources: params.sources,
        }),
      ) as Promise<Record<string, unknown>>;
    },
    sessionSnapshot(params) {
      return invoker(IPC_COMMANDS.sessionSnapshot, {
        project: params.project,
        session: params.session,
        after: params.after,
        notes: params.notes,
      }) as Promise<Record<string, unknown>>;
    },
    sessionFinish(params) {
      return invoker(
        IPC_COMMANDS.sessionFinish,
        compactRecord({
          project: params.project,
          session: params.session,
          finalPath: params.finalPath,
          rebuild: params.rebuild,
          promote: params.promote,
          note: params.note,
          checks: params.checks,
        }),
      ) as Promise<SessionFinishResult>;
    },
    build(params) {
      return invoker(IPC_COMMANDS.build, {
        project: params.project,
      }) as Promise<BuildSummaryResult>;
    },
    rulesList(params) {
      return invoker(IPC_COMMANDS.rulesList, {
        project: params.project,
      }) as Promise<RulesSummaryResult>;
    },
    rulesDecide(params) {
      return invoker(
        IPC_COMMANDS.rulesDecide,
        compactRecord({
          project: params.project,
          action: params.action,
          ruleId: params.ruleId,
          section: params.section,
          global: params.global,
        }),
      ) as Promise<Record<string, unknown>>;
    },
    checksList(params) {
      return invoker(IPC_COMMANDS.checksList, {
        project: params.project,
      }) as Promise<ChecksSummaryResult>;
    },
    checksDecide(params) {
      return invoker(
        IPC_COMMANDS.checksDecide,
        compactRecord({
          project: params.project,
          action: params.action,
          target: params.target,
          section: params.section,
          global: params.global,
          text: params.text,
        }),
      );
    },
    saveNote(params) {
      return invoker(IPC_COMMANDS.saveNote, {
        project: params.project,
        kind: params.kind,
        text: params.text,
      }) as Promise<SaveNoteResult>;
    },
    promote(params) {
      return invoker(
        IPC_COMMANDS.promote,
        compactRecord({
          project: params.project,
          slug: params.slug,
          demote: params.demote,
        }),
      ) as Promise<PromoteResult>;
    },
  };
}

export const ipc: IpcClient = createIpcClient();
