import { afterEach, describe, expect, it, vi } from "vitest";
import { createFinishSessionDialog } from "../finish-session-dialog.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Finish & Learn modal", () => {
  it("blocks finishing when draft is identical or has an external disk conflict", () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    const onConfirm = vi.fn();
    const dialog = createFinishSessionDialog(root, { onConfirm });

    dialog.open({
      sessionId: "2026-12-09-notes",
      voiceProject: "/writing/voice",
      title: "draft.md",
      origin: "ai-first",
      beforeContent: "Unchanged text.\n",
      afterContent: "Unchanged text.\n",
      placeholders: [],
    });

    expect(
      document.querySelector<HTMLElement>('[data-testid="finish-identical-warning"]')?.hidden,
    ).toBe(false);
    const confirmBtn = document.querySelector<HTMLButtonElement>(
      '[data-testid="confirm-finish"]',
    )!;
    expect(confirmBtn.disabled).toBe(true);
    confirmBtn.click();
    expect(onConfirm).not.toHaveBeenCalled();

    // Edited draft with active external conflict is also blocked until resolved.
    dialog.open({
      sessionId: "2026-12-09-notes",
      voiceProject: "/writing/voice",
      title: "draft.md",
      origin: "writer-first",
      beforeContent: "Before text.\n",
      afterContent: "After edited text.\n",
      placeholders: [],
      hasExternalConflict: true,
    });
    expect(
      document.querySelector<HTMLElement>('[data-testid="finish-conflict-warning"]')?.hidden,
    ).toBe(false);
    expect(
      document.querySelector<HTMLElement>('[data-testid="finish-promote-block"]')?.hidden,
    ).toBe(true);
    expect(document.querySelector('[data-testid="finish-provenance"]')?.textContent).toContain(
      "writer-first · tier: gold",
    );
    expect(confirmBtn.disabled).toBe(true);

    dialog.destroy();
  });

  it("submits notes, optional check, rebuild/promote toggles, jumps to placeholders, and preserves inputs on error retry", async () => {
    const root = document.createElement("div");
    document.body.appendChild(root);

    let failOnce = true;
    const onConfirm = vi.fn(async () => {
      if (failOnce) {
        failOnce = false;
        throw new Error("Quote the span this check is about, in double quotes.");
      }
    });
    const onJumpPlaceholder = vi.fn();
    const onDismiss = vi.fn();

    const dialog = createFinishSessionDialog(root, {
      onConfirm,
      onJumpPlaceholder,
      onDismiss,
    });

    dialog.open({
      sessionId: "2026-12-09-notes",
      voiceProject: "/writing/voice",
      title: "draft.md",
      origin: "ai-first",
      section: "notes",
      beforeContent: "We should delve into this seamless tapestry.\n",
      afterContent: "Here is the direct point. [WRITER: add detail]\n",
      placeholders: ["[WRITER: add detail]"],
    });

    await Promise.resolve();

    // Placeholder warning + Jump button closes modal and calls jump handler.
    expect(
      document.querySelector<HTMLElement>('[data-testid="finish-placeholder-row"]')?.hidden,
    ).toBe(false);
    document
      .querySelector<HTMLButtonElement>('[data-testid="finish-jump-placeholder"]')
      ?.click();
    expect(dialog.isOpen()).toBe(false);
    expect(onJumpPlaceholder).toHaveBeenCalledTimes(1);

    // Reopen without placeholders and test promote toggle + error retry.
    dialog.open({
      sessionId: "2026-12-09-notes",
      voiceProject: "/writing/voice",
      title: "draft.md",
      origin: "ai-first",
      section: "notes",
      beforeContent: "We should delve into this seamless tapestry.\n",
      afterContent: "Here is the direct point.\n",
      placeholders: [],
    });
    await Promise.resolve();

    const provenance = document.querySelector('[data-testid="finish-provenance"]')!;
    expect(provenance.textContent).toContain("ai-first · tier: edited");

    const promoteBox = document.querySelector<HTMLInputElement>('[data-testid="finish-promote"]')!;
    promoteBox.checked = true;
    promoteBox.dispatchEvent(new Event("change"));
    expect(provenance.textContent).toContain("ai-first · tier: gold");

    const notesEl = document.querySelector<HTMLTextAreaElement>('[data-testid="finish-notes"]')!;
    const checkEl = document.querySelector<HTMLInputElement>('[data-testid="finish-check"]')!;
    notesEl.value = "Tightened opener.";
    checkEl.value = "No filler words";

    const confirmBtn = document.querySelector<HTMLButtonElement>(
      '[data-testid="confirm-finish"]',
    )!;
    confirmBtn.click();

    // First attempt fails -> error shown inline, dialog stays open, inputs preserved.
    await vi.waitFor(() => {
      const err = document.querySelector<HTMLElement>('[data-testid="finish-error"]');
      expect(err?.hidden).toBe(false);
      expect(err?.textContent).toContain("Quote the span");
    });
    expect(dialog.isOpen()).toBe(true);
    expect(notesEl.value).toBe("Tightened opener.");
    expect(checkEl.value).toBe("No filler words");

    // Revise check to quote the cut phrase and retry.
    checkEl.value = 'Cut "seamless tapestry" from openings.';
    confirmBtn.click();

    await vi.waitFor(() => {
      expect(onConfirm).toHaveBeenCalledTimes(2);
    });
    expect(onConfirm).toHaveBeenLastCalledWith({
      sessionId: "2026-12-09-notes",
      voiceProject: "/writing/voice",
      note: "Tightened opener.",
      check: 'Cut "seamless tapestry" from openings.',
      rebuild: true,
      promote: true,
    });

    dialog.close();
    expect(onDismiss).toHaveBeenCalled();
    dialog.destroy();
  });
});
