# Agent providers, protocols and UI references

Inspected 2026-11-24. Method: read-only shallow clones, GitHub/npm/crates.io metadata, official docs; third-party
code was executed only inside a throw-away sandbox (ACP handshakes, npm packages for the UI build).
Labels: **SV** source verified at the commit listed, **RV** run verified in the sandbox
**DOC** official documentation, **CLAIMED** vendor statement, **UNKNOWN**.

## 1. Versions and licences

| Project | Version inspected | Commit | Licence | Use in Mosio |
|---|---|---|---|---|
| agentclientprotocol/agent-client-protocol (spec) | v1.22.0, schema v1 1.35.0 (2026-11-23); v2 2.0.0-beta.4 (Preview) | d3ac0e6 | Apache-2.0 | protocol (v1), hand-written client |
| agentclientprotocol/rust-sdk (`agent-client-protocol`) | 5.6.0 (MSRV 1.88) | 81e9d72 | Apache-2.0 | not used (churn, §5) |
| agentclientprotocol/typescript-sdk (`@agentclientprotocol/sdk`) | 2.12.0 | 6b84c6d | Apache-2.0 | not used (host is Rust) |
| agentclientprotocol/claude-agent-acp | 0.111.0 (node ≥ 22) | 743ae8d | Apache-2.0 adapter; wraps the proprietary Claude Agent SDK / Claude Code (Commercial Terms) | provider `claude` (RV handshake) |
| agentclientprotocol/codex-acp | 2.11.0 (TypeScript over `codex app-server`) | 33f613c | Apache-2.0 (adapter and `@openai/codex`) | provider `codex` (RV handshake) |
| agentclientprotocol/registry | rolling | cf3ba19 | Apache-2.0 | format reference for provider specs |
| anomalyco/opencode | v2.4.1 (npm `opencode-ai` lags at 1.19.6) | 66d53a8 | MIT | provider `opencode` (spec only, not run) |
| badlogic/pi-mono → earendil-works/pi | v1.6.0 | d476013 | MIT | no native ACP (`pi --mode rpc`; third-party `pi-acp`); not integrated |
| block/goose → aaif-goose/goose | v1.60.2 (ACP crate 2.2.0) | 03a343f | Apache-2.0 | native `goose acp`; add as a provider spec when needed |
| openai/codex | rust-v0.174.0-alpha.2; npm 0.172.0 | 6b7a16f | Apache-2.0 | via codex-acp; no `codex mcp-server` at this commit |
| anthropics/claude-code | v2.1.331 | 2bd3994 | proprietary ("© Anthropic PBC. All rights reserved", Commercial Terms) | via claude-agent-acp only |
| modelcontextprotocol (spec) | 2026-07-28 (stateless revision) | b0be8f0 | MIT → Apache-2.0 transition; docs CC-BY-4.0 | MCP server speaks 2024-11-05 … 2025-11-25 and 2026-07-28 |
| modelcontextprotocol/rust-sdk (`rmcp`) | 3.11.0 (crates.io) | b1f858c | Apache-2.0 (crate manifest; repo in MIT→Apache transition) | **used** for the MCP server (`server`, `transport-streamable-http-server`) |
| warpdotdev/rmcp | fork of the above, last push 2026-05-12 | main: 0 ahead / 344 behind upstream | same as upstream | not used (Warp-internal client fixes, predates 2026-07-28) |
| assistant-ui | `@assistant-ui/react` 0.15.38 | 49e98e1 | MIT | reference only (ACP adapter unpublished 0.0.0) |
| vercel/ai (AI SDK) | `ai` 7.0.181 | 8956ca5 | Apache-2.0 | reference only (tool part states) |
| ag-ui-protocol/ag-ui | 1.0.5 | ed94ca4 | MIT | not used (second wire protocol) |
| CopilotKit/CopilotKit | v1.90.2 | 1164b57 | MIT | not used (AG-UI based, install-time telemetry dependency) |
| vercel/streamdown (`streamdown-ai/streamdown` is 404) | 2.8.1 | 9e8fb51 | Apache-2.0 | not used: parses raw HTML and allows any URL by default |
| remarkjs/react-markdown + rehype-sanitize + remark-gfm | 10.1.0 / 6.0.0 / 4.0.1 | npm | MIT | **used** for agent text |

UI dependencies added (npm registry, exact pins): react/react-dom 19.3.1, react-markdown 10.1.0, rehype-sanitize
6.0.0, remark-gfm 4.0.1, clsx 2.1.1, tailwind-merge 3.7.1, class-variance-authority 0.7.1 (Apache-2.0),
vite 8.3.8, @vitejs/plugin-react 6.3.0, tailwindcss + @tailwindcss/vite 4.3.5, vitest 5.1.1, jsdom 31.0.1,
@testing-library/react 16.3.3, @playwright/test 1.65.1 (Apache-2.0), typescript 7.0.2 (Apache-2.0). All MIT unless noted.
Rust dependencies added: rmcp 3.11 (Apache-2.0), tokio 1, axum 0.8, tower 0.5, http-body-util 0.1 (MIT), uuid 1,
thiserror 2, libc 0.2 (MIT/Apache-2.0); tempfile 3 (dev).

**MCP clients inside the agents (SV, decides which MCP revisions the server must speak):**
| Agent | MCP client | Revisions | Stateless 2026-07-28 |
|---|---|---|---|
| Claude Agent SDK 0.3.331 (under claude-agent-acp) | `@modelcontextprotocol/sdk` ^1.29 (1.29.0–1.32.2: `LATEST_PROTOCOL_VERSION = '2025-11-25'`) | 2024-10-07 … 2025-11-25 | no |
| Codex @6b7a16f (under codex-acp) | `rmcp` =3.6.0, `McpProtocolMode` default `Legacy` → 2025-06-18 with initialize | legacy by default | opt-in `V20260728` mode, falls back to 2025-06-18 |
A stateless-only server would break Claude completely and Codex by default; Mosio serves both (RV: e2e tests drive
the mock agent in each mode).

