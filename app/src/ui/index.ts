import "@ui-sdk/core/layer.css";
import "@ui-sdk/core/web.css";

export { createUiButton } from "./button.ts";
export type { UiButtonHandle, UiButtonOptions } from "./button.ts";

export {
  createUiCommand,
  fuzzyScore,
  isComposing,
  matchRanges,
  matchSegments,
  rankCommandItems,
  renderHighlightedText,
  scoreCommandItem,
} from "./command.ts";
export type {
  MatchRange,
  MatchSegment,
  UiCommandFilterMode,
  UiCommandHandle,
  UiCommandHighlightMode,
  UiCommandItemSpec,
  UiCommandOptions,
} from "./command.ts";

export { createUiDialog } from "./dialog.ts";
export type { UiDialogHandle, UiDialogOptions } from "./dialog.ts";

export { createUiResizable } from "./resizable.ts";
export type {
  UiResizableHandle,
  UiResizableOptions,
  UiResizablePanelSpec,
} from "./resizable.ts";

export { createUiScrollArea } from "./scroll-area.ts";
export type { UiScrollAreaHandle, UiScrollAreaOptions } from "./scroll-area.ts";

export { createUiSegmentedControl } from "./segmented-control.ts";
export type {
  UiSegmentedControlHandle,
  UiSegmentedControlOption,
  UiSegmentedControlOptions,
} from "./segmented-control.ts";

export { createUiTabs } from "./tabs.ts";
export type { UiTabSpec, UiTabsHandle, UiTabsOptions } from "./tabs.ts";

export { createUiToastRegion } from "./toast.ts";
export type {
  UiToastAction,
  UiToastInput,
  UiToastRegionHandle,
  UiToastRegionOptions,
  UiToastSummary,
  UiToastVariant,
} from "./toast.ts";

export { createUiToolbar } from "./toolbar.ts";
export type {
  UiToolbarButtonItem,
  UiToolbarHandle,
  UiToolbarItem,
  UiToolbarOptions,
  UiToolbarSeparatorItem,
} from "./toolbar.ts";

export { createUiTree } from "./tree.ts";
export type {
  UiTreeHandle,
  UiTreeNode,
  UiTreeOptions,
  UiTreeUpdateOptions,
} from "./tree.ts";
