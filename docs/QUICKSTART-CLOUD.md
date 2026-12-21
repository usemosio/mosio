# Quickstart: a local video with your own agent, then Mosio Cloud

You make the video on your machine with the Mosio CLI and your own agent (Claude Code or Codex). Mosio Cloud adds what
a laptop cannot: voices, a workspace where your renders land (Video list and Studio), a review link people comment on, and the comments
coming back to your agent as notes. The hosted Hub is retired; `mosio remote serve --hub` still lets you run your own.

The steps below were written against Linux (Ubuntu 24.04). macOS and Windows use the same commands; their npm packages
pass the clean-install proofs in CI (`.github/workflows/npm-package.yml`), and the differences are listed per step.

| | Mosio Cloud |
|---|---|
| Issuer | `https://app.mosio.me/api/auth` (the default) |
| Cloud REST API | `https://app.mosio.me/v1` |
| Cloud MCP | `https://mcp.mosio.me/mcp` (the default for the default issuer) |
| Dashboard | `https://app.mosio.me` |

To use another issuer (for example your own Cloud), set it **before** step 2, in the shell you install and work from:

```sh
export MOSIO_ISSUER=<your issuer URL>      # macOS, Linux
$env:MOSIO_ISSUER = "<your issuer URL>"     # Windows PowerShell
```

## 0. What you need

- Claude Code or Codex installed (`claude --version`, `codex --version`).
- Linux: x86-64 with glibc (Debian 13, Ubuntu 24.04 or similar), as a **normal user**: `mosio` refuses root.
- macOS 13.3 or newer (Apple silicon or Intel). Windows 10 or 11, x64, PowerShell.
- A Mosio Cloud account (sign up in the dashboard). An account whose email is not verified yet can sign in and use everything here; the
  dashboard only shows a "Cek email kamu untuk verifikasi" banner. Sign-in is limited to 3 tries per 10 s per address:
  a refused sign-in (HTTP 429) works again a few seconds later.

## 1. Install the CLI

```sh
curl -fsSL https://mosio.me/install | sh    # Linux, macOS; Windows PowerShell: irm https://mosio.me/install.ps1 | iex
export PATH="$HOME/.local/bin:$PATH"        # only if the script said ~/.local/bin is not on your PATH
mosio doctor                                # every check must be ok
```

The script installs the native binary (no Node) and runs `mosio setup`, which downloads the pinned Chromium, FFmpeg,
fonts and scene libraries (GSAP, three.js, ...) once. With Node 22.12 or newer you can use npm instead:
`npm i -g @usemosio/cli`, then `mosio setup` and `mosio doctor`.

`mosio setup` is about 205 MB into `~/.local/share/mosio/home` (Windows: under your profile) and checks every file
against `toolchain.lock.json`. A download that is cut off (an agent shell that times out after about 2 minutes) resumes where it stopped when you run `mosio setup` again; `mosio mcp install` runs `mosio setup` itself when the toolchain is missing.

