# Security model

Mosio is built for **one trusted user on their own machine**. This page says what that means, what Mosio contains,
and what it does not. It is not a hosted or multi-tenant security design, and nothing here should be read as one.

## Threat model

| Party | Trust | Why it matters |
|---|---|---|
| The user, their account, and the Mosio binaries and pinned toolchain | Trusted | Mosio runs with the user's own permissions. Anything that can run as that user can already do everything Mosio can. |
| **Project files**: HTML/CSS/JS scenes, shared scripts, glTF, Blender scenes, media, captions | Untrusted | Scenes are JavaScript that Chromium executes. Blender scenes and scripts are executable code. Media and captions are parsed by FFmpeg, libass and Mosio's own parsers. A project from a third party, or one an agent wrote, can be hostile. |
| **Agents** (model output, tool arguments, files an agent writes) | Untrusted | An agent can be wrong, manipulated by content it reads, or malicious. |
| **Providers** (the adapter processes that run an agent, such as an ACP adapter) | Untrusted | They are third-party programs that hold credentials and talk to the network. |
| Other websites in the user's browser | Untrusted | Any web page can try to reach `127.0.0.1` services. |
| Other local users and processes | Not defended against | See "Local services". |

Out of scope: protecting a machine from a hostile local user, kernel exploits, hardware side channels, supply-chain
attacks on the pinned binaries beyond hash checks, and any hosted or multi-user deployment.

## What is contained

**Rendering (`mosio`)**
- Chromium's own sandbox is on whenever it can start (auto mode, `MOSIO_SANDBOX` unset). When it cannot (running as root, AppArmor restricting user namespaces on Ubuntu 23.10+, an environment without user namespaces) mosio starts Chromium with `--no-sandbox`, warns with `W_NO_SANDBOX` and the reason, and reports `execution.browser.sandbox` as `"off (root)"`, `"off (apparmor)"` or `"off (userns)"`. Without the sandbox, a malicious page that exploits a Chromium bug runs as your user: run as a normal user for HTML you did not write. `MOSIO_SANDBOX=1` (or `--sandbox`) requires the sandbox and stops with the fix when it cannot start (`E_ROOT_SANDBOX` as root, `E_BROWSER_SANDBOX_USERNS` under AppArmor); the server images (Cloud Run, GPU, Hub) set it. `MOSIO_SANDBOX=0` (or `--no-sandbox`) is off on purpose, without the warning.
- A page can read only files declared in `mosio.json`, served by a loopback asset origin that accepts only GET and
  HEAD, never follows symlinks, never serves `.mosio/`, and answers only requests addressed to its own
  `127.0.0.1:<port>` (another `Host`, as a page using DNS rebinding sends, gets 421). Anything else is
  `E_UNDECLARED_READ`. Other network access is denied per page. Project symlinks are rejected (`E_SYMLINK`) on every load,
  a render's included, whether the file is linked or lies in a linked folder, so FFmpeg never follows one out of the
  project. Studio's preview copies of media read the same files only.
- The renderer environment holds no credentials: Chromium, FFmpeg and ffprobe get an allowlist of mosio's environment
  (path, home, locale, temporary folders, fonts, display and GPU driver settings), never the rest of it, so API keys
  and tokens in the user's shell stay out of reach of a hostile page or media file.
- Values of `mosio.json` that reach FFmpeg are numbers or names from a fixed list (`pix_fmt`, the x264 `preset`:
  `E_OUTPUT_FORMAT`); the project name becomes one file name under `out/`, and `out/` must not be a symlink.
- FFmpeg and Blender are started with explicit argument lists, never through a shell. Playlists and manifests are
  refused as media input.
- Every child process (Chromium, FFmpeg, Blender) dies with `mosio`, and temporary directories are private.
- Revision and cache files are written atomically under a project lock.

**Blender (external renderer)**
- A declarative scene (`*.blender.json`, `docs/3d/BLENDER-SCENES.md`) is data, not code: the host validates it and hands
  the driver an expanded plan, never the file's text. No field can hold Python, a module name or a path other than a
  declared, host-verified GLB, which is bound read-only into the sandbox. It always runs sandboxed (`"trust"` has no
  effect on it).
