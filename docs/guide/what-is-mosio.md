# What Mosio is

Mosio turns a video project on your computer into an MP4. Tell your AI agent
what you want to see. The agent writes and edits the scenes. Mosio draws the
frames and saves them as a video. This last step is called rendering.

- **The CLI** is the `mosio` command you run in a terminal. It creates,
  checks and renders projects. Your agent can use it too.
- **Agent skills** are folders of instructions and examples that teach
  your agent how to use Mosio. They can also include scripts. The
  [registry](registry.md) is a catalog of extras you can install.
- **Studio** opens the same project in your browser. Watch a preview, move
  along the timeline or leave a note on a frame. With your agent connected to
  that project, you can point to something in Studio and ask the agent to
  change it. See the [Studio guide](../STUDIO.md).
- **Mosio Cloud** is an optional online service for tasks such as making
  voice-overs, rendering online and sharing a review link. People can leave
  comments on specific frames, and you can bring them back to your project
  as notes. See [Mosio Cloud](https://mosio.me/) and the
  [Cloud quickstart](../QUICKSTART-CLOUD.md).

A project is a folder. The `mosio.json` file lists its scenes and video
settings. Each scene has an HTML file that describes what appears on screen.
Keep your agent and Studio in the same project so you can see what the agent
changes. You can make and render a video locally without a Mosio Cloud account.

[Install Mosio and connect your agent](install.md).
