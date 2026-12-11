import { describe, expect, it } from "vitest";
import { TabManager, verifyTabInvariants } from "../tabs-state.ts";

describe("TabManager ownership and lifecycle invariants", () => {
  it("enforces one open tab per (voiceProject, sessionId) pair and focuses existing tab", () => {
    const manager = new TabManager();

    const first = manager.openSessionTab({
      voiceProject: "/writing/voice/",
      sessionId: "2026-12-09-a",
      title: "draft.md",
      afterPath: "/writing/voice/sessions/2026-12-09-a/after.md",
      content: "First version",
      sha256: "sha1",
      readOnly: false,
      mirrorPath: "/writing/drafts/draft.md",
    });
    expect(first.action).toBe("opened");
    expect(first.tab.mirrorPath).toBe("/writing/drafts/draft.md");
    expect(first.tab.sessionLocalOnly).toBe(false);

    // Open another tab to move focus away.
    const other = manager.openFileTab({
      path: "/writing/drafts/notes.md",
      title: "notes.md",
      readOnly: false,
      content: "Notes",
      sha256: "sha2",
    });
    expect(manager.getActiveTabId()).toBe(other.tab.id);

    // Reopening the same (voiceProject, sessionId) focuses the existing tab rather than duplicating.
    const again = manager.openSessionTab({
      voiceProject: "/writing/voice",
      sessionId: "2026-12-09-a",
      title: "draft.md",
      afterPath: "/writing/voice/sessions/2026-12-09-a/after.md",
      content: "First version",
      sha256: "sha1",
      readOnly: false,
      mirrorPath: "/writing/drafts/draft.md",
    });
    expect(again.action).toBe("focused");
    expect(again.tab.id).toBe(first.tab.id);
    expect(manager.getActiveTabId()).toBe(first.tab.id);
    expect(manager.list()).toHaveLength(2);
    expect(verifyTabInvariants(manager.list())).toEqual([]);
  });

  it("enforces single writable mirrorPath ownership: linked file open in another tab stays session-local", () => {
    const manager = new TabManager();

    // Workspace file is already open in a tab.
    const fileTab = manager.openFileTab({
      path: "/writing/drafts/essay.md",
      title: "essay.md",
      readOnly: false,
      content: "Working draft",
      sha256: "sha-file",
    });
    expect(fileTab.action).toBe("opened");

    // Opening a session linked to that already-open file MUST keep mirrorPath = null (session-local copy).
    const sessionTab = manager.openSessionTab({
      voiceProject: "/writing/voice",
      sessionId: "2026-12-09-essay",
      title: "essay.md",
      afterPath: "/writing/voice/sessions/2026-12-09-essay/after.md",
      content: "Session copy",
      sha256: "sha-sess",
      readOnly: false,
      mirrorPath: "/writing/drafts/essay.md",
    });

    expect(sessionTab.action).toBe("opened");
    expect(sessionTab.tab.mirrorPath).toBeNull();
    expect(sessionTab.tab.sessionLocalOnly).toBe(true);
    expect(sessionTab.notice).toContain("session copy");
    expect(verifyTabInvariants(manager.list())).toEqual([]);

    // Claiming mirrorPath while fileTab is still open fails.
    expect(manager.claimMirrorPath(sessionTab.tab.id, "/writing/drafts/essay.md")).toBe(false);
    expect(sessionTab.tab.mirrorPath).toBeNull();

    // Once fileTab closes, sessionTab can claim mirrorPath cleanly.
    expect(manager.closeTab(fileTab.tab.id)).toBe(true);
    expect(manager.claimMirrorPath(sessionTab.tab.id, "/writing/drafts/essay.md")).toBe(true);
    expect(sessionTab.tab.mirrorPath).toBe("/writing/drafts/essay.md");
    expect(sessionTab.tab.sessionLocalOnly).toBe(false);
    expect(verifyTabInvariants(manager.list())).toEqual([]);

    // A second session requesting the same mirrorPath also falls back to session-local.
    const secondSession = manager.openSessionTab({
      voiceProject: "/writing/voice",
      sessionId: "2026-12-09-essay-2",
      title: "essay.md",
      afterPath: "/writing/voice/sessions/2026-12-09-essay-2/after.md",
      content: "Another session copy",
      sha256: "sha-sess-2",
      readOnly: false,
      mirrorPath: "/writing/drafts/essay.md",
    });
    expect(secondSession.tab.mirrorPath).toBeNull();
    expect(secondSession.tab.sessionLocalOnly).toBe(true);
    expect(verifyTabInvariants(manager.list())).toEqual([]);

    // Opening the mirrored workspace file focuses the session tab that owns mirrorPath.
    const focused = manager.openFileTab({
      path: "/writing/drafts/essay.md",
      title: "essay.md",
      readOnly: false,
      content: "Disk text",
      sha256: "sha-file",
    });
    expect(focused.action).toBe("focused");
    expect(focused.tab.id).toBe(sessionTab.tab.id);
    expect(verifyTabInvariants(manager.list())).toEqual([]);
  });

  it("never grants a writable mirrorPath to a read-only finished session", () => {
    const manager = new TabManager();
    const finished = manager.openSessionTab({
      voiceProject: "/writing/voice",
      sessionId: "2026-12-08-done",
      title: "done.md",
      afterPath: "/writing/voice/sessions/2026-12-08-done/after.md",
      content: "Final text",
      sha256: "sha-done",
      readOnly: true,
      mirrorPath: "/writing/drafts/done.md",
    });

    expect(finished.tab.readOnly).toBe(true);
    expect(finished.tab.mirrorPath).toBeNull();
    expect(manager.claimMirrorPath(finished.tab.id, "/writing/drafts/done.md")).toBe(false);
    expect(verifyTabInvariants(manager.list())).toEqual([]);
  });

  it("enforces read-only guard, edit-during-save dirty preservation, and fail-safe close", () => {
    const manager = new TabManager();

    const ro = manager.openFileTab({
      path: "/writing/voice/voice-guide.md",
      title: "voice-guide.md",
      readOnly: true,
      content: "# Guide\n",
      sha256: "sha-ro",
    });
    expect(manager.updateContent(ro.tab.id, "Tampered")).toBe(false);
    expect(ro.tab.content).toBe("# Guide\n");
    expect(ro.tab.dirty).toBe(false);

    const draft = manager.openFileTab({
      path: "/writing/drafts/a.md",
      title: "a.md",
      readOnly: false,
      content: "v1",
      sha256: "sha-v1",
    });
    expect(manager.updateContent(draft.tab.id, "v2")).toBe(true);
    expect(draft.tab.dirty).toBe(true);

    // Dirty tab refuses unforced close.
    expect(manager.closeTab(draft.tab.id)).toBe(false);

    // Failed save keeps dirty flag and records error.
    manager.markSaveFailed(draft.tab.id, "Conflict");
    expect(draft.tab.dirty).toBe(true);
    expect(draft.tab.lastSaveError).toBe("Conflict");

    // Edit-during-save: user edits to v3 while v2 save finishes -> stays dirty!
    manager.updateContent(draft.tab.id, "v3");
    manager.markSaved(draft.tab.id, "v2", "sha-v2");
    expect(draft.tab.dirty).toBe(true);
    expect(draft.tab.diskSha256).toBe("sha-v2");

    // Saving v3 clears dirty and allows normal close.
    manager.markSaved(draft.tab.id, "v3", "sha-v3");
    expect(draft.tab.dirty).toBe(false);
    expect(manager.closeTab(draft.tab.id)).toBe(true);
  });
});
