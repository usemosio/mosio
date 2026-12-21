# Embedding the Agent panel in Studio

## Run the host
```sh
cargo build --release --locked -p mosio -p mosio-agent
MOSIO_BIN=target/release/mosio target/release/mosio-agent serve path/to/project --port 7421 --token-file .agent-token
# optional: --ui-dir apps/agent-playground/dist   (serve a built UI from the host, same origin)
# optional: --policy policy.json                  (see Policy in crates/mosio-agent/src/permission.rs)
# containment: bubblewrap is required (apt install bubblewrap); --sandbox none only on a trusted dev machine
# state: $XDG_STATE_HOME/mosio/agent (override with MOSIO_AGENT_STATE); never inside the project
```
Provider credentials come from the host environment (`ANTHROPIC_API_KEY`, `CODEX_API_KEY`/`OPENAI_API_KEY`) and are
never sent to the UI. `mosio-agent providers` lists what can run here; `mosio-agent probe codex` checks the ACP
handshake without credentials.

## Use the panel
```tsx
import "@mosio/agent-react/styles.css";          // after @import "tailwindcss"; same tokens as @mosio/player-react
import { HttpAgentHost } from "@mosio/agent-protocol";
import { AgentPanel, fromMosioPlayer } from "@mosio/agent-react";

const host = new HttpAgentHost({ baseUrl: "http://127.0.0.1:7421", token });   // or same-origin behind a proxy
const context = fromMosioPlayer(player, { fps: project.fps });                   // SDK/Player MosioPlayer

<AgentPanel
  host={host}
  contextSource={context}
  defaultProvider="claude"
  onOpenArtifact={(a) => openWorkspaceTab(a)}       // storyboard → <StoryboardBoard/> in the centre panel
  onPreviewOption={(a, option) => player.seek(…)}    // "Preview in player"
  onOpenHistory={(p) => openHistory(p.revision)}     // "Open in History"
  onCollapse={() => dock.collapse("agent")}
/>
```
- The panel is 336 px wide and fills its container's height (Wonder "Agent Panel").
- Approving a proposal sends its content `digest` (`host.decideProposal(id, "approve", proposal.digest)`); the
  host refuses any other content. `permission.requested` carries `requested_at_ms` and `expires_at_ms`.
- Controlled sessions: pass `sessionId` + `onSessionChange`. Uncontrolled: it opens the latest session or creates
  one with `defaultProvider`.
- Lower-level parts are exported for other layouts: `ConversationThread`, `AgentComposer`, `ToolCallCard`,
  `PlanCard`, `PermissionRequest`, `RevisionProposal`, `ArtifactCard`, `StoryboardArtifact`, `StoryboardBoard`,
  `ErrorRecovery`, `UsageIndicator`, `SessionSwitcher`, hooks `useAgentSession` / `useSessions`.

## Contracts with other components
| Contract | Owner | How the agent runtime uses it |
|---|---|---|
| `mosio.selection/1` | SDK/Player | `PlayerContextSource` (`fromMosioPlayer` is duck-typed: `interaction.context()`, optional `store.subscribe`) → validated again by the host (`context.rs`) |
| Core CLI JSON | Core | the only way the host reads or changes a project (`tools.rs`, `proposals.rs`) |
| Native Media, 3D | other components | declared as integrations with status `unavailable` in `get_capabilities`; no tool is exposed until they land |

## Workspace notes
- The npm workspace root (`package.json` with `packages/*`, `apps/*`) is shared with the SDK/Player and Native Media
  packages; pins match the SDK's. Agent tooling uses its own files (`tsconfig.agent.json`,
  `vitest.agent.config.ts`, `playwright.agent.config.ts`).
- Dev ports: agent playground 5180, agent showcase 5181, browser-test host 7431 (SDK playground uses 5173).
