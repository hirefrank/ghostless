import { describe, expect, it, vi } from "vitest";
import { createIpcClient, IPC_COMMANDS } from "../ipc.ts";

describe("Typed IPC client", () => {
  it("invokes ping and getLaunchOptions with exact Rust command names", async () => {
    const invoker = vi.fn(async (cmd: string) => {
      if (cmd === IPC_COMMANDS.ping) {
        return { version: "0.1.0" };
      }
      return { kind: "default" };
    });
    const client = createIpcClient(invoker);

    const ping = await client.ping();
    expect(ping).toEqual({ version: "0.1.0" });
    expect(invoker).toHaveBeenNthCalledWith(1, "ping");

    const launch = await client.getLaunchOptions();
    expect(launch).toEqual({ kind: "default" });
    expect(invoker).toHaveBeenNthCalledWith(2, "get_launch_options");
  });

  it("builds exact payloads and omits undefined optional fields", async () => {
    const invoker = vi.fn(async () => ({ ok: true }));
    const client = createIpcClient(invoker);

    await client.resolveProject();
    expect(invoker).toHaveBeenLastCalledWith("resolve_project", {});

    await client.resolveProject({ path: "/tmp/writing" });
    expect(invoker).toHaveBeenLastCalledWith("resolve_project", {
      path: "/tmp/writing",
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
});