## 2. ACP v1 in one page (SV spec d3ac0e6)
- Transport: stdio, newline-delimited JSON-RPC 2.0; stderr for logs. Remote (Streamable HTTP + WebSocket) is a
  Draft RFD.
- Stable client→agent: `initialize`, `authenticate`, `logout`, `session/{new,load,resume,list,delete,close,prompt,cancel,set_config_option}`
  (`set_mode` deprecated). Unstable: `session/fork`, `mcp/message` (MCP over ACP), `session/status|title|archive`.
- Agent→client: `session/update`, `session/request_permission`, `fs/{read,write}_text_file`, `terminal/*`, `elicitation/*`.
- Capabilities: `loadSession`, `promptCapabilities{image,audio,embeddedContext}`, `mcpCapabilities{http,sse}`,
  `sessionCapabilities{list,delete,resume,close,…}` (presence of `{}` = supported).
- Stop reasons: `end_turn | max_tokens | max_turn_requests | refusal | cancelled`.
- Usage: `usage_update {used, size, cost?}` stable; per-turn token counts in `PromptResponse.usage` unstable.
- No `session/set_model`: models are config options (`category: "model"`).

## 3. Provider capability matrix

| | claude-agent-acp 0.111.0 | codex-acp 2.11.0 | opencode 2.4.1 | goose 1.60.x | pi |
|---|---|---|---|---|---|
| ACP | adapter (Claude Agent SDK) | adapter (`codex app-server`) | native | native | none (third-party adapter) |
| protocolVersion | 1 — **RV** | 1 — **RV** | 1 (SV) | 1 (SV) | UNKNOWN |
| loadSession / resume / list / close | yes — **RV** | yes — **RV** | yes (SV) | yes / no / yes / yes (SV) | UNKNOWN |
| fork (unstable) | advertised — **RV** | advertised — **RV** | SV | handler only | UNKNOWN |
| MCP http / sse / acp | yes / yes / yes — **RV** | yes / no / yes — **RV** | yes / no / no | yes / no / no | — |
| auth methods advertised | none with `--hide-claude-auth` (**RV**); `session/new` without key → "Authentication required: Sign in with an API key or a Console account" (**RV**) | `api-key` (**RV**); `session/new` without key → "Authentication required" (**RV**) | terminal `opencode auth login` | agent `goose configure` | — |
| usage_update cost | yes (SV) | no cost (SV) | yes (SV) | no (SV) | — |
| prompt to a real model | **not run** (needs an API key and spend approval) | **not run** | not run | not run | — |

Reproduce: `mosio-agent probe codex|claude` (initialize) and `scripts/agent-provider-check.sh codex|claude` (host session
without credentials → `E_AUTH_REQUIRED`).

## 4. Authentication and commercial use (DOC; not legal advice)
- **Anthropic.** "Anthropic does not permit third-party developers to offer Claude.ai login into their own
  applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users"
  and developers "should use API key authentication through Claude Console or a supported cloud provider"
  (code.claude.com/docs/en/legal-and-compliance). Agent SDK use is under the Commercial Terms; "Claude Code" may not
  be used as a product name ("Claude Agent", "… Powered by Claude" are allowed).
  → Mosio passes only `ANTHROPIC_API_KEY` and runs claude-agent-acp with `--hide-claude-auth`. A hosted Mosio must
  not use consumer subscriptions. Written confirmation from Anthropic is needed before offering any subscription
  sign-in through the adapter.
- **OpenAI.** API keys are "the recommended default for automation"; "Sign in with ChatGPT" requires that
  "requests must originate from the user's local runtime or a remote runtime only that user controls" and that users
  can use their plan "without paying you" (openai.com/policies/sign-in-with-chatgpt-terms).
  → Mosio passes `CODEX_API_KEY`/`OPENAI_API_KEY` and sets `NO_BROWSER=1`; ChatGPT sign-in is out of scope for a
  hosted Mosio.
- Mosio never collects, stores or proxies provider credentials; they are read from the host environment by name
  and redacted from every log.

## 5. ACP-first vs direct provider SDKs
| | ACP-first (chosen) | Direct SDKs (Claude Agent SDK, Codex app-server) |
|---|---|---|
| Integrations to maintain | one client, providers are data | one per provider, different protocols |
| Language | any (Rust host) | Claude Agent SDK is TS/Python; Codex app-server is experimental JSON-RPC |
| Tools | MCP injected per session (`session/new.mcpServers`) | per-SDK tool APIs |
| Permissions, cancel, plans, usage | standard messages | per SDK |
| Risk | adapters lag provider features (exposed via `_meta`) | lock-in, licence of proprietary SDKs inside Mosio |

Not adopted, with reasons: the Rust ACP SDK (four majors in five months; ~10 methods needed), ACP v2 (Preview;
removes client `fs/*`). Adopted: `rmcp` 3.11 for MCP, because it negotiates both MCP generations in one server.
Re-evaluate the SDKs after ~3 months without a major release.

## 6. Interaction design
- **Zed** (ACP client): permission options Allow once / Deny / Always for this tool; per-hunk accept/reject.
- **Claude Code:** always-visible mode; plan approval ("Yes, ask before each edit" / "Keep planning").
- **Codex:** separates sandbox scope (what may be touched) from approval policy (when to ask).
Mosio adopts: selection-as-context chips, decision cards (refinement, storyboard, asset choice), plan card, explicit
per-action approval for project writes, proposals reviewed before they land.
