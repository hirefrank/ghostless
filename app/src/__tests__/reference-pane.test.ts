import { EditorState } from "@codemirror/state";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import {
  buildReferenceChoices,
  selectDefaultReferenceSource,
} from "../editor/reference-pane.ts";
import {
  createIpcClient,
  IPC_COMMANDS,
  STUDIO_EVENTS,
  type StudioEvent,
} from "../ipc.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Reference split pane (UI SDK Resizable + Preview / read-only CodeMirror)", () => {
  // Ported from `editor/src/ui/reference.rs::tests::chooses_session_then_siblings_then_style`.
  it("chooses session original, then questions/skeleton/pre-answers siblings, then STYLE.md, never the active file", () => {
    const dir = "/tmp/ghostless-ref";
    const draft = `${dir}/draft.md`;
    const style = `${dir}/STYLE.md`;
    const questions = `${dir}/questions.md`;
    const skeleton = `${dir}/skeleton.md`;
    const pre = `${dir}/pre-answers.md`;

    const all = [draft, style, questions, skeleton, pre];
    expect(
      selectDefaultReferenceSource({
        isSession: true,
        activePath: draft,
        availablePaths: all,
        stylePath: style,
      }),
    ).toEqual({ kind: "sessionOriginal" });

    expect(
      selectDefaultReferenceSource({
        isSession: false,
        activePath: draft,
        availablePaths: all,
        stylePath: style,
      }),
    ).toEqual({ kind: "file", path: questions });

    expect(
      selectDefaultReferenceSource({
        isSession: false,
        activePath: questions,
        availablePaths: all,
        stylePath: style,
      }),
    ).toEqual({ kind: "file", path: skeleton });

    expect(
      selectDefaultReferenceSource({
        isSession: false,
        activePath: draft,
        availablePaths: [draft, style, pre],
        stylePath: style,
      }),
    ).toEqual({ kind: "file", path: pre });

    expect(
      selectDefaultReferenceSource({
        isSession: false,
        activePath: draft,
        availablePaths: [draft, style],
        stylePath: style,
      }),
    ).toEqual({ kind: "file", path: style });

    expect(
      selectDefaultReferenceSource({
        isSession: false,
        activePath: style,
        availablePaths: [draft, style],
        stylePath: style,
      }),
    ).toBeNull();
  });

  it("builds deduplicated reference choices with session original, siblings, and voice references", () => {
    const choices = buildReferenceChoices({
      isSession: true,
      activePath: "/w/drafts/post.md",
      workspacePaths: [
        "/w/drafts/post.md",
        "/w/drafts/questions.md",
        "/w/voice/STYLE.md",
        "/w/voice/AUDIENCE.md",
      ],
      voiceProject: "/w/voice",
    });

    expect(choices.map((c) => c.label)).toEqual([
      "Original (before.md)",
      "post.md",
      "questions.md",
      "STYLE.md",
      "AUDIENCE.md",
    ]);
  });

  it("opens inside UI SDK Resizable via Cmd/Ctrl+\\, toggles sanitized Preview vs read-only CodeMirror Source, supports Edit in Tab, and refreshes on watcher changes", async () => {
    let styleContent = "# Style Guide\n\nKeep sentences crisp.<script>alert(1)</script>\n";
    const files: Record<string, string> = {
      "/w/drafts/questions.md": "## Questions\n\n1. What is the thesis?\n",
      "/w/voice/STYLE.md": styleContent,
      "/w/voice/sessions/s1/before.md": "Baseline original text.\n",
      "/w/voice/sessions/s1/after.md": "Edited session text.\n",
    };

    const events: { emit?: (ev: StudioEvent) => void } = {};
    const invoker = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === IPC_COMMANDS.resolveProject) {
        return { project: "/w/voice", source: "workspace", name: "My Voice" };
      }
      if (cmd === IPC_COMMANDS.scanWorkspace) {
        return {
          root: "/w",
          voiceProject: "/w/voice",
          defaultExpanded: ["drafts"],
          nodes: [
            {
              name: "drafts",
              relPath: "drafts",
              absPath: "/w/drafts",
              dir: true,
              readOnly: false,
              children: [
                {
                  name: "post.md",
                  relPath: "drafts/post.md",
                  absPath: "/w/drafts/post.md",
                  dir: false,
                  readOnly: false,
                  kind: "writing",
                },
                {
                  name: "questions.md",
                  relPath: "drafts/questions.md",
                  absPath: "/w/drafts/questions.md",
                  dir: false,
                  readOnly: false,
                  kind: "writing",
                },
              ],
            },
            {
              name: "STYLE.md",
              relPath: "voice/STYLE.md",
              absPath: "/w/voice/STYLE.md",
              dir: false,
              readOnly: false,
              kind: "editorialNote",
            },
          ],
        };
      }
      if (cmd === IPC_COMMANDS.sessionsList) {
        return [];
      }
      if (cmd === IPC_COMMANDS.openFile) {
        const path = String(args?.["path"] ?? "");
        const content =
          path === "/w/voice/STYLE.md" ? styleContent : (files[path] ?? "");
        return {
          path,
          name: path.split("/").pop() ?? path,
          content,
          sha256: `sha-${content.length}`,
          readOnly: false,
          kind: "writing",
        };
      }
      return {};
    });

    const host = document.createElement("div");
    document.body.appendChild(host);
    const app = mountApp(host, {
      ipc: createIpcClient(invoker, async (name, handler) => {
        if (name === STUDIO_EVENTS.event) {
          events.emit = handler as (ev: StudioEvent) => void;
        }
        return () => {};
      }),
      initialTabs: [
        {
          id: "file:/w/drafts/post.md",
          title: "post.md",
          path: "/w/drafts/post.md",
          backedByDisk: true,
          content: "Active post draft.\n",
        },
      ],
    });

    await app.loadWorkspace("/w");

    // Starts closed inside UI SDK <ui-resizable>.
    expect(app.isReferenceOpen()).toBe(false);
    expect(app.split.element.tagName.toLowerCase()).toBe("ui-resizable");
    expect(app.split.element.dataset["split"]).toBe("false");

    // Cmd/Ctrl+\ opens Reference Split and picks sibling questions.md automatically.
    app.root.dispatchEvent(
      new KeyboardEvent("keydown", { key: "\\", ctrlKey: true, bubbles: true }),
    );
    await vi.waitFor(() => {
      expect(app.isReferenceOpen()).toBe(true);
      expect(host.querySelector('[data-testid="reference-title"]')?.textContent).toBe(
        "questions.md",
      );
    });
    expect(app.split.element.dataset["split"]).toBe("true");
    expect(host.querySelector('[data-testid="reference-resize-handle"]')).not.toBeNull();

    // Default render mode is sanitized Preview.
    expect(app.getReferenceMode()).toBe("preview");
    const previewPane = host.querySelector<HTMLElement>(
      '[data-testid="reference-preview-pane"]',
    );
    const sourcePane = host.querySelector<HTMLElement>(
      '[data-testid="reference-source-pane"]',
    );
    expect(previewPane?.hidden).toBe(false);
    expect(sourcePane?.hidden).toBe(true);
    expect(previewPane?.querySelector("h2")?.textContent).toBe("Questions");

    // Switch reference picker to STYLE.md -> renders sanitized Preview (strips <script>).
    const picker = host.querySelector<HTMLSelectElement>(
      '[data-testid="reference-picker"]',
    )!;
    picker.value = "file:/w/voice/STYLE.md";
    picker.dispatchEvent(new Event("change", { bubbles: true }));
    await vi.waitFor(() => {
      expect(host.querySelector('[data-testid="reference-title"]')?.textContent).toBe(
        "STYLE.md",
      );
    });
    expect(previewPane?.querySelector("script")).toBeNull();
    expect(previewPane?.textContent).toContain("Keep sentences crisp.");

    // Toggle to Source -> mounts read-only CodeMirror 6 with exact source text.
    host
      .querySelector<HTMLButtonElement>('[data-testid="reference-mode-toggle"]')
      ?.click();
    expect(app.getReferenceMode()).toBe("source");
    expect(previewPane?.hidden).toBe(true);
    expect(sourcePane?.hidden).toBe(false);
    expect(app.reference.sourceEditor.state.facet(EditorState.readOnly)).toBe(true);
    expect(app.reference.sourceEditor.state.doc.toString()).toBe(styleContent);

    // Watcher workspaceChanged event refreshes open file reference automatically.
    styleContent = "# Style Guide\n\nUpdated on disk.\n";
    events.emit?.({
      kind: "workspaceChanged",
      generation: 1,
      treeChanged: true,
      voiceDataChanged: true,
    });
    await vi.waitFor(() => {
      expect(app.reference.sourceEditor.state.doc.toString()).toBe(styleContent);
    });

    // Edit in Tab button opens STYLE.md in a document tab.
    const editInTab = host.querySelector<HTMLButtonElement>(
      '[data-testid="reference-edit-in-tab"]',
    )!;
    expect(editInTab.disabled).toBe(false);
    editInTab.click();
    await vi.waitFor(() => {
      expect(app.getActiveTab()?.path).toBe("/w/voice/STYLE.md");
    });

    // For a session original reference, Edit in Tab is disabled.
    await app.openSession({
      voiceProject: "/w/voice",
      sessionId: "s1",
      afterPath: "/w/voice/sessions/s1/after.md",
      beforePath: "/w/voice/sessions/s1/before.md",
    });
    await app.setReferenceSource({ kind: "sessionOriginal" });
    expect(editInTab.disabled).toBe(true);
    expect(app.reference.sourceEditor.state.doc.toString()).toBe(
      "Baseline original text.\n",
    );

    // Close via × hides Reference Split and restores focus to editor.
    host.querySelector<HTMLButtonElement>('[data-testid="reference-close"]')?.click();
    expect(app.isReferenceOpen()).toBe(false);
    expect(app.split.element.dataset["split"]).toBe("false");

    app.destroy();
  });
});
