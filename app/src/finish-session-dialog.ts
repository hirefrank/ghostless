import { countWords } from "./editor/markdown-editor.ts";
import { createUiButton, createUiDialog, type UiDialogHandle } from "./ui/index.ts";

export interface FinishSessionInput {
  readonly sessionId: string;
  readonly voiceProject: string;
  readonly title: string;
  readonly origin: string;
  readonly section?: string | null;
  readonly beforeContent: string;
  readonly afterContent: string;
  readonly notes?: string;
  readonly placeholders: readonly string[];
  readonly syncStatus?: string;
  readonly hasExternalConflict?: boolean;
}

export interface FinishSessionSubmit {
  readonly sessionId: string;
  readonly voiceProject: string;
  readonly note: string;
  readonly check: string;
  readonly rebuild: boolean;
  readonly promote: boolean;
}

export interface FinishSessionDialogCallbacks {
  readonly onConfirm: (payload: FinishSessionSubmit) => void | Promise<void>;
  readonly onJumpPlaceholder?: () => void;
  readonly onDismiss?: () => void;
}

export interface FinishSessionDialogHandle {
  readonly dialog: UiDialogHandle;
  open(input: FinishSessionInput): void;
  close(): void;
  isOpen(): boolean;
  setError(message: string | null): void;
  setExternalConflict(hasConflict: boolean): void;
  destroy(): void;
}

/**
 * Finish & Learn modal built on UI SDK `Dialog` (`editor/src/ui/finish_modal.rs`,
 * `docs/EDITOR.md`).
 *
 * Keeps user notes and optional yes/no check intact when `session_finish`
 * returns an error so the writer can revise and retry cleanly.
 */
