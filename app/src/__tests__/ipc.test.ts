import { describe, expect, it, vi } from "vitest";
import {
  createIpcClient,
  IPC_COMMANDS,
  isStudioIpcError,
  STUDIO_EVENTS,
  type StudioEvent,
} from "../ipc.ts";

describe("Typed IPC client", () => {
  it("invokes ping and getLaunchOptions with exact Rust command names", async () => {
    const invoker = vi.fn(async (cmd: string) => {
      if (cmd === IPC_COMMANDS.ping) {
        return { version: "0.1.0" };
      }
      return { project: null, target: { kind: "default" } };
    });
    const client = createIpcClient(invoker);

    const ping = await client.ping();
    expect(ping).toEqual({ version: "0.1.0" });
    expect(invoker).toHaveBeenNthCalledWith(1, "ping");

    const launch = await client.getLaunchOptions();
    expect(launch).toEqual({ project: null, target: { kind: "default" } });
    expect(invoker).toHaveBeenNthCalledWith(2, "get_launch_options");
  });

  it("builds exact payloads for workspace, open, save, resolveProject, and judgeText", async () => {
    const invoker = vi.fn(async () => ({ ok: true }));
    const client = createIpcClient(invoker);

    await client.resolveProject();
    expect(invoker).toHaveBeenLastCalledWith("resolve_project", {});

    await client.resolveProject({ path: "/tmp/writing" });
    expect(invoker).toHaveBeenLastCalledWith("resolve_project", {
      path: "/tmp/writing",
    });

    await client.scanWorkspace({ root: "/tmp/writing" });
    expect(invoker).toHaveBeenLastCalledWith("scan_workspace", {
      root: "/tmp/writing",
    });

    await client.scanWorkspace({
      root: "/tmp/writing",
      voiceProject: "/tmp/writing/voice",
      showAllFiles: true,
    });
    expect(invoker).toHaveBeenLastCalledWith("scan_workspace", {
      root: "/tmp/writing",
      voiceProject: "/tmp/writing/voice",
      showAllFiles: true,
    });

    await client.openFile({
      path: "/tmp/writing/drafts/a.md",
      workspaceRoot: "/tmp/writing",
      voiceProject: "/tmp/writing/voice",
    });
    expect(invoker).toHaveBeenLastCalledWith("open_file", {
      path: "/tmp/writing/drafts/a.md",
      workspaceRoot: "/tmp/writing",
      voiceProject: "/tmp/writing/voice",
    });

    await client.saveFile({
      path: "/tmp/writing/drafts/a.md",
      content: "Updated\n",
      expectedSha256: "abc123",
      workspaceRoot: "/tmp/writing",
    });
    expect(invoker).toHaveBeenLastCalledWith("save_file", {
      path: "/tmp/writing/drafts/a.md",
      content: "Updated\n",
      expectedSha256: "abc123",
      workspaceRoot: "/tmp/writing",
    });

    await client.saveFile({
      path: "/tmp/writing/drafts/a.md",
      content: "Force overwrite\n",
      force: true,
    });
    expect(invoker).toHaveBeenLastCalledWith("save_file", {
      path: "/tmp/writing/drafts/a.md",
      content: "Force overwrite\n",
      force: true,
    });

    await client.judgeText({ project: "/tmp/voice", text: "Short draft." });
    expect(invoker).toHaveBeenLastCalledWith("judge_text", {
      project: "/tmp/voice",
      text: "Short draft.",
    });

    await client.judgeText({
      project: "/tmp/voice",
      text: "Short draft.",
      section: "essay",
    });
    expect(invoker).toHaveBeenLastCalledWith("judge_text", {
      project: "/tmp/voice",
      text: "Short draft.",
      section: "essay",
    });
  });

  it("recognizes structured StudioIpcError payloads", () => {
    expect(
      isStudioIpcError({
        code: "conflict",
        message: "File changed",
        expectedSha256: "aaa",
        actualSha256: "bbb",
      }),
    ).toBe(true);
    expect(
      isStudioIpcError({ code: "protectedPath", message: "Read-only" }),
    ).toBe(true);
    expect(isStudioIpcError({ code: "unknown", message: "Nope" })).toBe(false);
    expect(isStudioIpcError(new Error("plain"))).toBe(false);
    expect(isStudioIpcError(null)).toBe(false);
  });

  it("builds payloads for session, build, rules, checks, note, and promote commands", async () => {
    const invoker = vi.fn(async () => ({}));
    const client = createIpcClient(invoker);

    await client.sessionsList({ project: "/v" });
    expect(invoker).toHaveBeenLastCalledWith("sessions_list", { project: "/v" });

    await client.sessionStart({
      project: "/v",
      draft: "/v/drafts/a.md",
      origin: "ai-first",
      sources: ["notes.md"],
    });
    expect(invoker).toHaveBeenLastCalledWith("session_start", {
      project: "/v",
      draft: "/v/drafts/a.md",
      origin: "ai-first",
      sources: ["notes.md"],
    });

    await client.sessionSnapshot({
      project: "/v",
      session: "2026-12-09-a",
      after: "Edited text",
      notes: "Tightened intro",
    });
    expect(invoker).toHaveBeenLastCalledWith("session_snapshot", {
      project: "/v",
      session: "2026-12-09-a",
      after: "Edited text",
      notes: "Tightened intro",
    });

    await client.sessionFinish({
      project: "/v",
      session: "2026-12-09-a",
      rebuild: true,
      promote: false,
      checks: ["Avoid filler?"],
    });
    expect(invoker).toHaveBeenLastCalledWith("session_finish", {
      project: "/v",
      session: "2026-12-09-a",
      rebuild: true,
      promote: false,
      checks: ["Avoid filler?"],
    });

    await client.build({ project: "/v" });
    expect(invoker).toHaveBeenLastCalledWith("build", { project: "/v" });

    await client.rulesList({ project: "/v" });
    expect(invoker).toHaveBeenLastCalledWith("rules_list", { project: "/v" });

    await client.rulesDecide({
      project: "/v",
      action: "confirm",
      ruleId: "cut-delve",
      global: true,
    });
    expect(invoker).toHaveBeenLastCalledWith("rules_decide", {
      project: "/v",
      action: "confirm",
      ruleId: "cut-delve",
      global: true,
    });

    await client.checksList({ project: "/v" });
    expect(invoker).toHaveBeenLastCalledWith("checks_list", { project: "/v" });

    await client.checksDecide({
      project: "/v",
      action: "add",
      target: "closer",
      text: "Cut throat-clearing?",
    });
    expect(invoker).toHaveBeenLastCalledWith("checks_decide", {
      project: "/v",
      action: "add",
      target: "closer",
      text: "Cut throat-clearing?",
    });

    await client.saveNote({
      project: "/v",
      kind: "style",
      text: "Keep paragraphs crisp.",
    });
    expect(invoker).toHaveBeenLastCalledWith("save_note", {
      project: "/v",
      kind: "style",
      text: "Keep paragraphs crisp.",
    });

    await client.promote({ project: "/v", slug: "closer", demote: false });
    expect(invoker).toHaveBeenLastCalledWith("promote", {
      project: "/v",
      slug: "closer",
      demote: false,
    });
  });

  it("builds exact payloads for autosave, recovery, watcher, and conflict commands plus events", async () => {
    const invoker = vi.fn(async () => ({}));
    const handlers = new Map<string, (payload: unknown) => void>();
    const subscribe = vi.fn(
      async (eventName: string, handler: (payload: unknown) => void) => {
        handlers.set(eventName, handler);
        return () => {
          handlers.delete(eventName);
        };
      },
    );
    const client = createIpcClient(invoker, subscribe);

    await client.registerDocument({
      docId: "file:/w/essay.md",
      path: "/w/essay.md",
      title: "essay.md",
      content: "Hello\n",
      sha256: "sha-1",
      readOnly: false,
      workspaceRoot: "/w",
    });
    expect(invoker).toHaveBeenLastCalledWith("register_document", {
      registration: {
        docId: "file:/w/essay.md",
        path: "/w/essay.md",
        title: "essay.md",
        content: "Hello\n",
        sha256: "sha-1",
        readOnly: false,
        workspaceRoot: "/w",
      },
    });

    await client.documentChanged({
      docId: "file:/w/essay.md",
      content: "Edited\n",
    });
    expect(invoker).toHaveBeenLastCalledWith("document_changed", {
      docId: "file:/w/essay.md",
      content: "Edited\n",
    });

    await client.flushAutosave({ reason: "focusLoss" });
    expect(invoker).toHaveBeenLastCalledWith("flush_autosave", {
      reason: "focusLoss",
    });

    await client.setAutosaveEnabled({ enabled: false });
    expect(invoker).toHaveBeenLastCalledWith("set_autosave_enabled", {
      enabled: false,
    });

    await client.checkRecovery({ path: "/w/essay.md", isSession: false });
    expect(invoker).toHaveBeenLastCalledWith("check_recovery", {
      path: "/w/essay.md",
      isSession: false,
    });

    await client.clearRecovery({ path: "/w/essay.md", isSession: true });
    expect(invoker).toHaveBeenLastCalledWith("clear_recovery", {
      path: "/w/essay.md",
      isSession: true,
    });

    await client.startWatching({ workspaceRoot: "/w", voiceProject: "/w/voice" });
    expect(invoker).toHaveBeenLastCalledWith("start_watching", {
      workspaceRoot: "/w",
      voiceProject: "/w/voice",
    });

    await client.resolveExternalConflict({
      docId: "file:/w/essay.md",
      resolution: "keepMine",
    });
    expect(invoker).toHaveBeenLastCalledWith("resolve_external_conflict", {
      docId: "file:/w/essay.md",
      resolution: "keepMine",
    });

    await client.unregisterDocument({ docId: "file:/w/essay.md" });
    expect(invoker).toHaveBeenLastCalledWith("unregister_document", {
      docId: "file:/w/essay.md",
    });

    await client.stopWatching();
    expect(invoker).toHaveBeenLastCalledWith("stop_watching");

    await client.searchWorkspace({
      workspaceRoot: "/w",
      voiceProject: "/w/voice",
      query: "café",
      openBuffers: { "/w/essay.md": "dirty café" },
      requestId: 5,
    });
    expect(invoker).toHaveBeenLastCalledWith("search_workspace", {
      request: {
        workspaceRoot: "/w",
        voiceProject: "/w/voice",
        query: "café",
        openBuffers: { "/w/essay.md": "dirty café" },
        requestId: 5,
      },
    });

    await client.cancelWorkspaceSearch();
    expect(invoker).toHaveBeenLastCalledWith("cancel_workspace_search");

    await client.diffHunks({ before: "Old.\n", after: "New.\n" });
    expect(invoker).toHaveBeenLastCalledWith("diff_hunks", {
      before: "Old.\n",
      after: "New.\n",
    });

    await client.revertHunk({ before: "Old.\n", after: "New.\n", index: 1 });
    expect(invoker).toHaveBeenLastCalledWith("revert_hunk", {
      before: "Old.\n",
      after: "New.\n",
      index: 1,
    });

    await client.loadEditorState();
    expect(invoker).toHaveBeenLastCalledWith("load_editor_state");

    await client.updateUiPrefs({
      theme: "paper",
      font_family: "serif",
      font_size: 18.5,
      measure: "wide",
      spellcheck: true,
    });
    expect(invoker).toHaveBeenLastCalledWith("update_ui_prefs", {
      patch: {
        theme: "paper",
        font_family: "serif",
        font_size: 18.5,
        measure: "wide",
        spellcheck: true,
      },
    });

    await client.recordWorkspace({ path: "/w" });
    expect(invoker).toHaveBeenLastCalledWith("record_workspace", {
      path: "/w",
    });

    await client.openExternal({ url: "https://example.com/docs" });
    expect(invoker).toHaveBeenLastCalledWith("open_external", {
      url: "https://example.com/docs",
    });

    const received: StudioEvent[] = [];
    const unlisten = await client.onStudioEvent((ev) => received.push(ev));
    expect(subscribe).toHaveBeenCalledWith(STUDIO_EVENTS.event, expect.any(Function));
    handlers.get(STUDIO_EVENTS.event)?.({
      kind: "conflictCleared",
      docId: "file:/w/essay.md",
      path: "/w/essay.md",
    });
    expect(received).toHaveLength(1);
    unlisten();
    expect(handlers.has(STUDIO_EVENTS.event)).toBe(false);
  });
});
