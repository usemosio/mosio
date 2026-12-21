# Troubleshoot common problems

Read the error code and the suggested `fix` in Mosio's output. You can
paste both into your agent and ask it to help.

## Chrome won't start

Run `mosio setup` if the browser download is missing. Then run
`mosio doctor` to check whether Chromium can start. On Linux, follow the
printed instructions if Chromium needs extra system libraries.

Chromium's sandbox limits what a scene can do on your computer. If you see
`W_NO_SANDBOX`, Mosio started without that protection. Use your normal
user account and avoid rendering projects you don't trust. On Ubuntu, if
`mosio doctor` gives you `E_BROWSER_SANDBOX_USERNS`, follow the
[AppArmor fix](../TROUBLESHOOTING.md#chromium-sandbox-blocked-by-apparmor-e_browser_sandbox_userns).
AppArmor is a Linux security feature that can block Chromium's sandbox.

## The MP4 is missing or the render stops

Open the project folder, the one with `mosio.json`, and run
`mosio check .`. Ask your agent to fix any errors it reports. If a file
is missing, check that it exists in the project and that the name is spelled
the same way in the scene and in `mosio.json`.

Check that you have free disk space. If the browser keeps crashing, try
one browser at a time.

```sh
mosio render . --workers 1 -o out/coffee-promo.mp4
```

See the [render error list](../TROUBLESHOOTING.md#rendering) for more fixes.

## The registry won't load

Try `mosio search "animated chart" --official`. It checks only the
official `@mosio` collection. If Mosio can't reach the main registry,
it automatically tries a copy on GitHub for `@mosio` and `@gfonts`.
`W_REGISTRY_MIRROR` tells you the copy is in use. Mosio also has a
GitHub fallback for the community directory. Individual publishers'
items hosted under their own `@handle` on Mosio aren't mirrored.

If both hosts are blocked, retry from a terminal with internet access.
Already saved recipe versions can still be read from inside their
project. See the [registry error list](../TROUBLESHOOTING.md#motion-registry-mosio-registry).

## Your agent can't connect

Start your agent inside the project folder. If you started it in your
home folder, close it and reopen it inside the project. If Mosio still
doesn't appear in the agent's tools, rerun the
[agent setup](install.md#connect-your-agent) and restart the agent.

For other errors, see the full [troubleshooting reference](../TROUBLESHOOTING.md).
