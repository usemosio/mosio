# Make your first video in 5 minutes

Start after you've [installed Mosio and connected your agent](install.md).
This example makes a five-second vertical video. Allow extra time if Mosio
still needs to download anything or your computer takes longer to render.

## Start a project

In a terminal, run these commands from a folder where you keep your videos.

```sh
mosio init my-first-video --width 720 --height 1280 --seconds 5
cd my-first-video
```

Mosio creates a starter scene and a file with project instructions for
your agent. Start Claude Code with `claude` or Codex with `codex` in
this folder. If you use Cursor, open the folder and start an agent chat.

## Ask for a video

Paste this into your agent.

> Make a five-second vertical promo for a coffee shop. Start with the
> words "Coffee is ready." End with "Open at 7 am." Use a warm cream
> background and dark brown text. Keep it silent and use only text and
> shapes. Use Mosio in this folder. Check the project and look at a
> still image from each scene. Fix anything that is cut off. Render
> locally to `out/coffee-promo.mp4` and tell me where the file is.

## Play the MP4

Open `out/coffee-promo.mp4` inside `my-first-video`. If the agent edited
the project but left the render to you, run these from the project folder.

```sh
mosio check .
mosio render . -o out/coffee-promo.mp4
```

To preview the project in Studio, run `mosio studio .` and open the
URL it prints in Chrome, Chromium or Edge. Keep the terminal running
while you work. You can ask the agent for a change, then render again
to update the MP4.

If a step fails, see [troubleshooting](troubleshooting.md).
