/**
 * Product switches for this phase. The product direction (2026-11-26): the Studio previews and edits an existing
 * project; projects are created by the agent (Claude Code, Codex, ...) or the CLI (`mosio init <dir>`). Creating from
 * the browser comes back with the hosted (cloud) Studio. The creation UI stays in the code, behind `?create` in the
 * URL (the e2e suites use it), so nothing is lost.
 */
const params = typeof location === "undefined" ? new URLSearchParams() : new URLSearchParams(location.search);

/** New video / New from a template in the Studio itself */
export const STUDIO_CREATE = params.has("create");

/** the earlier panel workspace (Dockview, Direct / Review / Storyboard modes), kept behind `?layout=classic` */
export const CLASSIC_LAYOUT = params.get("layout") === "classic";
