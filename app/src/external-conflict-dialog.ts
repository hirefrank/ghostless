import type { ExternalConflictInfo } from "./ipc.ts";
import { createUiButton, createUiDialog, type UiDialogHandle } from "./ui/index.ts";

export interface ExternalConflictDialogCallbacks {
  readonly onKeepMine: (conflict: ExternalConflictInfo) => void | Promise<void>;
  readonly onReloadFromDisk: (conflict: ExternalConflictInfo) => void | Promise<void>;
  readonly onCompare: (
    conflict: ExternalConflictInfo,
  ) => void | Promise<{ localContent: string; diskContent: string } | void>;
  readonly onDismiss?: () => void;
}

export interface ExternalConflictDialogHandle {
  readonly dialog: UiDialogHandle;
  show(conflict: ExternalConflictInfo): void;
  close(): void;
  isOpen(): boolean;
  getConflict(): ExternalConflictInfo | null;
  isCompareVisible(): boolean;
  destroy(): void;
}

function shortHash(sha256: string): string {
  return sha256 ? sha256.slice(0, 12) : "missing";
}

/**
 * External-change conflict dialog built on UI SDK `Dialog` (`app/src/ui/dialog.ts`).
 *
 * Offers **Keep Mine**, **Reload from Disk**, and **Compare** (`docs/EDITOR.md`,
 * `editor/src/ui/external_conflict.rs`), routing every dismissal path through
 * `onDismiss` so focus always returns to the active document surface.
 */
export function createExternalConflictDialog(
  parent: HTMLElement,
  callbacks: ExternalConflictDialogCallbacks,
): ExternalConflictDialogHandle {
  let activeConflict: ExternalConflictInfo | null = null;
  let compareVisible = false;
  let busy = false;

  const dialog = createUiDialog({
    title: "External file change",
    className: "gl-conflict-dialog",
    contentTestId: "external-conflict-dialog",
    onOpenChange: (open) => {
      if (!open) {
        compareVisible = false;
        compareGrid.hidden = true;
        callbacks.onDismiss?.();
      }
    },
  });

  const meta = document.createElement("div");
  meta.className = "gl-conflict-meta";
  meta.dataset["testid"] = "conflict-meta";

  const compareGrid = document.createElement("div");
  compareGrid.className = "gl-conflict-compare";
  compareGrid.dataset["testid"] = "conflict-compare-pane";
  compareGrid.hidden = true;

  const localCol = document.createElement("section");
  localCol.className = "gl-conflict-column";
  const localHeading = document.createElement("h3");
  localHeading.textContent = "Your Unsaved Edits";
  const localPre = document.createElement("pre");
  localPre.dataset["testid"] = "conflict-local-content";
  localCol.appendChild(localHeading);
  localCol.appendChild(localPre);

  const diskCol = document.createElement("section");
  diskCol.className = "gl-conflict-column";
  const diskHeading = document.createElement("h3");
  diskHeading.textContent = "Disk Version";
  const diskPre = document.createElement("pre");
  diskPre.dataset["testid"] = "conflict-disk-content";
  diskCol.appendChild(diskHeading);
  diskCol.appendChild(diskPre);

  compareGrid.appendChild(localCol);
  compareGrid.appendChild(diskCol);

  dialog.body.appendChild(meta);
  dialog.body.appendChild(compareGrid);

  const setBusy = (next: boolean) => {
    busy = next;
    keepMineBtn.setDisabled(next);
    reloadDiskBtn.setDisabled(next);
    compareBtn.setDisabled(next);
  };

  const keepMineBtn = createUiButton({
    label: "Keep Mine",
    ariaLabel: "Keep my unsaved edits",
    className: "gl-dialog-btn gl-dialog-btn-primary",
    onAction: async () => {
      if (!activeConflict || busy) {
        return;
      }
      const conflict = activeConflict;
      setBusy(true);
      try {
        await callbacks.onKeepMine(conflict);
      } finally {
        setBusy(false);
      }
    },
  });
  keepMineBtn.button.dataset["testid"] = "conflict-keep-mine";

  const reloadDiskBtn = createUiButton({
    label: "Reload from Disk",
    ariaLabel: "Reload external version from disk",
    className: "gl-dialog-btn",
    onAction: async () => {
      if (!activeConflict || busy) {
        return;
      }
      const conflict = activeConflict;
      setBusy(true);
      try {
        await callbacks.onReloadFromDisk(conflict);
      } finally {
        setBusy(false);
      }
    },
  });
  reloadDiskBtn.button.dataset["testid"] = "conflict-reload-disk";

  const compareBtn = createUiButton({
    label: "Compare",
    ariaLabel: "Compare your edits with the disk version",
    className: "gl-dialog-btn",
    onAction: async () => {
      if (!activeConflict || busy) {
        return;
      }
      const conflict = activeConflict;
      setBusy(true);
      try {
        const sides = await callbacks.onCompare(conflict);
        const localText = sides?.localContent ?? conflict.localContent;
        const diskText = sides?.diskContent ?? conflict.diskContent;
        localPre.textContent = localText;
        diskPre.textContent = diskText;
        compareVisible = !compareVisible;
        compareGrid.hidden = !compareVisible;
        compareBtn.setActive(compareVisible);
      } finally {
        setBusy(false);
      }
    },
  });
  compareBtn.button.dataset["testid"] = "conflict-compare";

  dialog.footer.appendChild(compareBtn.element);
  dialog.footer.appendChild(reloadDiskBtn.element);
  dialog.footer.appendChild(keepMineBtn.element);

  parent.appendChild(dialog.element);

  return {
    dialog,
    show(conflict: ExternalConflictInfo) {
      activeConflict = conflict;
      compareVisible = false;
      compareGrid.hidden = true;
      compareBtn.setActive(false);
      dialog.setTitle(`External change: ${conflict.title}`);
      dialog.setDescription(
        `${conflict.title} was modified on disk while you have unsaved changes.`,
      );
      meta.textContent = `${conflict.path} · expected ${shortHash(conflict.expectedSha256)} · disk ${shortHash(conflict.diskSha256)}`;
      localPre.textContent = conflict.localContent;
      diskPre.textContent = conflict.diskContent;
      dialog.open();
    },
    close() {
      activeConflict = null;
      compareVisible = false;
      compareGrid.hidden = true;
      compareBtn.setActive(false);
      dialog.close();
    },
    isOpen() {
      return dialog.isOpen();
    },
    getConflict() {
      return activeConflict;
    },
    isCompareVisible() {
      return compareVisible;
    },
    destroy() {
      activeConflict = null;
      dialog.destroy();
    },
  };
}
