import type { FontChoice, MeasurePreset, ThemeMode, UiPrefs } from "./prefs.ts";
import { createUiDialog, createUiSegmentedControl } from "./ui/index.ts";

export interface ViewSettingsHandlers {
  readonly onThemeChange: (theme: ThemeMode) => void;
  readonly onFontChange: (font: FontChoice) => void;
  readonly onFontSizeAdjust: (delta: number) => void;
  readonly onFontSizeReset: () => void;
  readonly onMeasureChange: (measure: MeasurePreset) => void;
  readonly onAutosaveToggle: (enabled: boolean) => void;
  readonly onSpellcheckToggle: (enabled: boolean) => void;
  readonly onShowAllFilesToggle: (enabled: boolean) => void;
  readonly onDismiss: () => void;
}

export interface ViewSettingsDialogHandle {
  readonly element: HTMLElement;
  open(prefs: UiPrefs): void;
  update(prefs: UiPrefs): void;
  close(options?: { suppressDismiss?: boolean }): void;
  isOpen(): boolean;
  destroy(): void;
}

/**
 * View Settings modal mirroring `editor/src/ui/toolbar.rs::view_settings`
 * (Theme, Font, Font size, Column width, Auto-save files, Spellcheck, Show all files).
 */
export function createViewSettingsDialog(
  parent: HTMLElement,
  handlers: ViewSettingsHandlers,
): ViewSettingsDialogHandle {
  let suppressNextDismiss = false;

  const dialog = createUiDialog({
    title: "View Settings",
    description: "Appearance and writing preferences saved to ~/.ghostless/editor-state.json.",
    className: "gl-view-settings-dialog",
    contentTestId: "view-settings-dialog",
    onOpenChange: (open) => {
      if (!open) {
        const suppress = suppressNextDismiss;
        suppressNextDismiss = false;
        if (!suppress) {
          handlers.onDismiss();
        }
      }
    },
  });

  // Theme segmented control
  const themeSection = document.createElement("div");
  themeSection.className = "gl-view-settings-section";
  const themeLabel = document.createElement("span");
  themeLabel.className = "gl-view-settings-label";
  themeLabel.textContent = "Theme";
  const themeControl = createUiSegmentedControl<ThemeMode>({
    ariaLabel: "Theme",
    defaultValue: "system",
    options: [
      { value: "system", label: "System", testId: "pref-theme-system" },
      { value: "light", label: "Light", testId: "pref-theme-light" },
      { value: "dark", label: "Dark", testId: "pref-theme-dark" },
      { value: "paper", label: "Paper", testId: "pref-theme-paper" },
    ],
    onChange: (theme) => handlers.onThemeChange(theme),
  });
  themeSection.appendChild(themeLabel);
  themeSection.appendChild(themeControl.element);

  // Font family segmented control
  const fontSection = document.createElement("div");
  fontSection.className = "gl-view-settings-section";
  const fontLabel = document.createElement("span");
  fontLabel.className = "gl-view-settings-label";
  fontLabel.textContent = "Font";
  const fontControl = createUiSegmentedControl<FontChoice>({
    ariaLabel: "Font family",
    defaultValue: "sans",
    options: [
      { value: "sans", label: "Sans", testId: "pref-font-sans" },
      { value: "serif", label: "Serif", testId: "pref-font-serif" },
      { value: "mono", label: "Mono", testId: "pref-font-mono" },
    ],
    onChange: (font) => handlers.onFontChange(font),
  });
  fontSection.appendChild(fontLabel);
  fontSection.appendChild(fontControl.element);

  // Font size row
  const sizeSection = document.createElement("div");
  sizeSection.className = "gl-view-settings-section";
  const sizeLabel = document.createElement("span");
  sizeLabel.className = "gl-view-settings-label";
  sizeLabel.textContent = "Font size";
  const sizeRow = document.createElement("div");
  sizeRow.className = "gl-view-settings-size-row";

  const sizeDownBtn = document.createElement("button");
  sizeDownBtn.type = "button";
  sizeDownBtn.className = "gl-dialog-btn";
  sizeDownBtn.dataset["testid"] = "pref-font-size-down";
  sizeDownBtn.setAttribute("aria-label", "Decrease font size");
  sizeDownBtn.textContent = "−";
  const onSizeDown = () => handlers.onFontSizeAdjust(-1);
  sizeDownBtn.addEventListener("click", onSizeDown);

  const sizeValue = document.createElement("span");
  sizeValue.className = "gl-view-settings-size-value";
  sizeValue.dataset["testid"] = "pref-font-size-value";
  sizeValue.textContent = "16.5 px";

  const sizeUpBtn = document.createElement("button");
  sizeUpBtn.type = "button";
  sizeUpBtn.className = "gl-dialog-btn";
  sizeUpBtn.dataset["testid"] = "pref-font-size-up";
  sizeUpBtn.setAttribute("aria-label", "Increase font size");
  sizeUpBtn.textContent = "+";
  const onSizeUp = () => handlers.onFontSizeAdjust(1);
  sizeUpBtn.addEventListener("click", onSizeUp);

  const sizeResetBtn = document.createElement("button");
  sizeResetBtn.type = "button";
  sizeResetBtn.className = "gl-dialog-btn";
  sizeResetBtn.dataset["testid"] = "pref-font-size-reset";
  sizeResetBtn.textContent = "Reset";
  const onSizeReset = () => handlers.onFontSizeReset();
  sizeResetBtn.addEventListener("click", onSizeReset);

  sizeRow.appendChild(sizeDownBtn);
  sizeRow.appendChild(sizeValue);
  sizeRow.appendChild(sizeUpBtn);
  sizeRow.appendChild(sizeResetBtn);
  sizeSection.appendChild(sizeLabel);
  sizeSection.appendChild(sizeRow);

  // Column width (measure) segmented control
  const measureSection = document.createElement("div");
  measureSection.className = "gl-view-settings-section";
  const measureLabel = document.createElement("span");
  measureLabel.className = "gl-view-settings-label";
  measureLabel.textContent = "Column width";
  const measureControl = createUiSegmentedControl<MeasurePreset>({
    ariaLabel: "Column width",
    defaultValue: "medium",
    options: [
      { value: "narrow", label: "Narrow", testId: "pref-measure-narrow" },
      { value: "medium", label: "Medium", testId: "pref-measure-medium" },
      { value: "wide", label: "Wide", testId: "pref-measure-wide" },
      { value: "full", label: "Full", testId: "pref-measure-full" },
    ],
    onChange: (measure) => handlers.onMeasureChange(measure),
  });
  measureSection.appendChild(measureLabel);
  measureSection.appendChild(measureControl.element);

  // Boolean preference toggles
  const togglesSection = document.createElement("div");
  togglesSection.className = "gl-view-settings-toggles";

  const makeToggle = (
    labelText: string,
    testId: string,
    onChange: (checked: boolean) => void,
  ) => {
    const label = document.createElement("label");
    label.className = "gl-view-settings-toggle";
    const input = document.createElement("input");
    input.type = "checkbox";
    input.dataset["testid"] = testId;
    const listener = () => onChange(input.checked);
    input.addEventListener("change", listener);
    const span = document.createElement("span");
    span.textContent = labelText;
    label.appendChild(input);
    label.appendChild(span);
    return { label, input, cleanup: () => input.removeEventListener("change", listener) };
  };

  const autosaveToggle = makeToggle(
    "Auto-save files",
    "pref-autosave-toggle",
    handlers.onAutosaveToggle,
  );
  const spellcheckToggle = makeToggle(
    "Spellcheck",
    "pref-spellcheck-toggle",
    handlers.onSpellcheckToggle,
  );
  const showAllToggle = makeToggle(
    "Show all files",
    "pref-show-all-files-toggle",
    handlers.onShowAllFilesToggle,
  );

  togglesSection.appendChild(autosaveToggle.label);
  togglesSection.appendChild(spellcheckToggle.label);
  togglesSection.appendChild(showAllToggle.label);

  dialog.body.appendChild(themeSection);
  dialog.body.appendChild(fontSection);
  dialog.body.appendChild(sizeSection);
  dialog.body.appendChild(measureSection);
  dialog.body.appendChild(togglesSection);

  const doneBtn = document.createElement("button");
  doneBtn.type = "button";
  doneBtn.className = "gl-dialog-btn gl-dialog-btn-primary";
  doneBtn.dataset["testid"] = "view-settings-done";
  doneBtn.textContent = "Done";
  const onDone = () => dialog.close();
  doneBtn.addEventListener("click", onDone);
  dialog.footer.appendChild(doneBtn);

  parent.appendChild(dialog.element);

  const sync = (prefs: UiPrefs) => {
    themeControl.setValue(prefs.theme);
    fontControl.setValue(prefs.font_family);
    sizeValue.textContent = `${prefs.font_size.toFixed(1)} px`;
    measureControl.setValue(prefs.measure);
    autosaveToggle.input.checked = prefs.autosave_workspace_files;
    spellcheckToggle.input.checked = prefs.spellcheck;
    showAllToggle.input.checked = prefs.show_all_files;
  };

  return {
    element: dialog.element,
    open(prefs: UiPrefs) {
      sync(prefs);
      dialog.open();
    },
    update(prefs: UiPrefs) {
      sync(prefs);
    },
    close(closeOpts) {
      if (closeOpts?.suppressDismiss) {
        suppressNextDismiss = true;
      }
      dialog.close();
    },
    isOpen() {
      return dialog.isOpen();
    },
    destroy() {
      sizeDownBtn.removeEventListener("click", onSizeDown);
      sizeUpBtn.removeEventListener("click", onSizeUp);
      sizeResetBtn.removeEventListener("click", onSizeReset);
      doneBtn.removeEventListener("click", onDone);
      autosaveToggle.cleanup();
      spellcheckToggle.cleanup();
      showAllToggle.cleanup();
      themeControl.destroy();
      fontControl.destroy();
      measureControl.destroy();
      dialog.destroy();
    },
  };
}