export function createFinishSessionDialog(
  parent: HTMLElement,
  callbacks: FinishSessionDialogCallbacks,
): FinishSessionDialogHandle {
  let current: FinishSessionInput | null = null;
  let busy = false;
  let hasExternalConflict = false;
  let identical = false;
  let aiFirst = false;

  const dialog = createUiDialog({
    title: "Finish Edit Session",
    className: "gl-finish-dialog",
    contentTestId: "finish-session-dialog",
    onOpenChange: (open) => {
      if (!open) {
        callbacks.onDismiss?.();
      }
    },
  });

  const previewEl = document.createElement("div");
  previewEl.className = "gl-finish-caption";
  previewEl.dataset["testid"] = "finish-preview";

  const provenanceEl = document.createElement("div");
  provenanceEl.className = "gl-finish-caption";
  provenanceEl.dataset["testid"] = "finish-provenance";

  const syncStatusEl = document.createElement("div");
  syncStatusEl.className = "gl-finish-caption";
  syncStatusEl.dataset["testid"] = "finish-sync-status";

  const identicalWarnEl = document.createElement("div");
  identicalWarnEl.className = "gl-finish-warning";
  identicalWarnEl.dataset["testid"] = "finish-identical-warning";
  identicalWarnEl.textContent =
    "No edits made yet. Make at least one edit before finishing.";
  identicalWarnEl.hidden = true;

  const placeholderRow = document.createElement("div");
  placeholderRow.className = "gl-finish-placeholder-row";
  placeholderRow.dataset["testid"] = "finish-placeholder-row";
  placeholderRow.hidden = true;

  const placeholderLabel = document.createElement("span");
  placeholderLabel.className = "gl-finish-warning";

  const jumpPlaceholderBtn = createUiButton({
    label: "Jump to placeholder",
    ariaLabel: "Jump to placeholder in draft",
    className: "gl-dialog-btn",
    onAction: () => {
      if (busy) {
        return;
      }
      dialog.close();
      callbacks.onJumpPlaceholder?.();
    },
  });
  jumpPlaceholderBtn.button.dataset["testid"] = "finish-jump-placeholder";

  placeholderRow.appendChild(placeholderLabel);
  placeholderRow.appendChild(jumpPlaceholderBtn.element);

  const notesField = document.createElement("label");
  notesField.className = "gl-finish-field";
  const notesLabel = document.createElement("span");
  notesLabel.className = "gl-inspector-quiet";
  notesLabel.textContent = "Edit notes";
  const notesInput = document.createElement("textarea");
  notesInput.className = "gl-finish-textarea";
  notesInput.rows = 3;
  notesInput.dataset["testid"] = "finish-notes";
  notesField.appendChild(notesLabel);
  notesField.appendChild(notesInput);

  const checkField = document.createElement("label");
  checkField.className = "gl-finish-field";
  const checkLabel = document.createElement("span");
  checkLabel.className = "gl-inspector-quiet";
  checkLabel.textContent = "Optional yes/no check";
  const checkInput = document.createElement("input");
  checkInput.type = "text";
  checkInput.className = "gl-finish-input";
  checkInput.placeholder = 'e.g. The opener does not copy "Level 9:"';
  checkInput.dataset["testid"] = "finish-check";
  const checkHelp = document.createElement("span");
  checkHelp.className = "gl-finish-caption";
  checkHelp.textContent =
    "Quote the phrase you cut or added. The check stays pending until confirmed.";
  checkField.appendChild(checkLabel);
  checkField.appendChild(checkInput);
  checkField.appendChild(checkHelp);

  const conflictWarnEl = document.createElement("div");
  conflictWarnEl.className = "gl-finish-warning";
  conflictWarnEl.dataset["testid"] = "finish-conflict-warning";
  conflictWarnEl.textContent =
    "The draft changed on disk. Close this dialog to review the change.";
  conflictWarnEl.hidden = true;

  const errorEl = document.createElement("div");
  errorEl.className = "gl-rc-error";
  errorEl.dataset["testid"] = "finish-error";
  errorEl.setAttribute("role", "alert");
  errorEl.hidden = true;

  const rebuildRow = document.createElement("label");
  rebuildRow.className = "gl-inspector-switch";
  const rebuildCheckbox = document.createElement("input");
  rebuildCheckbox.type = "checkbox";
  rebuildCheckbox.checked = true;
  rebuildCheckbox.dataset["testid"] = "finish-rebuild";
  const rebuildText = document.createElement("span");
  rebuildText.textContent = "Rebuild voice guide";
  rebuildRow.appendChild(rebuildCheckbox);
  rebuildRow.appendChild(rebuildText);

  const promoteBlock = document.createElement("div");
  promoteBlock.className = "gl-finish-promote-block";
  promoteBlock.dataset["testid"] = "finish-promote-block";
  const promoteRow = document.createElement("label");
  promoteRow.className = "gl-inspector-switch";
  const promoteCheckbox = document.createElement("input");
  promoteCheckbox.type = "checkbox";
  promoteCheckbox.checked = false;
  promoteCheckbox.dataset["testid"] = "finish-promote";
  const promoteText = document.createElement("span");
  promoteText.textContent = "Promote to gold";
  promoteRow.appendChild(promoteCheckbox);
  promoteRow.appendChild(promoteText);

  const promoteHelp = document.createElement("div");
  promoteHelp.className = "gl-finish-caption";
  promoteHelp.textContent =
    "AI-first finals stay in the edited tier unless you promote them.";
  promoteBlock.appendChild(promoteRow);
  promoteBlock.appendChild(promoteHelp);

  dialog.body.appendChild(previewEl);
  dialog.body.appendChild(provenanceEl);
  dialog.body.appendChild(syncStatusEl);
  dialog.body.appendChild(identicalWarnEl);
  dialog.body.appendChild(placeholderRow);
  dialog.body.appendChild(notesField);
  dialog.body.appendChild(checkField);
  dialog.body.appendChild(conflictWarnEl);
  dialog.body.appendChild(errorEl);
  dialog.body.appendChild(rebuildRow);
  dialog.body.appendChild(promoteBlock);

  const updateProvenance = () => {
    if (!current) {
      return;
    }
    const tier = !aiFirst || promoteCheckbox.checked ? "gold" : "edited";
    const sectionPart = current.section ? ` · section: ${current.section}` : "";
    provenanceEl.textContent = `${current.origin} · tier: ${tier}${sectionPart}`;
  };

  const syncControls = () => {
    const canConfirm = current !== null && !busy && !identical && !hasExternalConflict;
    confirmBtn.setDisabled(!canConfirm);
    confirmBtn.setLabel(busy ? "Finishing…" : "Finish & Learn");
    cancelBtn.setDisabled(busy);
    jumpPlaceholderBtn.setDisabled(busy);
    notesInput.disabled = busy;
    checkInput.disabled = busy;
    rebuildCheckbox.disabled = busy;
    promoteCheckbox.disabled = busy;
    conflictWarnEl.hidden = !hasExternalConflict;
    dialog.setDismissible(!busy);
  };

  promoteCheckbox.addEventListener("change", () => {
    updateProvenance();
  });

  const cancelBtn = createUiButton({
    label: "Cancel",
    ariaLabel: "Cancel finishing session",
    className: "gl-dialog-btn",
    onAction: () => {
      if (!busy) {
        dialog.close();
      }
    },
  });
  cancelBtn.button.dataset["testid"] = "finish-cancel";

  const confirmBtn = createUiButton({
    label: "Finish & Learn",
    ariaLabel: "Finish and learn from this edit session",
    className: "gl-dialog-btn gl-dialog-btn-primary",
    onAction: async () => {
      if (!current || busy || identical || hasExternalConflict) {
        return;
      }
      const target = current;
      busy = true;
      errorEl.hidden = true;
      errorEl.textContent = "";
      syncControls();
      try {
        await callbacks.onConfirm({
          sessionId: target.sessionId,
          voiceProject: target.voiceProject,
          note: notesInput.value.trim(),
          check: checkInput.value.trim(),
          rebuild: rebuildCheckbox.checked,
          promote: aiFirst && promoteCheckbox.checked,
        });
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        errorEl.textContent = message;
        errorEl.hidden = false;
      } finally {
        busy = false;
        syncControls();
      }
    },
  });
  confirmBtn.button.dataset["testid"] = "confirm-finish";

  dialog.footer.appendChild(cancelBtn.element);
  dialog.footer.appendChild(confirmBtn.element);

  parent.appendChild(dialog.element);

  return {
    dialog,
    open(input: FinishSessionInput) {
      current = input;
      busy = false;
      aiFirst = input.origin === "ai-first";
      hasExternalConflict = Boolean(input.hasExternalConflict);
      identical = input.beforeContent.trimEnd() === input.afterContent.trimEnd();

      dialog.setTitle(`Finish Edit Session · ${input.title}`);
      dialog.setDescription(`Session ${input.sessionId}`);

      const wordsBefore = countWords(input.beforeContent);
      const wordsAfter = countWords(input.afterContent);
      const delta = wordsAfter - wordsBefore;
      const deltaText = delta === 0 ? "no net word change" : delta > 0 ? `+${delta} words` : `${delta} words`;
      previewEl.textContent = `${wordsBefore} → ${wordsAfter} words (${deltaText})`;

      syncStatusEl.textContent = input.syncStatus ?? "Session edits saved locally.";
      syncStatusEl.hidden = !syncStatusEl.textContent;

      identicalWarnEl.hidden = !identical;

      if (input.placeholders.length > 0) {
        placeholderLabel.textContent = `⚠ ${input.placeholders.length} placeholder(s) still in draft`;
        placeholderRow.hidden = false;
      } else {
        placeholderRow.hidden = true;
      }

      notesInput.value = input.notes ?? "";
      checkInput.value = "";
      rebuildCheckbox.checked = true;
      promoteCheckbox.checked = false;
      promoteBlock.hidden = !aiFirst;
      errorEl.textContent = "";
      errorEl.hidden = true;

      updateProvenance();
      syncControls();
      dialog.open();
    },
    close() {
      busy = false;
      dialog.setDismissible(true);
      dialog.close();
    },
    isOpen() {
      return dialog.isOpen();
    },
    setError(message: string | null) {
      if (message && message.length > 0) {
        errorEl.textContent = message;
        errorEl.hidden = false;
      } else {
        errorEl.textContent = "";
        errorEl.hidden = true;
      }
    },
    setExternalConflict(hasConflict: boolean) {
      hasExternalConflict = hasConflict;
      syncControls();
    },
    destroy() {
      current = null;
      dialog.destroy();
    },
  };
}
