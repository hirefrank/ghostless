import { invoke } from "@tauri-apps/api/core";

/**
 * Rust Tauri IPC command names mirroring `crates/cli/src/bridge.rs` (14 core
 * methods) plus startup state (`get_launch_options` from `src-tauri/src/main.rs`).
 *
 * Commands are wired into `src-tauri/` in subsequent Stage 2a milestones; this
 * module establishes the typed frontend contract early.
 */
export const IPC_COMMANDS = {
  getLaunchOptions: "get_launch_options",
  ping: "ping",
  resolveProject: "resolve_project",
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

export type IpcCommandName = (typeof IPC_COMMANDS)[keyof typeof IPC_COMMANDS];

export type IpcInvoker = (
  cmd: string,
  args?: Record<string, unknown>,
) => Promise<unknown>;

export interface LaunchOptionsResult {
  readonly kind: "default" | "folder" | "draft" | "session" | "edit";
  readonly project?: string | null;
  readonly folder?: string | null;
  readonly draft?: string | null;
  readonly session?: string | null;
  readonly linkDraft?: string | null;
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

export interface JudgeTextParams {
  readonly project: string;
  readonly text: string;
  readonly section?: string;
}

export interface JudgeTextResult {
  readonly ok?: boolean;
  readonly score?: number;
  readonly needsBuild?: boolean;
  readonly error?: string;
  readonly stale?: boolean;
  readonly staleSources?: readonly string[];
  readonly availableSections?: readonly string[];
}

export interface ProjectScopedParams {
  readonly project: string;
}

export interface SessionSummary {
  readonly id: string;
  readonly status: string;
  readonly path: string;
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
  readonly final?: string;
  readonly rebuild?: boolean;
  readonly promote?: boolean;
  readonly note?: string;
  readonly checks?: readonly string[];
}

export interface BuildSummaryResult {
  readonly goldPieces: number;
  readonly counts: Record<string, number>;
  readonly bronzeFormatOnly: boolean;
  readonly warnings: readonly string[];
  readonly generatedAt: string;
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
  judgeText(params: JudgeTextParams): Promise<JudgeTextResult>;
  sessionsList(params: ProjectScopedParams): Promise<readonly SessionSummary[]>;
  sessionStart(params: SessionStartParams): Promise<Record<string, unknown>>;
  sessionSnapshot(
    params: SessionSnapshotParams,
  ): Promise<Record<string, unknown>>;
  sessionFinish(params: SessionFinishParams): Promise<Record<string, unknown>>;
  build(params: ProjectScopedParams): Promise<BuildSummaryResult>;
  rulesList(params: ProjectScopedParams): Promise<Record<string, unknown>>;
  rulesDecide(params: RulesDecideParams): Promise<Record<string, unknown>>;
  checksList(params: ProjectScopedParams): Promise<Record<string, unknown>>;
  checksDecide(params: ChecksDecideParams): Promise<unknown>;
  saveNote(params: SaveNoteParams): Promise<SaveNoteResult>;
  promote(params: PromoteParams): Promise<Record<string, unknown>>;
}

export function createIpcClient(invoker: IpcInvoker = invoke): IpcClient {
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
          final: params.final,
          rebuild: params.rebuild,
          promote: params.promote,
          note: params.note,
          checks: params.checks,
        }),
      ) as Promise<Record<string, unknown>>;
    },
    build(params) {
      return invoker(IPC_COMMANDS.build, {
        project: params.project,
      }) as Promise<BuildSummaryResult>;
    },
    rulesList(params) {
      return invoker(IPC_COMMANDS.rulesList, {
        project: params.project,
      }) as Promise<Record<string, unknown>>;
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
      }) as Promise<Record<string, unknown>>;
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
      ) as Promise<Record<string, unknown>>;
    },
  };
}

export const ipc: IpcClient = createIpcClient();