- A `.blend` file or scene script is code. Blender always starts with `--factory-startup` and `--disable-autoexec`,
  a cleared environment, no credentials and resource limits.
- **Default (`"trust": "sandboxed"`)**: Blender runs inside bubblewrap with no network, its own PID, IPC and user
  namespaces, no capabilities, and no nested user namespaces. It sees system directories and the Blender install
  read-only, only the scene's own directory (read-only), a private `/tmp` and `/home`, and one writable `out/`
  directory. If bubblewrap is missing, Mosio refuses with `E_BLENDER_UNTRUSTED`. It never falls back to running
  unsandboxed.
- **Opt-in (`"trust": "trusted"`)**: there is no sandbox. The script can do anything the `mosio` user can, including
  writing into the project and forging render metadata. Choose it only for code you wrote or reviewed. It is a
  per-render setting in `mosio.json`, so it appears in the project and in revisions.
- In both modes Mosio takes frames only from paths it derives itself, opens them without following symlinks, checks
  type and size, and copies the bytes into its own directory. Renderer output is treated as hints.

**Agent host (`mosio-agent`) and its jail**
- Scope: **local, single-user containment**. It keeps an agent inside its own session workspace on the user's machine.
- Providers run in bubblewrap by default, and the host refuses to start without it unless `--sandbox none` is given
  explicitly. The jail has no network and its own PID, IPC and UTS namespaces. It has a private home directory,
  an empty environment plus an allowlist, and it dies with the host.
- The jailed process can see and write only its session workspace (a copy of the project). It cannot see the real
  project, other sessions, the host's state directory or the user's home directory.
- Two exits are bridged into the jail: the host's MCP endpoint, authenticated by a per-session token, and an HTTP
  CONNECT proxy that tunnels only the provider's API host names. Each egress decision is journaled.
- Mosio tools that act on agent data (edit, preview, inspect, plan, render, diff) also run jailed, with only that
  workspace writable and no network. The host never runs revision operations on agent-controlled revision data.
- Agents do not write to the project. They produce **proposals**. A human approves a proposal by quoting its digest,
  and it is applied as one transaction under the project lock with per-file conflict checks. A failed apply rolls
  back. Project writes and exports to the project are asked every time and cannot be granted "always".
- The host reads agent-controlled paths one component at a time without following symlinks, so a symlink or swapped
  directory inside a workspace cannot redirect the host.
- Credentials are passed to providers by name from the host's environment. They are never stored and are redacted
  from logs and journals. The UI renders agent text as sanitised markdown with no raw HTML.

**Known gaps in the agent jail.** No cgroup limits, no seccomp profile, no explicit capability drop for providers,
and the session keyring is inherited. The egress allowlist is by host name and includes hosts that can carry data out
(the npm registry, for adapters started through `npx`). The MCP bridge exposes the host's API port to the jail,
protected by the session token. A provider's private home persists across restarts of the same session. This is not
a boundary against kernel exploits or against a determined attacker on shared infrastructure.

## What is not contained

- **WebGL and WebGPU lower isolation.** Chromium is started with `--enable-unsafe-swiftshader` for software WebGL
  (and `--enable-unsafe-webgpu` for the WebGPU profile). Chromium documents these flags as acceptable for trusted
  content only. Treat third-party compositions as untrusted and render them in an isolated environment.
- **No resource limits for scenes.** A composition can burn CPU, memory and disk until a timeout stops it. There is
  no cgroup limit around Chromium, FFmpeg or Blender. For Blender only the timeout bounds runtime.
- **FFmpeg and libass parse project media as the user**, without an extra sandbox. Run unknown media in a disposable
  environment.
- **No kernel boundary.** There is no VM or gVisor layer. Do not run other people's projects on shared infrastructure.
- **GPU profiles** are untested and drop the software-rendering flags (`renderer.webgl: "gpu"` and so on). Do not
  use them with untrusted content.
