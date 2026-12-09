import "@ui-sdk/web/tree";
import type { TreeItemData, UiTreeElement } from "@ui-sdk/web/tree";

export interface UiTreeNode {
  readonly id: string;
  readonly label: string;
  readonly disabled?: boolean;
  readonly children?: readonly UiTreeNode[];
}

export interface UiTreeOptions {
  ariaLabel: string;
  nodes: readonly UiTreeNode[];
  defaultExpanded?: readonly string[];
  defaultSelected?: string;
  className?: string;
  onSelect?: (nodeId: string) => void;
}

export interface UiTreeHandle {
  readonly element: UiTreeElement;
  getSelected(): string | null;
  select(nodeId: string): void;
}

function toTreeData(nodes: readonly UiTreeNode[]): TreeItemData[] {
  return nodes.map((node) => {
    const item: TreeItemData = {
      value: node.id,
      label: node.label,
    };
    if (node.disabled !== undefined) {
      item.disabled = node.disabled;
    }
    if (node.children && node.children.length > 0) {
      item.children = toTreeData(node.children);
    }
    return item;
  });
}

function renderNodes(parent: HTMLElement, nodes: readonly UiTreeNode[]): void {
  for (const node of nodes) {
    const item = document.createElement("ui-tree-item");
    item.setAttribute("value", node.id);
    if (node.disabled) {
      item.setAttribute("disabled", "");
    }

    const label = document.createElement("ui-tree-item-label");
    if (node.children && node.children.length > 0) {
      const indicator = document.createElement("ui-tree-item-indicator");
      indicator.setAttribute("aria-hidden", "true");
      indicator.textContent = "›";
      label.appendChild(indicator);
    }

    const text = document.createElement("span");
    text.textContent = node.label;
    label.appendChild(text);
    item.appendChild(label);

    if (node.children && node.children.length > 0) {
      const group = document.createElement("ui-tree-group");
      renderNodes(group, node.children);
      item.appendChild(group);
    }

    parent.appendChild(item);
  }
}

export function createUiTree(options: UiTreeOptions): UiTreeHandle {
  const tree = document.createElement("ui-tree") as UiTreeElement;
  tree.setAttribute("aria-label", options.ariaLabel);
  if (options.className) {
    tree.className = options.className;
  }
  if (options.defaultExpanded && options.defaultExpanded.length > 0) {
    tree.setAttribute("default-expanded", options.defaultExpanded.join(","));
  }
  if (options.defaultSelected) {
    tree.setAttribute("default-value", options.defaultSelected);
  }

  renderNodes(tree, options.nodes);
  tree.items = toTreeData(options.nodes);

  let selected: string | null = options.defaultSelected ?? null;

  tree.addEventListener("valuechange", (event) => {
    const value = event.detail.value;
    if (typeof value === "string") {
      selected = value;
      options.onSelect?.(value);
    }
  });

  tree.addEventListener("action", (event) => {
    const value = event.detail.value;
    if (typeof value === "string") {
      selected = value;
      options.onSelect?.(value);
    }
  });

  return {
    element: tree,
    getSelected() {
      const live = tree.value;
      return typeof live === "string" ? live : selected;
    },
    select(nodeId: string) {
      selected = nodeId;
      tree.value = nodeId;
    },
  };
}
