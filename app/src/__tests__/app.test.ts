import { afterEach, describe, expect, it, vi } from "vitest";
import { mountApp } from "../app.ts";
import { createIpcClient } from "../ipc.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Ghostless Studio app frame", () => {
  it("mounts sidebar, tab strip, toolbar, Markdown editor, and status bar", () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const app = mountApp(root);

    expect(root.querySelector('[data-testid="app-shell"]')).not.toBeNull();
    expect(root.querySelector('[data-testid="sidebar"]')).not.toBeNull();
    expect(root.querySelector("ui-toolbar")).not.toBeNull();
    expect(root.querySelector("ui-tabs")).not.toBeNull();
    expect(root.querySelector('[data-testid="editor-pane"] .cm-editor')).not.toBeNull();
    expect(root.querySelector('[data-testid="status-bar"]')).not.toBeNull();

    expect(app.getActiveTabId()).toBe("draft.md");
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "drafts/draft.md · Write",
    );

    app.selectTab("voice-guide.md");
    expect(app.getActiveTabId()).toBe("voice-guide.md");
    expect(app.editor.view.state.readOnly).toBe(true);
    expect(root.querySelector('[data-testid="status-doc"]')?.textContent).toContain(
      "voice/voice-guide.md · Read-only",
    );

    app.setSidebarVisible(false);
    expect(app.isSidebarVisible()).toBe(false);
    expect(root.querySelector<HTMLElement>('[data-testid="sidebar"]')?.hidden).toBe(true);

    app.destroy();
    expect(root.querySelector('[data-testid="app-shell"]')).toBeNull();
  });

  it("pings core via the injected IPC client from the toolbar", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const invoker = vi.fn(async () => ({ version: "0.1.0" }));
    const app = mountApp(root, { ipc: createIpcClient(invoker) });

    const pingBtn = root.querySelector<HTMLButtonElement>('[data-toolbar-item="ping"]');
    expect(pingBtn).not.toBeNull();
    pingBtn?.click();

    await vi.waitFor(() => {
      expect(root.querySelector('[data-testid="status-message"]')?.textContent).toBe(
        "Core v0.1.0",
      );
    });
    expect(invoker).toHaveBeenCalledWith("ping");

    app.destroy();
  });
});
