import { afterAll, describe, expect, it } from "vitest";
import { EditorView } from "@codemirror/view";
import { readStyleNonce } from "../csp-nonce.ts";
import { createMarkdownEditor } from "../editor/markdown-editor.ts";

// Mirrors the shipped `app/index.html` meta tag after Tauri substitutes the
// `__TAURI_STYLE_NONCE__` token with a per-load nonce.
const meta = document.createElement("meta");
meta.setAttribute("property", "csp-nonce");
meta.setAttribute("nonce", "test-style-nonce");
document.head.appendChild(meta);

afterAll(() => {
  meta.remove();
  document.body.innerHTML = "";
});

describe("CSP style nonce", () => {
  it("reads the nonce Tauri injects into index.html", () => {
    expect(readStyleNonce()).toBe("test-style-nonce");
  });

  it("hands the nonce to CodeMirror so style-mod's <style> passes style-src", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);

    const editor = createMarkdownEditor({ parent: host, doc: "# Nonce" });

    expect(editor.view.state.facet(EditorView.cspNonce)).toBe("test-style-nonce");
    // style-mod only stamps the nonce on the <style> it injects into the
    // document head, so its presence proves the nonce reached the stylesheet.
    expect(
      document.head.querySelector('style[nonce="test-style-nonce"]'),
    ).not.toBeNull();

    editor.destroy();
    host.remove();
  });
});
