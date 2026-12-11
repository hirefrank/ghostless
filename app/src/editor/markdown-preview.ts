import DOMPurify, { type Config as DomPurifyConfig } from "dompurify";
import MarkdownIt from "markdown-it";
import { createUiScrollArea } from "../ui/index.ts";
import {
  findFrontmatterEnd,
  parseFrontmatterFields,
  type FrontmatterField,
  type SourceRange,
} from "./markdown-decor.ts";

export type PreviewScope = "preview-frontmatter" | "preview-body";

export interface RenderedPreview {
  readonly frontmatterEnd: number;
  readonly frontmatterRaw: string;
  readonly frontmatterFields: readonly FrontmatterField[];
  readonly frontmatterLineCount: number;
  readonly html: string;
}

export interface MarkdownPreviewOptions {
  readonly parent: HTMLElement;
  readonly source?: string;
  readonly ariaLabel?: string;
  readonly revealRawFrontmatter?: boolean;
  readonly onOpenExternal?: (url: string) => void;
}

export interface MarkdownPreviewUpdateOptions {
  readonly revealRawFrontmatter?: boolean;
}

export interface MarkdownPreviewHandle {
  readonly element: HTMLElement;
  update(source: string, options?: MarkdownPreviewUpdateOptions): void;
  getSource(): string;
  findElementForOffset(offset: number): HTMLElement | null;
  findNearestElementForOffset(offset: number): HTMLElement | null;
  focus(): void;
  destroy(): void;
}

interface LineSpan {
  readonly from: number;
  readonly to: number;
  readonly lineEnd: number;
}

interface SourceMapEnv {
  [key: string | symbol]: unknown;
  lineSpans: readonly LineSpan[];
  bodyLineOffset: number;
  sourceLength: number;
}

const SOURCE_ATTR_FROM = "data-source-from";
const SOURCE_ATTR_TO = "data-source-to";
const SOURCE_ATTR_LINE_START = "data-source-line-start";
const SOURCE_ATTR_LINE_END = "data-source-line-end";

const ALLOWED_TAGS = [
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "p",
  "br",
  "hr",
  "blockquote",
  "pre",
  "code",
  "ul",
  "ol",
  "li",
  "strong",
  "em",
  "del",
  "s",
  "a",
  "img",
  "table",
  "thead",
  "tbody",
  "tr",
  "th",
  "td",
  "sup",
  "sub",
  "dl",
  "dt",
  "dd",
  "div",
  "span",
];

const NON_URI_SAFE_ATTRS = [
  "title",
  "alt",
  "rel",
  "class",
  "start",
  "align",
  SOURCE_ATTR_FROM,
  SOURCE_ATTR_TO,
  SOURCE_ATTR_LINE_START,
  SOURCE_ATTR_LINE_END,
];

const ALLOWED_ATTR = ["href", "src", ...NON_URI_SAFE_ATTRS];

const FORBID_TAGS = [
  "script",
  "style",
  "iframe",
  "object",
  "embed",
  "form",
  "input",
  "textarea",
  "select",
  "button",
  "svg",
  "math",
  "base",
  "meta",
  "link",
  "noscript",
];

const FORBID_ATTR = [
  "style",
  "onerror",
  "onload",
  "onclick",
  "onmouseover",
  "onfocus",
  "onblur",
  "srcdoc",
  "formaction",
  "target",
];