- **Licences and distribution** are separate from security. See [`DEPENDENCIES.md`](DEPENDENCIES.md).

## Browser site isolation (previews)

Live previews run compositions as web pages inside a browser. Mosio gives every project, and every scene document, its
own `*.localhost` site and puts it in a sandboxed iframe with a restrictive Content-Security-Policy, no camera,
microphone or other permissions, and no referrer. A watchdog marks a hung document and rebuilds it.

That is only a security boundary when the browser runs each site in its own process. **Open anything that shows
compositions in full Chromium with site isolation on** (Chrome, Chromium, Edge, or a Chromium-based shell).
`chrome-headless-shell` has no site isolation: a composition with an infinite loop freezes the host page there.
Firefox and WebKit are not verified. The Player cannot detect the browser mode, so this is a deployment rule. The
preview isolation is still a development-grade protection: a hostile composition can burn CPU, open popups in some
modes, and message its own preview origin.

The renderer itself uses `chrome-headless-shell`. That is fine for batch rendering under the rules above, and it is
not the browser to use for interactive previews of untrusted compositions.

## Local services (HTTP and WebSocket hosts)

All hosts bind to loopback (`127.0.0.1`) only. Do not expose them on a network. The one supported exception is the Studio host's explicit remote mode behind a TLS reverse proxy with a login (see [studio/REMOTE.md](studio/REMOTE.md)).

| Host | Protection | Not protected |
|---|---|---|
| Sync remote (`mosio remote serve`) | Without `--token` it may listen on loopback only, and answers only Host `127.0.0.1`, `localhost` or `[::1]` with its port (DNS rebinding gets 421). With `--token` every request needs the bearer token. Either way a request with `Origin` or `Sec-Fetch-*` (a web page) is refused with 403. | Any local process (without a token), or one that can read the token. |
| Sync client (`push`, `fetch`, `pull`) | `MOSIO_REMOTE_TOKEN` goes only to a host the user chose (typed in `remote add` or `clone`, loopback, `MOSIO_REMOTE_TOKEN_HOST`, or a yes in a terminal), never just because a project's `.mosio/remotes.json` names it. Credentials-file entries are per host. | A host the user chose that is itself hostile. |
| Agent host (`mosio-agent serve`) | Per-process random host token on every `/api` call (Bearer header, or `?token=` for WebSockets and media), compared in constant time. Allowed Origin list (default: the host itself and the dev UI ports 5180 and 5181). The MCP endpoint uses a separate per-session token, refuses any request with an `Origin` header, and limits bodies to 1 MiB. The built UI is served with a strict CSP. The token is printed once, or written to `--token-file` with mode 0600. | Any local process that can read the token (stdout, the token file, process arguments of whoever started it). |
| SDK local bridge (`@mosio/runtime` Node bridge) | Per-process random token in the WebSocket subprotocol, Origin allowlist, `Host` check, serialised per-project operations, preview origins that serve only declared files and reject foreign `Host` headers. Exports and stills are served under unguessable ids. | Any local process that obtains the token. The token is printed on stdout when the bridge starts. |

None of these hosts is meant for more than one user per machine. If another user can run code on the same machine,
they can reach the loopback ports. Do not run Mosio services on a shared host.

### Source editing through the bridge (`files.write`)
A holder of the bridge token can author scene HTML, CSS and JS (and update the params of a recipe project) through `files.write`.
That code runs in the isolated preview origin and in the Core's render browser, under the same read allowlist as any scene, so the
token is worth more than when it could only change text and styles: keep it per process, keep the Origin allowlist, and do not
share a bridge between users. The write is done by the Core under the project lock, confined to `scenes/`, `shared/` and `assets/`
text files, with no symlink followed and a mandatory base. The project directory must not be writable by untrusted local users
(a directory swapped for a link between two Core calls is out of scope, as for every other Core write).

## Reporting

Report vulnerabilities privately, as described in [`SECURITY.md`](../SECURITY.md) at the repository root. Do not open a public issue for them.
