# Install Mosio and connect your agent

## Install the command

Mosio runs on Linux x86-64 (Debian 13, Ubuntu 24.04 or similar), macOS 13.3 or
newer (Apple silicon or Intel), and Windows x64. Use your normal user account.
Pick one of these and run it in a terminal.

On Linux or macOS:

```sh
curl -fsSL https://mosio.me/install | sh
```

On Windows, in PowerShell:

```powershell
irm https://mosio.me/install.ps1 | iex
```

These scripts need no Node.js. They download Mosio, check it, put the `mosio`
command on your PATH and run `mosio setup`. On Linux and macOS the command goes
into `~/.local/bin`; if that folder is not on your PATH yet, the script prints
the line that adds it. On Windows it puts Mosio first on your user PATH, for
this window and new ones.

Or, with Node.js 22.12 or newer (check with `node --version`), on any of the
three:

```sh
npm install -g @usemosio/cli
mosio setup
```

npm is the package installer that comes with Node.js. Then check:

```sh
mosio --version
mosio doctor
```

`mosio setup` downloads Chromium to draw frames, FFmpeg to save the video, and
the fonts and libraries Mosio uses. The first download can take a few minutes.
If `mosio doctor` reports a failed or blocked check, read its message and
follow the fix it prints. On a bare Linux this is usually one
`sudo apt-get install` line for the system libraries Chromium needs. See
[troubleshooting](troubleshooting.md) if you get stuck.

## Connect your agent

Install and sign in to your usual agent first. Then run this in your terminal.

```sh
mosio mcp install --no-cloud
```

MCP is how an agent calls another app's tools. This command connects the local
Mosio tools to Claude Code, Codex, Cursor and Antigravity when Mosio finds
them. It also copies the bundled Mosio skills: into `~/.claude/skills/` for
Claude Code (Cursor reads them there too), and into `~/.agents/skills/` for
Codex and Antigravity.

To connect just one agent, use `--client`. For example:

```sh
mosio mcp install --client codex --no-cloud
```

The other client names are `claude`, `cursor` and `antigravity`. Omit `--no-cloud` if
you also want the Mosio Cloud tools. See the
[Cloud quickstart](../QUICKSTART-CLOUD.md) for sign-in.

To keep the skills in one video project instead, use `--scope project`: they
go into the project's `.claude/skills/` and `.agents/skills/`. When Cursor is
the only agent Mosio finds, no skills are copied: copy the whole `mosio-*`
folders from Mosio's [skills folder](../../skills/) into your project's
`.cursor/skills/` yourself.

Restart your agent in a Mosio project folder. If you need a project, use
[the first video guide](first-video.md#start-a-project). To check the
connection, ask your agent "Use the local Mosio tools to tell me this
project's name."
In Claude Code you can also type `/mcp` to check the `mosio` connection.
For another agent that supports MCP, see
[how to start the local Mosio server](../MCP.md#run-it-yourself).

## Update

Run the same install command again (the `curl` or `irm` line), or with npm:

```sh
npm install -g @usemosio/cli@latest
mosio setup
```

Then:

```sh
mosio doctor
mosio mcp install --no-cloud
```

Use the same agent options you used when you installed. Run the last
command without `--no-cloud` if you use the Cloud tools. It refreshes
the skills it installed. If you copied skills by hand, update
those folders from the new version yourself. Restart your agent.

## Uninstall

Remove the agent connection while the CLI is still installed.

```sh
mosio mcp uninstall
npm uninstall -g @usemosio/cli
```

If you used the install script instead of npm, delete what it made in place
of the `npm uninstall` line: on Linux and macOS `~/.local/bin/mosio`,
`~/.local/bin/mosio-agent` and `~/.local/share/mosio/kit`; on Windows
`%LOCALAPPDATA%\mosio\kit`, and its `kit\bin` entry in your user PATH.

If you installed for a particular client or project, use the same
`--client` or `--scope` options with `mosio mcp uninstall`.
Remove any skill folders you copied by hand. For skills installed from
the registry, use [`mosio remove`](registry.md#update-or-remove-an-item)
before uninstalling the CLI.

For other install methods, see [Install and run from source](../INSTALL.md).