const STRICT_PURIFY_CONFIG: DomPurifyConfig = {
  ALLOWED_TAGS,
  ALLOWED_ATTR,
  ADD_URI_SAFE_ATTR: NON_URI_SAFE_ATTRS,
  FORBID_TAGS,
  FORBID_ATTR,
  ALLOW_DATA_ATTR: false,
  ALLOW_ARIA_ATTR: false,
  ALLOW_UNKNOWN_PROTOCOLS: false,
  ALLOWED_URI_REGEXP: /^(?:https?:|mailto:|#)/i,
  RETURN_TRUSTED_TYPE: false,
};

function computeLineSpans(text: string): LineSpan[] {
  const spans: LineSpan[] = [];
  if (text.length === 0) {
    return spans;
  }
  let offset = 0;
  while (offset < text.length) {
    const nextNewline = text.indexOf("\n", offset);
    const lineEnd = nextNewline === -1 ? text.length : nextNewline + 1;
    let to = lineEnd;
    while (to > offset) {
      const ch = text.charCodeAt(to - 1);
      if (ch === 10 || ch === 13) {
        to -= 1;
      } else {
        break;
      }
    }
    spans.push({ from: offset, to, lineEnd });
    offset = lineEnd;
  }
  return spans;
}

function resolveTokenSourceAttrs(
  map: [number, number],
  env: SourceMapEnv,
): { from: number; to: number; lineStart: number; lineEnd: number } | null {
  const spans = env.lineSpans;
  if (spans.length === 0) {
    return null;
  }
  const fullStartIdx = Math.min(env.bodyLineOffset + map[0], spans.length - 1);
  const exclusiveEndIdx = Math.min(
    env.bodyLineOffset + Math.max(map[0] + 1, map[1]),
    spans.length,
  );
  const fullEndIdx = Math.max(fullStartIdx, exclusiveEndIdx - 1);
  const startSpan = spans[fullStartIdx];
  const endSpan = spans[fullEndIdx];
  if (!startSpan || !endSpan) {
    return null;
  }
  return {
    from: startSpan.from,
    to: Math.max(startSpan.from, endSpan.to),
    lineStart: fullStartIdx + 1,
    lineEnd: fullEndIdx + 1,
  };
}

function formatSourceAttrHtml(attrs: {
  from: number;
  to: number;
  lineStart: number;
  lineEnd: number;
}): string {
  return (
    ` ${SOURCE_ATTR_FROM}="${attrs.from}"` +
    ` ${SOURCE_ATTR_TO}="${attrs.to}"` +
    ` ${SOURCE_ATTR_LINE_START}="${attrs.lineStart}"` +
    ` ${SOURCE_ATTR_LINE_END}="${attrs.lineEnd}"`
  );
}

function createMarkdownRenderer(): InstanceType<typeof MarkdownIt> {
  const md = new MarkdownIt({
    html: true,
    linkify: false,
    typographer: false,
    breaks: false,
  });

  md.core.ruler.push("ghostless_source_ranges", (state) => {
    const env = state.env as Partial<SourceMapEnv>;
    if (!env.lineSpans) {
      return;
    }
    const sourceEnv: SourceMapEnv = {
      lineSpans: env.lineSpans,
      bodyLineOffset: env.bodyLineOffset ?? 0,
      sourceLength: env.sourceLength ?? 0,
    };

    for (const token of state.tokens) {
      if (token.map && (token.nesting === 1 || token.type === "hr")) {
        const resolved = resolveTokenSourceAttrs(token.map, sourceEnv);
        if (resolved) {
          token.attrSet(SOURCE_ATTR_FROM, String(resolved.from));
          token.attrSet(SOURCE_ATTR_TO, String(resolved.to));
          token.attrSet(SOURCE_ATTR_LINE_START, String(resolved.lineStart));
          token.attrSet(SOURCE_ATTR_LINE_END, String(resolved.lineEnd));
        }
      }
      if (token.type === "inline" && token.children) {
        for (const child of token.children) {
          if (child.type === "link_open") {
            child.attrSet("rel", "noopener noreferrer");
          }
        }
      }
    }
  });

  const defaultFence = md.renderer.rules.fence;
  md.renderer.rules.fence = (tokens, idx, options, env, self) => {
    const token = tokens[idx];
    const sourceEnv = env as Partial<SourceMapEnv>;
    const rendered = defaultFence
      ? defaultFence(tokens, idx, options, env, self)
      : self.renderToken(tokens, idx, options);
    if (token?.map && sourceEnv.lineSpans) {
      const resolved = resolveTokenSourceAttrs(token.map, {
        lineSpans: sourceEnv.lineSpans,
        bodyLineOffset: sourceEnv.bodyLineOffset ?? 0,
        sourceLength: sourceEnv.sourceLength ?? 0,
      });
      if (resolved && rendered.startsWith("<pre>")) {
        return `<pre${formatSourceAttrHtml(resolved)}>${rendered.slice("<pre>".length)}`;
      }
    }
    return rendered;
  };

  const defaultCodeBlock = md.renderer.rules.code_block;
  md.renderer.rules.code_block = (tokens, idx, options, env, self) => {
    const token = tokens[idx];
    const sourceEnv = env as Partial<SourceMapEnv>;
    if (token?.map && sourceEnv.lineSpans) {
      const resolved = resolveTokenSourceAttrs(token.map, {
        lineSpans: sourceEnv.lineSpans,
        bodyLineOffset: sourceEnv.bodyLineOffset ?? 0,
        sourceLength: sourceEnv.sourceLength ?? 0,
      });
      if (resolved) {
        token.attrSet(SOURCE_ATTR_FROM, String(resolved.from));
        token.attrSet(SOURCE_ATTR_TO, String(resolved.to));
        token.attrSet(SOURCE_ATTR_LINE_START, String(resolved.lineStart));
        token.attrSet(SOURCE_ATTR_LINE_END, String(resolved.lineEnd));
      }
    }
    return defaultCodeBlock
      ? defaultCodeBlock(tokens, idx, options, env, self)
      : self.renderToken(tokens, idx, options);
  };

  return md;
}

const markdownRenderer = createMarkdownRenderer();

/**
 * Determine whether a source offset belongs to the frontmatter region or body,
 * matching `editor/src/ui/preview.rs::find_scope`.
 */
export function previewScopeForOffset(
  frontmatterEnd: number,
  offset: number,
): PreviewScope {
  return offset < frontmatterEnd ? "preview-frontmatter" : "preview-body";
}

/**
 * Clip a document-global source range into a section-local range, matching
 * `editor/src/ui/preview.rs::section_range`.
 */
export function sectionRange(
  hit: SourceRange,
  section: SourceRange,
): SourceRange | null {
  const start = Math.max(hit.from, section.from);
  const end = Math.min(hit.to, section.to);
  return start < end ? { from: start - section.from, to: end - section.from } : null;
}

/**
 * Render Markdown source to strictly sanitized HTML with full-document source
 * range attributes (`data-source-from`, `data-source-to`,
 * `data-source-line-start`, `data-source-line-end`), separating YAML frontmatter
 * using the same single-source-of-truth parser as the CodeMirror editor.
 */
export function renderMarkdownPreview(source: string): RenderedPreview {
  const fmEnd = findFrontmatterEnd(source) ?? 0;
  const frontmatterRaw = source.slice(0, fmEnd);
  const frontmatterFields = parseFrontmatterFields(source);
  const body = source.slice(fmEnd);

  const allLineSpans = computeLineSpans(source);
  const frontmatterLineCount =
    fmEnd > 0 ? computeLineSpans(frontmatterRaw).length : 0;

  const env: SourceMapEnv = {
    lineSpans: allLineSpans,
    bodyLineOffset: frontmatterLineCount,
    sourceLength: source.length,
  };

  const rawHtml = markdownRenderer.render(body, env);
  const sanitized = DOMPurify.sanitize(rawHtml, STRICT_PURIFY_CONFIG);

  return {
    frontmatterEnd: fmEnd,
    frontmatterRaw,
    frontmatterFields,
    frontmatterLineCount,
    html: sanitized,
  };
}

function parseSourceRangeAttr(el: Element): SourceRange | null {
  const fromRaw = el.getAttribute(SOURCE_ATTR_FROM);
  const toRaw = el.getAttribute(SOURCE_ATTR_TO);
  if (fromRaw === null || toRaw === null) {
    return null;
  }
  const from = Number.parseInt(fromRaw, 10);
  const to = Number.parseInt(toRaw, 10);
  if (!Number.isFinite(from) || !Number.isFinite(to)) {
    return null;
  }
  return { from, to };
}

/**
 * Find the narrowest rendered preview element covering `offset` via
 * `data-source-from` / `data-source-to`. Returns `null` when `offset` sits
 * inside hidden source (such as an HTML comment) or blank gaps.
 */
export function findPreviewElementForOffset(
  root: HTMLElement,
  offset: number,
): HTMLElement | null {
  const candidates = root.querySelectorAll<HTMLElement>(
    `[${SOURCE_ATTR_FROM}][${SOURCE_ATTR_TO}]`,
  );
  let best: HTMLElement | null = null;
  let bestSpan = Number.POSITIVE_INFINITY;

  for (const el of candidates) {
    if (el.hidden || el.closest("[hidden]") !== null) {
      continue;
    }
    const range = parseSourceRangeAttr(el);
    if (!range) {
      continue;
    }
    if (range.from <= offset && offset <= range.to) {
      const span = range.to - range.from;
      if (span <= bestSpan) {
        best = el;
        bestSpan = span;
      }
    }
  }
  return best;
}

/**
 * Find the rendered preview element covering `offset`, or the nearest rendered
 * block if `offset` falls inside non-rendered syntax (e.g. HTML comments).
 */
export function findNearestPreviewElementForOffset(
  root: HTMLElement,
  offset: number,
): HTMLElement | null {
  const exact = findPreviewElementForOffset(root, offset);
  if (exact) {
    return exact;
  }

  const candidates = root.querySelectorAll<HTMLElement>(
    `[${SOURCE_ATTR_FROM}][${SOURCE_ATTR_TO}]`,
  );
  let nearest: HTMLElement | null = null;
  let bestDistance = Number.POSITIVE_INFINITY;
  let bestSpan = Number.POSITIVE_INFINITY;

  for (const el of candidates) {
    if (el.hidden || el.closest("[hidden]") !== null) {
      continue;
    }
    const range = parseSourceRangeAttr(el);
    if (!range) {
      continue;
    }
    const distance =
      offset < range.from
        ? range.from - offset
        : offset > range.to
          ? offset - range.to
          : 0;
    const span = range.to - range.from;
    if (
      distance < bestDistance ||
      (distance === bestDistance && span <= bestSpan)
    ) {
      nearest = el;
      bestDistance = distance;
      bestSpan = span;
    }
  }
  return nearest;
}

function hardenRenderedLinks(container: HTMLElement): void {
  for (const anchor of container.querySelectorAll("a")) {
    anchor.setAttribute("rel", "noopener noreferrer");
    anchor.removeAttribute("target");
  }
}

/**
 * Preview links must never navigate the WebView: the window's document is the
 * app itself, so a top-level navigation replaces the writer's whole session.
 * Route the click out to the system handler instead, matching the Rune oracle
 * (`editor/src/ui/preview.rs` `tx.open_url`). Fragments stay in-page.
 */
function interceptRenderedLink(
  event: MouseEvent,
  container: HTMLElement,
  openExternal: ((url: string) => void) | undefined,
): void {
  if (event.defaultPrevented) {
    return;
  }
  if (event.type === "click" && event.button !== 0) {
    // Only a primary click; middle clicks arrive as `auxclick`.
    return;
  }
  const target = event.target;
  if (!(target instanceof Element)) {
    return;
  }
  const anchor = target.closest("a");
  if (anchor === null || !container.contains(anchor)) {
    return;
  }
  const href = anchor.getAttribute("href");
  if (href === null || href.startsWith("#")) {
    // No href, or an in-page fragment: it cannot leave the app.
    return;
  }
  event.preventDefault();
  if (href.trim() !== "") {
    openExternal?.(href);
  }
}

/**
 * Create a sanitized Markdown Preview pane inside a UI SDK `ScrollArea`,
 * rendering frontmatter metadata pills (or raw frontmatter) above the
 * `markdown-it` + DOMPurify body with source-range attributes.
 */
export function createMarkdownPreview(
  options: MarkdownPreviewOptions,
): MarkdownPreviewHandle {
  const scrollArea = createUiScrollArea({
    ariaLabel: options.ariaLabel ?? "Markdown preview",
    className: "gl-preview-scroll",
  });

  const article = document.createElement("article");
  article.className = "gl-preview-article";
  article.dataset["testid"] = "preview-article";
  article.setAttribute("tabindex", "-1");

  const frontmatterHost = document.createElement("section");
  frontmatterHost.className = "gl-preview-frontmatter";
  frontmatterHost.dataset["testid"] = "preview-frontmatter";
  frontmatterHost.hidden = true;

  const bodyHost = document.createElement("div");
  bodyHost.className = "gl-preview-body";
  bodyHost.dataset["testid"] = "preview-body";

  article.appendChild(frontmatterHost);
  article.appendChild(bodyHost);
  scrollArea.content.appendChild(article);
  options.parent.appendChild(scrollArea.element);

  const handleRenderedLink = (event: MouseEvent): void => {
    interceptRenderedLink(event, bodyHost, options.onOpenExternal);
  };
  bodyHost.addEventListener("click", handleRenderedLink);
  bodyHost.addEventListener("auxclick", handleRenderedLink);

  let currentSource = "";

  const update = (
    source: string,
    updateOpts?: MarkdownPreviewUpdateOptions,
  ): void => {
    currentSource = source;
    const rendered = renderMarkdownPreview(source);
    const revealRaw = updateOpts?.revealRawFrontmatter ?? false;

    frontmatterHost.replaceChildren();
    const showFrontmatter =
      rendered.frontmatterEnd > 0 &&
      (revealRaw || rendered.frontmatterFields.length > 0);
    if (showFrontmatter) {
      frontmatterHost.hidden = false;
      frontmatterHost.setAttribute(SOURCE_ATTR_FROM, "0");
      frontmatterHost.setAttribute(
        SOURCE_ATTR_TO,
        String(rendered.frontmatterEnd),
      );
      frontmatterHost.setAttribute(SOURCE_ATTR_LINE_START, "1");
      frontmatterHost.setAttribute(
        SOURCE_ATTR_LINE_END,
        String(rendered.frontmatterLineCount),
      );

      if (revealRaw) {
        const label = document.createElement("div");
        label.className = "gl-preview-frontmatter-label";
        label.textContent = "Frontmatter";
        const pre = document.createElement("pre");
        pre.className = "gl-preview-frontmatter-raw";
        pre.textContent = rendered.frontmatterRaw;
        frontmatterHost.appendChild(label);
        frontmatterHost.appendChild(pre);
      } else {
        const list = document.createElement("div");
        list.className = "gl-preview-pills";
        for (const field of rendered.frontmatterFields) {
          const pill = document.createElement("span");
          pill.className = "gl-preview-pill";
          pill.textContent = `${field.key}: ${field.value}`;
          list.appendChild(pill);
        }
        frontmatterHost.appendChild(list);
      }
    } else {
      frontmatterHost.hidden = true;
      frontmatterHost.removeAttribute(SOURCE_ATTR_FROM);
      frontmatterHost.removeAttribute(SOURCE_ATTR_TO);
      frontmatterHost.removeAttribute(SOURCE_ATTR_LINE_START);
      frontmatterHost.removeAttribute(SOURCE_ATTR_LINE_END);
    }

    bodyHost.innerHTML = rendered.html;
    hardenRenderedLinks(bodyHost);
  };

  update(options.source ?? "", {
    ...(options.revealRawFrontmatter !== undefined
      ? { revealRawFrontmatter: options.revealRawFrontmatter }
      : {}),
  });

  return {
    element: scrollArea.element,
    update,
    getSource() {
      return currentSource;
    },
    findElementForOffset(offset: number) {
      return findPreviewElementForOffset(article, offset);
    },
    findNearestElementForOffset(offset: number) {
      return findNearestPreviewElementForOffset(article, offset);
    },
    focus() {
      article.focus();
    },
    destroy() {
      scrollArea.element.remove();
    },
  };
}
