# @usemosio/cli

The `mosio` command: make, preview and render videos from HTML scenes, from your terminal or through your own agent
(Claude Code, Codex, Cursor, Antigravity). Website and changelog: https://mosio.me

```sh
npm i -g @usemosio/cli
mosio init my-video                 # a project with one starter scene (scenes/main.html)
mosio render my-video               # my-video/out/my-video.mp4; the first render downloads the toolchain once
mosio studio my-video               # open it in Studio on this machine: play, edit, review
mosio mcp install                   # let Claude Code, Codex, Cursor and Antigravity drive Mosio
```

Runs on **Linux x86-64** (glibc), **macOS** (Apple silicon and Intel) and **Windows x64**. Node 22.12 or newer.
As root (agent sandboxes, Docker) Chromium cannot use its own sandbox, so `mosio` starts it with `--no-sandbox` and
warns `W_NO_SANDBOX`; run as a normal user to keep the sandbox.

**First run.** The first command that needs the browser (`render`, `preview`, `studio`, ...) downloads the pinned
toolchain into `$MOSIO_HOME`: Chromium (chrome-headless-shell), a static FFmpeg and ffprobe, the Inter and Noto Color
Emoji fonts (Linux, skipped when the system has one) and the scene libraries, about 200 MB, checked against the SHA-256 in `toolchain.lock.json`. It happens
once and takes under a minute on a good connection. `mosio setup` does it up front; `mosio doctor` checks what is
installed and says how to fix what is missing, even before anything is downloaded. `MOSIO_NO_FETCH=1` turns the automatic download off.

**Linux system libraries.** Chromium needs a few shared libraries that a minimal system or container may lack.
`mosio setup` and `mosio doctor` list the missing ones with the install command for apt, dnf and apk. On Debian or
Ubuntu that is:

```sh
sudo apt-get install -y --no-install-recommends libglib2.0-0 libnspr4 libnss3 libatk1.0-0 libatk-bridge2.0-0 \
  libdbus-1-3 libx11-6 libxcomposite1 libxdamage1 libxext6 libxfixes3 libxrandr2 libgbm1 libexpat1 libxcb1 \
  libxkbcommon0 libasound2 libatspi2.0-0
```

## Answers

Every command answers with one JSON document on stdout (exit 0 ok, 1 not ok, 2 error); progress goes to stderr.
An error has `code`, `error` and, where there is one, `fix`. A render's video file is `output` in its answer.
`mosio <command> --help` lists the arguments and examples of each command.

## Mosio Cloud (optional)

Everything above works offline and without an account. With one:

```sh
mosio login                          # approve in any browser with the code it prints; agents/CI: set MOSIO_API_KEY
mosio render my-video --share        # render here, put the video in your workspace, print the Studio and review links
mosio render my-video --cloud        # render in Mosio Cloud instead (uses credits)
```

## Agents

`mosio mcp install` adds a `mosio` server (this CLI over MCP, stdio) and a `mosio-cloud` server
(`https://mcp.mosio.me/mcp`, which signs in on first use) to every client it finds: Claude Code, Codex, Cursor and
Antigravity. `--client claude|codex|cursor|antigravity` picks one; `--dry-run` shows what would change. Restart the
client afterwards. In ChatGPT or Claude on the web, add `https://mcp.mosio.me/mcp` as a connector instead.

## Error reports

Released binaries send a report when Mosio itself fails (a crash or an internal error): the error code, the command,
the version and the OS, never your files, paths or error text. Turn it off with `MOSIO_TELEMETRY=off` or
`DO_NOT_TRACK=1`. What is sent, when, and how it is scrubbed:
`docs/TELEMETRY.md` in the installed package (`$(npm root -g)/@usemosio/cli/docs/TELEMETRY.md`).

## What is in the package

`@usemosio/cli` is a small launcher that finds and runs the native binary of your platform package
(`@usemosio/cli-linux-x64`, `-darwin-arm64`, `-darwin-x64` or `-win32-x64`, an optional dependency). That package
carries `mosio`, `mosio-agent`, `toolchain.lock.json`, the agent skills and the built Studio. The toolchain is not in
the package: it is downloaded on first use, as above.
