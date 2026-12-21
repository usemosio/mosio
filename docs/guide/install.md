# Install Mosio and connect your agent

## Install the command

You need Node.js 22.12 or newer. Check with `node --version`. Mosio's npm
package supports Linux x86-64 (Debian 13 or similar), macOS 13.3 or newer
(Apple silicon or Intel), and Windows x64. Use your normal user account.

Run these in a terminal. On Windows, use PowerShell.

```sh
npm install -g @usemosio/cli
mosio --version
mosio setup
mosio doctor
```

npm is the package installer that comes with Node.js. `mosio setup` downloads
Chromium to draw frames, FFmpeg to save the video, and the fonts and libraries
Mosio uses. The first download can take a few minutes. If `mosio doctor`
reports a failed or blocked check, read its message and follow the fix it
prints. See [troubleshooting](troubleshooting.md) if you get stuck.

## Connect your agent

Install and sign in to your usual agent first. Then run this in your terminal.

```sh
mosio mcp install --no-cloud
```

MCP is how an agent calls another app's tools. This command connects the local
Mosio tools to Claude Code, Codex and Cursor when Mosio finds them. It also
copies the bundled Mosio skills into `~/.claude/skills/` for Claude Code.

To connect just one agent, use `--client`. For example:

```sh
mosio mcp install --client codex --no-cloud
```

The other client names are `claude` and `cursor`. Omit `--no-cloud` if
you also want the Mosio Cloud tools. See the
[Cloud quickstart](../QUICKSTART-CLOUD.md) for sign-in.

For Codex or Cursor, the connection is enough to start. To add the bundled
skills by hand, copy whole `mosio-*` folders from Mosio's
[skills folder](../../skills/) into your video project. Use `.agents/skills/`
for Codex or `.cursor/skills/` for Cursor. Each copied folder keeps its
`SKILL.md` and any scripts or examples next to it. See
[Codex skills](https://learn.chatgpt.com/docs/build-skills#where-codex-loads-local-skills).

Restart your agent in a Mosio project folder. If you need a project, use
[the first video guide](first-video.md#start-a-project). To check the
connection, ask your agent "Use the local Mosio tools to tell me this
project's name."
In Claude Code you can also type `/mcp` to check the `mosio` connection.
For another agent that supports MCP, see
[how to start the local Mosio server](../MCP.md#run-it-yourself).

## Update

```sh
npm install -g @usemosio/cli@latest
mosio setup
mosio doctor
mosio mcp install --no-cloud
```

Use the same agent options you used when you installed. Run the last
command without `--no-cloud` if you use the Cloud tools. It refreshes
the Claude Code skills it installed. If you copied skills by hand, update
those folders from the new version yourself. Restart your agent.

## Uninstall

Remove the agent connection while the CLI is still installed.

```sh
mosio mcp uninstall
npm uninstall -g @usemosio/cli
```

If you installed for a particular client or project, use the same
`--client` or `--scope` options with `mosio mcp uninstall`.
Remove any skill folders you copied by hand. For skills installed from
the registry, use [`mosio remove`](registry.md#update-or-remove-an-item)
before uninstalling the CLI.

For other install methods, see [Install and run from source](../INSTALL.md).
