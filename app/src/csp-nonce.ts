const STYLE_NONCE_SELECTOR = 'meta[property="csp-nonce"]';

/**
 * Read the per-load style nonce Tauri substitutes into `index.html`.
 *
 * `src-tauri/tauri.conf.json` ships `style-src 'self'` with no
 * `'unsafe-inline'`. Tauri rewrites the `__TAURI_STYLE_NONCE__` token in the
 * shipped HTML with a random nonce and appends `'nonce-…'` to `style-src`, but
 * only for style content that already exists at codegen time. CodeMirror's
 * `style-mod` injects its stylesheet from JavaScript when an `EditorView`
 * mounts, so every view must hand it this nonce (`EditorView.cspNonce`) or the
 * packaged app drops the editor's runtime styles.
 *
 * Outside a Tauri build (Vite dev server, jsdom tests) the meta tag still holds
 * the raw token or nothing at all; no CSP header is served there, so both are
 * harmless.
 */
export function readStyleNonce(doc: Document = document): string {
  const meta = doc.querySelector<HTMLMetaElement>(STYLE_NONCE_SELECTOR);
  return meta?.nonce ?? meta?.getAttribute("nonce") ?? "";
}
