import { afterEach, describe, expect, it } from "vitest";
import { findFrontmatterEnd } from "../editor/markdown-decor.ts";
import {
  createMarkdownPreview,
  previewScopeForOffset,
  renderMarkdownPreview,
  sectionRange,
} from "../editor/markdown-preview.ts";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("Sanitized Markdown Preview pane (ported from editor/src/ui/preview.rs)", () => {
  it("renders Markdown inside UI SDK ScrollArea with frontmatter pills and source-range attributes", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const source = [
      "---",
      "stage: seeded",
      "owner: frank",
      "---",
      "# Café Title",
      "",
      "A paragraph with **bold** and [link](https://example.com).",
      "",
      "```ts",
      "const n = 1;",
      "```",
    ].join("\n");

    const preview = createMarkdownPreview({ parent: host, source });

    expect(host.querySelector("ui-scroll-area")).not.toBeNull();
    const fm = host.querySelector<HTMLElement>('[data-testid="preview-frontmatter"]');
    expect(fm?.hidden).toBe(false);
    expect(fm?.getAttribute("data-source-from")).toBe("0");
    expect(fm?.getAttribute("data-source-line-start")).toBe("1");
    expect(fm?.getAttribute("data-source-line-end")).toBe("4");

    const pills = Array.from(host.querySelectorAll(".gl-preview-pill")).map(
      (el) => el.textContent,
    );
    expect(pills).toEqual(["stage: seeded", "owner: frank"]);

    const h1 = host.querySelector("h1");
    expect(h1?.textContent).toBe("Café Title");
    expect(h1?.getAttribute("data-source-line-start")).toBe("5");
    expect(h1?.getAttribute("data-source-line-end")).toBe("5");
    const h1From = Number(h1?.getAttribute("data-source-from"));
    const h1To = Number(h1?.getAttribute("data-source-to"));
    expect(source.slice(h1From, h1To)).toBe("# Café Title");

    const paragraph = host.querySelector("p");
    expect(paragraph?.getAttribute("data-source-line-start")).toBe("7");
    const pFrom = Number(paragraph?.getAttribute("data-source-from"));
    const pTo = Number(paragraph?.getAttribute("data-source-to"));
    expect(source.slice(pFrom, pTo)).toBe(
      "A paragraph with **bold** and [link](https://example.com).",
    );

    const link = host.querySelector("a");
    expect(link?.getAttribute("href")).toBe("https://example.com");
    expect(link?.getAttribute("rel")).toBe("noopener noreferrer");

    const pre = host.querySelector("pre");
    expect(pre?.getAttribute("data-source-line-start")).toBe("9");
    expect(pre?.getAttribute("data-source-line-end")).toBe("11");
    const preFrom = Number(pre?.getAttribute("data-source-from"));
    const preTo = Number(pre?.getAttribute("data-source-to"));
    expect(source.slice(preFrom, preTo)).toBe("```ts\nconst n = 1;\n```");

    // Offset lookup maps source offsets to the exact rendered block.
    expect(preview.findElementForOffset(h1From + 2)).toBe(h1);
    expect(preview.findElementForOffset(pFrom + 5)).toBe(paragraph);
    expect(preview.findElementForOffset(preFrom + 6)).toBe(pre);
    expect(preview.findElementForOffset(6)).toBe(fm);

    preview.destroy();
    expect(host.querySelector("ui-scroll-area")).toBeNull();
  });

  it("reveals raw frontmatter source when requested", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const source = "---\nstage: Café\n# yaml comment\n---\n# Preview\n";
    const preview = createMarkdownPreview({
      parent: host,
      source,
      revealRawFrontmatter: true,
    });

    const raw = host.querySelector(".gl-preview-frontmatter-raw");
    expect(raw?.textContent).toBe("---\nstage: Café\n# yaml comment\n---\n");
    expect(host.querySelectorAll(".gl-preview-pill")).toHaveLength(0);

    preview.destroy();
  });

  it("maps ranges on both sides of CRLF frontmatter (preview_maps_matches_on_both_sides_of_frontmatter)", () => {
    const source = "---\r\nstage: Café\r\n# Café note\r\n---\r\n# Café title\r\n";
    const end = findFrontmatterEnd(source);
    expect(end).not.toBeNull();
    const fmEnd = end!;
    const frontmatter = source.slice(0, fmEnd);
    const body = source.slice(fmEnd);

    const hits: { from: number; to: number }[] = [];
    let pos = 0;
    while (true) {
      const idx = source.indexOf("Café", pos);
      if (idx === -1) break;
      hits.push({ from: idx, to: idx + 4 });
      pos = idx + 4;
    }
    expect(hits).toHaveLength(3);

    for (const hit of hits.slice(0, 2)) {
      expect(previewScopeForOffset(fmEnd, hit.from)).toBe("preview-frontmatter");
      const fmRange = sectionRange(hit, { from: 0, to: fmEnd });
      expect(fmRange).not.toBeNull();
      expect(frontmatter.slice(fmRange!.from, fmRange!.to)).toBe("Café");
      expect(sectionRange(hit, { from: fmEnd, to: source.length })).toBeNull();
    }

    const bodyHit = hits[2]!;
    expect(previewScopeForOffset(fmEnd, bodyHit.from)).toBe("preview-body");
    const bodyRange = sectionRange(bodyHit, { from: fmEnd, to: source.length });
    expect(bodyRange).not.toBeNull();
    expect(body.slice(bodyRange!.from, bodyRange!.to)).toBe("Café");
    expect(sectionRange(bodyHit, { from: 0, to: fmEnd })).toBeNull();

    expect(previewScopeForOffset(fmEnd, fmEnd)).toBe("preview-body");
    expect(previewScopeForOffset(0, 0)).toBe("preview-body");

    // Range crossing frontmatter boundary splits cleanly
    const across = { from: fmEnd - 1, to: fmEnd + 1 };
    expect(sectionRange(across, { from: 0, to: fmEnd })).toEqual({
      from: fmEnd - 1,
      to: fmEnd,
    });
    expect(sectionRange(across, { from: fmEnd, to: source.length })).toEqual({
      from: 0,
      to: 1,
    });

    // Rendered heading source range matches CRLF body offset accurately
    const host = document.createElement("div");
    document.body.appendChild(host);
    const preview = createMarkdownPreview({ parent: host, source });
    const h1 = host.querySelector("h1");
    expect(h1?.getAttribute("data-source-line-start")).toBe("5");
    const h1From = Number(h1?.getAttribute("data-source-from"));
    const h1To = Number(h1?.getAttribute("data-source-to"));
    expect(source.slice(h1From, h1To)).toBe("# Café title");
    expect(preview.findElementForOffset(bodyHit.from)).toBe(h1);
    preview.destroy();
  });

  it("hides HTML comments and resolves nearest visible block for comment offsets (rendered_anchor_range_excludes_hidden_html_comment_anchors)", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const source = "First Café.\n\n<!-- Café tea -->\n\nLast Café.";
    const preview = createMarkdownPreview({ parent: host, source });

    const body = host.querySelector('[data-testid="preview-body"]');
    expect(body?.textContent).toContain("First Café.");
    expect(body?.textContent).toContain("Last Café.");
    expect(body?.textContent).not.toContain("tea");
    expect(body?.innerHTML).not.toContain("<!--");

    const commentOffset = source.indexOf("tea");
    expect(preview.findElementForOffset(commentOffset)).toBeNull();
    const nearest = preview.findNearestElementForOffset(commentOffset);
    expect(nearest).not.toBeNull();
    expect(nearest?.tagName.toLowerCase()).toBe("p");

    preview.destroy();
  });

  it("strictly sanitizes XSS payloads, event handlers, unsafe protocols, styles, and arbitrary data-* attributes", () => {
    const malicious = [
      "# Safe Heading",
      "",
      `<script>window.__xss = 1;</script>`,
      `<style>body { display: none; }</style>`,
      `<iframe src="https://evil.example"></iframe>`,
      `<svg onload="alert(1)"><circle /></svg>`,
      `<img src="https://example.com/a.png" onerror="alert(1)" style="width:999px" data-evil="1">`,
      `<a href="javascript:alert(1)" onclick="alert(2)" target="_blank">Bad JS link</a>`,
      `<a href="data:text/html,<script>alert(1)</script>">Bad Data link</a>`,
      `[Markdown JS](javascript:alert(1))`,
      `[Safe HTTPS](https://example.com/docs)`,
      `[Safe Mail](mailto:writer@example.com)`,
      `<div data-custom="nope" style="color:red">Safe text</div>`,
    ].join("\n\n");

    const rendered = renderMarkdownPreview(malicious);
    const container = document.createElement("div");
    container.innerHTML = rendered.html;

    expect(container.querySelector("script")).toBeNull();
    expect(container.querySelector("style")).toBeNull();
    expect(container.querySelector("iframe")).toBeNull();
    expect(container.querySelector("svg")).toBeNull();
    expect(rendered.html).not.toContain("window.__xss");
    expect(rendered.html).not.toContain("onerror");
    expect(rendered.html).not.toContain("onclick");
    expect(rendered.html).not.toContain("onload");
    expect(rendered.html).not.toContain("data:text/html");
    expect(rendered.html).not.toContain("data-evil");
    expect(rendered.html).not.toContain("data-custom");

    // No rendered attribute may carry a javascript: or data: URI.
    for (const el of container.querySelectorAll("[href], [src]")) {
      const uri = el.getAttribute("href") ?? el.getAttribute("src") ?? "";
      expect(uri.toLowerCase()).not.toMatch(/^(javascript|data|vbscript):/);
    }

    const img = container.querySelector("img");
    expect(img?.getAttribute("src")).toBe("https://example.com/a.png");
    expect(img?.getAttribute("onerror")).toBeNull();
    expect(img?.getAttribute("style")).toBeNull();

    const links = Array.from(container.querySelectorAll("a"));
    const hrefs = links
      .map((a) => a.getAttribute("href"))
      .filter((h): h is string => h !== null);
    expect(hrefs).toEqual([
      "https://example.com/docs",
      "mailto:writer@example.com",
    ]);

    const h1 = container.querySelector("h1");
    expect(h1?.textContent).toBe("Safe Heading");
    expect(h1?.getAttribute("data-source-from")).toBe("0");

    // Raw HTML anchors also receive rel="noopener noreferrer" when mounted in preview pane
    const host = document.createElement("div");
    document.body.appendChild(host);
    const preview = createMarkdownPreview({
      parent: host,
      source: `<a href="https://example.com" target="_blank">Raw link</a>`,
    });
    const rawLink = host.querySelector("a");
    expect(rawLink?.getAttribute("rel")).toBe("noopener noreferrer");
    expect(rawLink?.getAttribute("target")).toBeNull();
    preview.destroy();
  });

  it("opens rendered links externally instead of navigating the WebView", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const opened: string[] = [];
    const preview = createMarkdownPreview({
      parent: host,
      source: [
        "[Docs](https://example.com/docs) and [Mail](mailto:writer@example.com)",
        "",
        "[Jump](#heading)",
      ].join("\n"),
      onOpenExternal: (url) => opened.push(url),
    });

    const anchors = Array.from(host.querySelectorAll("a"));
    const docs = anchors[0]!;
    const mail = anchors[1]!;
    const jump = anchors[2]!;
    const click = (anchor: Element): MouseEvent => {
      const event = new MouseEvent("click", { bubbles: true, cancelable: true });
      anchor.dispatchEvent(event);
      return event;
    };

    expect(click(docs).defaultPrevented).toBe(true);
    expect(click(mail).defaultPrevented).toBe(true);
    expect(opened).toEqual([
      "https://example.com/docs",
      "mailto:writer@example.com",
    ]);

    // In-page fragments cannot leave the app, so they keep their default jump.
    expect(click(jump).defaultPrevented).toBe(false);

    preview.destroy();
  });
});