**Ubuntu 23.10 and newer:** nothing to do: the Chromium sandbox is off by default. Only if you turn it on (`MOSIO_SANDBOX=1`) does `mosio doctor` fail `chrome.sandbox_userns` (`E_BROWSER_SANDBOX_USERNS`) until you load an AppArmor profile. Details:
[TROUBLESHOOTING.md](TROUBLESHOOTING.md#chromium-sandbox-blocked-by-apparmor-e_browser_sandbox_userns).

## 2. Connect your agent: `mosio mcp install`

```sh
mosio mcp install
```

For each agent CLI it finds, this writes two MCP servers and the Mosio skills:

| | Claude Code | Codex |
|---|---|---|
| `mosio` (local, stdio: projects, check, stills, render, registry, notes) | `~/.claude.json` | `~/.codex/config.toml` |
| `mosio-cloud` (remote: voices, brands, plans, social, cloud renders) | same file, `{"type":"http","url":".../mcp"}` | same file, `url = ".../mcp"` |
| Skills `mosio-engine`, `mosio-media`, `mosio-review`, ... | `~/.claude/skills/mosio-*` | `~/.agents/skills/mosio-*` |

Windows: the same files under `%USERPROFILE%`. Check it:

```sh
mkdir -p ~/videos/promo && cd ~/videos/promo      # Windows: mkdir $HOME\videos\promo; cd $HOME\videos\promo
claude mcp list                                   # mosio: ✔ Connected; mosio-cloud: ! Needs authentication
codex mcp list                                    # mosio-cloud: Not logged in, until you sign it in
```

Start the agent **inside a project directory** (an empty one for a new video). Started in your home directory or
another folder that is not a project, the local server lists only `get_project`, which says why (`usable: false`).

The cloud tools (`render_composition`, `list_media`, notes, ...) are the `mosio-cloud` server's; the local `mosio`
server has none of them. The `mosio-cloud` server is signed in by the agent itself, with OAuth in the browser: `/mcp` → `mosio-cloud` →
Authenticate in Claude Code, `codex mcp login mosio-cloud` in Codex (it prints a link; approve it in the browser and
`codex mcp list` then shows `Auth: OAuth`). No token is written into these files.

## 3. Sign in: `mosio login`

One command signs the CLI in:

```sh
mosio login
```

(Another Cloud: `MOSIO_ISSUER=<its issuer> mosio login`. `--hub` still works for one release and prints `W_HUB_RETIRED`. The resource defaults to the Cloud MCP
URL and the scopes to `videos:read videos:create`; CLI 0.1.0-next.1 and older need
`--resource <Cloud MCP URL> --scope "openid profile email offline_access videos:read videos:create"` spelled out.)

It prints a code and a link on stderr. Open the link in any browser (another device is fine), sign in or sign up,
pick the workspace and approve. The command then prints `{ok: true, account, scope, hub}`. The token is kept in the
CLI's credentials file (mode 0600) and refreshed by itself; it is never printed.

```sh
mosio whoami
```

To put a local photo, clip or sound into the workspace's media library for a cloud composition, use
`mosio media upload FILE --wait`; it prints the file's `path` (`assets/media/upl_….mp4`) to write as its `src`.

The same login is what `mosio render --share` and `--cloud` use (section 6). A login that waits a long time for approval slows its polling when the Cloud rate-limits it
and still finishes (from #360 on; before that it could fail with `E_LOGIN_TOKEN (HTTP 429)`: run it again).

## 4. Make the video locally with the agent

In `~/videos/promo`, ask your agent for the video, for example *"Bikin video promo 5 detik kedai kopi, 9:16, ada
voice-over"*. What it does, through the `mosio` server and the CLI (the same steps by hand are shown):

1. Creates the project: MCP `create_project` (`name`, `brief`, `width`, `height`, `scenes`), or `mosio init .`.
2. Takes a recipe and scenes from the registry: `mosio add kinetic-type` (a recipe: pinned in `mosio.json`, its guide
   returned, its example copied to `reference/`), `mosio add icon-coffee --duration 2.5s` (a scene). Search with
   `mosio registry search coffee` or `mosio registry search promo --type recipe`.
3. Writes the scenes (`write_file`, `edit_file`), then `check` and `stills` to look at them.
4. Renders locally: MCP `render`, or

```sh
mosio check .
mosio render .                  # writes out/<name>.mp4
```

Keep render output in `out/` (the default, or `-o out/promo.mp4`). A file such as `-o promo.mp4` written into the
project root counts as an uncommitted change, and `mosio notes pull-review` (step 6) then stops with `E_NOTES_DIRTY`.

## 5. Voice-over from Mosio Cloud

A workspace owner or admin first saves a voice provider key (Gemini or ElevenLabs) in the dashboard, **Settings**.
Without one, `list_voices` says so and links there. Then the agent, through `mosio-cloud`:

1. `list_voices` → providers, models and voices (for example ElevenLabs `eleven_flash_v2_5`, the fast and cheap one).
2. `create_voiceover {"text": "Kopi pagi, semangat sepanjang hari.", "provider": "elevenlabs", "model":
   "eleven_flash_v2_5", "voice": "<voice id>"}` → a media id, the phrase timings, and `audio_url`.
3. Downloads `audio_url` (a signed link, valid for an hour) into the project, for example `assets/audio/vo.mp3`, and
   declares it in `mosio.json`: the path in `assets`, and an `audio` entry
   `{"id": "vo", "src": "assets/audio/vo.mp3", "start_frame": 6, "gain_db": 0}`. A file that is only in `audio` is
   `E_UNDECLARED_ASSET`.
4. `mosio check .` and `mosio render .` again.

## 6. Share: render, link, review

```sh
mosio render . --share            # render here, then upload the project and the MP4 to your workspace (no credits)
mosio render . --cloud --draft    # or render in Mosio Cloud (credits); -o draft.mp4 also downloads it
```

Either command prints one JSON document and ends with two lines on stderr:

- `Studio: https://app.mosio.me/...`: the video in Studio, in your workspace's Video list;
- `Review link (for your client): https://app.mosio.me/...`: a page where anyone with the link watches and comments on a frame.

The project remembers its cloud video in `.mosio/cloud.json`: render and share again and the same video gets a new
version (`--new` makes another one). `--cloud` waits for the render (`--timeout MIN`, default 30). The old
`mosio render --hub` prints `W_HUB_RETIRED` and does `--cloud`.

Send the review link to the reviewer. Their comments are review notes of the cloud project (Studio, or the MCP
`list_review_notes`). Notes from a review link of a self-hosted Hub:

```sh
mosio notes pull-review . --hub <your Hub URL> --render <job>
mosio notes list .
```

Each comment becomes a human note on its frame and scene; a second pull adds nothing. The agent sees them with the MCP
`list_review_notes` and `get_review_note`, fixes the scenes, answers with `reply_review_note` and closes them with `resolve_review_note`, then
renders again (step 4 or 6).
