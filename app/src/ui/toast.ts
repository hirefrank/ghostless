import "@ui-sdk/web/toast";
import {
  createToaster,
  type Toast,
  type ToastContent,
  type ToastType,
  type UiToastRegionElement,
} from "@ui-sdk/web/toast";

export type UiToastVariant = "default" | "info" | "success" | "warning" | "error";

export interface UiToastAction {
  readonly label: string;
  readonly onAction: () => void | Promise<void>;
  readonly dismiss?: boolean;
}

export interface UiToastInput {
  readonly id?: string;
  readonly title: string;
  readonly description?: string;
  readonly variant?: UiToastVariant;
  readonly duration?: number;
  readonly action?: UiToastAction;
}

export interface UiToastSummary {
  readonly id: string;
  readonly title: string;
  readonly description?: string;
  readonly variant: UiToastVariant;
}

export interface UiToastRegionOptions {
  readonly ariaLabel?: string;
  readonly className?: string;
  readonly side?: "top" | "bottom";
  readonly align?: "start" | "center" | "end";
  readonly maxVisible?: number;
  readonly duration?: number;
}

export interface UiToastRegionHandle {
  readonly element: UiToastRegionElement;
  notify(input: UiToastInput): string;
  dismiss(id?: string): void;
  getToasts(): readonly UiToastSummary[];
  destroy(): void;
}

function toSummary(item: Toast<ToastContent>): UiToastSummary {
  const variant: UiToastVariant =
    item.type === "info" ||
    item.type === "success" ||
    item.type === "warning" ||
    item.type === "error"
      ? item.type
      : "default";
  return {
    id: item.id,
    title: typeof item.title === "string" ? item.title : "",
    ...(typeof item.description === "string" && item.description.length > 0
      ? { description: item.description }
      : {}),
    variant,
  };
}

/**
 * Isolated wrapper over `@ui-sdk/web/toast` (`ui-toast-region` + `createToaster`).
 *
 * Uses a per-region `createToaster()` queue so multiple app mounts and tests
 * never leak notifications across instances.
 */
export function createUiToastRegion(
  options: UiToastRegionOptions = {},
): UiToastRegionHandle {
  const toaster = createToaster({
    duration: options.duration ?? 5000,
  });

  const region = document.createElement("ui-toast-region") as UiToastRegionElement;
  region.className = options.className
    ? `gl-toast-region ${options.className}`
    : "gl-toast-region";
  region.dataset["testid"] = "toast-region";
  region.setAttribute("aria-label", options.ariaLabel ?? "Notifications");
  region.setAttribute("side", options.side ?? "bottom");
  region.setAttribute("align", options.align ?? "end");
  region.setAttribute("max-visible", String(options.maxVisible ?? 3));
  region.setAttribute("expanded", "");
  region.toaster = toaster;

  const notify = (input: UiToastInput): string => {
    const type: ToastType = input.variant ?? "default";
    return toaster({
      ...(input.id !== undefined ? { id: input.id } : {}),
      title: input.title,
      ...(input.description !== undefined ? { description: input.description } : {}),
      type,
      ...(input.duration !== undefined ? { duration: input.duration } : {}),
      cancel: { label: "×" },
      ...(input.action
        ? {
            action: {
              label: input.action.label,
              dismiss: input.action.dismiss ?? true,
              onAction: () => input.action?.onAction(),
            },
          }
        : {}),
    });
  };

  return {
    element: region,
    notify,
    dismiss(id?: string) {
      toaster.dismiss(id);
    },
    getToasts() {
      return toaster.toasts().map(toSummary);
    },
    destroy() {
      toaster.dismiss();
      region.remove();
    },
  };
}
