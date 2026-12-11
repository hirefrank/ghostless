/**
 * Frontend model and CSS-token helpers for `~/.ghostless/editor-state.json`.
 *
 * Keys and enum encodings match `editor/src/prefs.rs` and `crates/studio/src/prefs.rs`
 * verbatim (`snake_case` fields, `lowercase` enum variants) so the Rune editor
 * and the Tauri Studio share one compatible state file.
 */

export type ThemeMode = "system" | "light" | "dark" | "paper";
export type FontChoice = "sans" | "serif" | "mono";
export type MeasurePreset = "narrow" | "medium" | "wide" | "full";

export const DEFAULT_FONT_SIZE = 16.5;
export const MIN_FONT_SIZE = 13;
export const MAX_FONT_SIZE = 24;
export const DEFAULT_SIDEBAR_WIDTH = 250;
export const DEFAULT_INSPECTOR_WIDTH = 310;

export const THEME_MODES: readonly ThemeMode[] = ["system", "light", "dark", "paper"];
export const FONT_CHOICES: readonly FontChoice[] = ["sans", "serif", "mono"];
export const MEASURE_PRESETS: readonly MeasurePreset[] = [
  "narrow",
  "medium",
  "wide",
  "full",
];

export interface UiPrefs {
  readonly sidebar_open: boolean;
  readonly sidebar_width: number;
  readonly inspector_open: boolean;
  readonly inspector_width: number;
  readonly autosave_workspace_files: boolean;
  readonly theme: ThemeMode;
  readonly font_family: FontChoice;
  readonly font_size: number;
  readonly measure: MeasurePreset;
  readonly show_all_files: boolean;
  readonly voice_lens: boolean;
  readonly spellcheck: boolean;
}

export type UiPrefsPatch = Partial<UiPrefs>;

export interface SessionLink {
  readonly workspace_file: string;
  readonly last_synced_sha256: string;
}

export interface EditorStateStore {
  readonly recent_workspaces: readonly string[];
  readonly last_workspace: string | null;
  readonly last_open_files: Readonly<Record<string, readonly string[]>>;
  readonly session_links: Readonly<Record<string, SessionLink>>;
  readonly ui: UiPrefs;
}

export const DEFAULT_UI_PREFS: UiPrefs = {
  sidebar_open: true,
  sidebar_width: DEFAULT_SIDEBAR_WIDTH,
  inspector_open: false,
  inspector_width: DEFAULT_INSPECTOR_WIDTH,
  autosave_workspace_files: true,
  theme: "system",
  font_family: "sans",
  font_size: DEFAULT_FONT_SIZE,
  measure: "medium",
  show_all_files: false,
  voice_lens: false,
  spellcheck: false,
};

export function clampFontSize(size: number): number {
  if (!Number.isFinite(size)) {
    return DEFAULT_FONT_SIZE;
  }
  const clamped = Math.max(MIN_FONT_SIZE, Math.min(MAX_FONT_SIZE, size));
  return Math.round(clamped * 10) / 10;
}

export function measureMaxWidthPx(preset: MeasurePreset): number | null {
  switch (preset) {
    case "narrow":
      return 620;
    case "medium":
      return 720;
    case "wide":
      return 860;
    case "full":
      return null;
  }
}

export function isThemeMode(value: unknown): value is ThemeMode {
  return typeof value === "string" && (THEME_MODES as readonly string[]).includes(value);
}

export function isFontChoice(value: unknown): value is FontChoice {
  return typeof value === "string" && (FONT_CHOICES as readonly string[]).includes(value);
}

export function isMeasurePreset(value: unknown): value is MeasurePreset {
  return (
    typeof value === "string" && (MEASURE_PRESETS as readonly string[]).includes(value)
  );
}

export function sanitizeUiPrefs(raw: Partial<UiPrefs> | null | undefined): UiPrefs {
  const input = raw ?? {};
  const sidebarWidth =
    typeof input.sidebar_width === "number" &&
    Number.isFinite(input.sidebar_width) &&
    input.sidebar_width > 0
      ? input.sidebar_width
      : DEFAULT_SIDEBAR_WIDTH;
  const inspectorWidth =
    typeof input.inspector_width === "number" &&
    Number.isFinite(input.inspector_width) &&
    input.inspector_width > 0
      ? input.inspector_width
      : DEFAULT_INSPECTOR_WIDTH;

  return {
    sidebar_open:
      typeof input.sidebar_open === "boolean"
        ? input.sidebar_open
        : DEFAULT_UI_PREFS.sidebar_open,
    sidebar_width: sidebarWidth,
    inspector_open:
      typeof input.inspector_open === "boolean"
        ? input.inspector_open
        : DEFAULT_UI_PREFS.inspector_open,
    inspector_width: inspectorWidth,
    autosave_workspace_files:
      typeof input.autosave_workspace_files === "boolean"
        ? input.autosave_workspace_files
        : DEFAULT_UI_PREFS.autosave_workspace_files,
    theme: isThemeMode(input.theme) ? input.theme : DEFAULT_UI_PREFS.theme,
    font_family: isFontChoice(input.font_family)
      ? input.font_family
      : DEFAULT_UI_PREFS.font_family,
    font_size:
      typeof input.font_size === "number"
        ? clampFontSize(input.font_size)
        : DEFAULT_UI_PREFS.font_size,
    measure: isMeasurePreset(input.measure) ? input.measure : DEFAULT_UI_PREFS.measure,
    show_all_files:
      typeof input.show_all_files === "boolean"
        ? input.show_all_files
        : DEFAULT_UI_PREFS.show_all_files,
    voice_lens:
      typeof input.voice_lens === "boolean"
        ? input.voice_lens
        : DEFAULT_UI_PREFS.voice_lens,
    spellcheck:
      typeof input.spellcheck === "boolean"
        ? input.spellcheck
        : DEFAULT_UI_PREFS.spellcheck,
  };
}

export function isValidEditorStateStore(value: unknown): value is EditorStateStore {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return (
    Array.isArray(record["recent_workspaces"]) &&
    typeof record["ui"] === "object" &&
    record["ui"] !== null
  );
}

/**
 * Apply theme, font family, font size, and column measure as CSS tokens and
 * `data-*` attributes on the app shell (and optionally `document.documentElement`).
 */
export function applyAppearanceTokens(
  shell: HTMLElement,
  prefs: Pick<UiPrefs, "theme" | "font_family" | "font_size" | "measure">,
  docRoot?: HTMLElement | null,
): void {
  const fontSize = clampFontSize(prefs.font_size);
  const measurePx = measureMaxWidthPx(prefs.measure);
  const measureValue = measurePx === null ? "none" : `${measurePx}px`;

  const targets = docRoot && docRoot !== shell ? [shell, docRoot] : [shell];
  for (const target of targets) {
    target.dataset["theme"] = prefs.theme;
    target.dataset["font"] = prefs.font_family;
    target.dataset["measure"] = prefs.measure;
    target.style.setProperty("--gl-font-size-editor", `${fontSize}px`);
    target.style.setProperty("--gl-editor-measure", measureValue);
  }
}

export function clearDocumentAppearanceTokens(docRoot: HTMLElement | null | undefined): void {
  if (!docRoot) {
    return;
  }
  delete docRoot.dataset["theme"];
  delete docRoot.dataset["font"];
  delete docRoot.dataset["measure"];
  docRoot.style.removeProperty("--gl-font-size-editor");
  docRoot.style.removeProperty("--gl-editor-measure");
}
