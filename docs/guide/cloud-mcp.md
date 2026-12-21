# Connect Mosio Cloud to your AI

You can make videos by chatting with an AI assistant. For that, the assistant
needs to reach your Mosio Cloud account. This page shows how to connect it,
and what you can ask for once it is connected.

Some words first:

- **MCP** is how an AI assistant calls another app's tools. Mosio Cloud has an
  MCP server. It is the address the assistant talks to.
- A **connector** is the name Claude and ChatGPT give to an MCP server you add.
- The **Mosio plugin** is the connector plus Mosio's skills: notes that teach
  the assistant how to plan, write and check a video. Use the plugin where your
  assistant has one. A connector alone works too; then the assistant reads the
  same rules from the server.
- **OAuth** is the safe sign-in used here. You sign in on the Mosio website and
  approve the connection. Your assistant never sees your password.

The Mosio Cloud address is `https://mcp.mosio.me/mcp`. The dashboard shows the
same address and the steps for your assistant in **Pengaturan > Aplikasi
terhubung** (Settings > Connected apps).

This page is about the **cloud** tools. To connect only the local tools that
work on your own computer, see [Install Mosio and connect your
agent](install.md) (`mosio mcp install --no-cloud`).

## Claude.ai (web or desktop)

With the plugin:

1. In Claude, open **Customize > Plugins**, find Mosio and install it.
2. On the plugin's **Connectors** tab, connect Mosio.
3. A Mosio page opens. Sign in, or sign up, pick the workspace the assistant
   may use, read the permission list and allow it.

If Mosio is not in the plugin list, add the connector instead:

1. In the dashboard, open **Pengaturan > Aplikasi terhubung**, pick Claude and
   open **Detail teknis**. Its button **Tambah connector ke Claude** opens
   Claude's "Add custom connector" form with the name and address filled in.
2. Or add it yourself: in Claude's connector settings choose **Add custom
   connector** and paste `https://mcp.mosio.me/mcp`. No client ID or secret is
   needed.
3. Choose to connect, then sign in and allow it as above.

Start a new chat and ask for a video.

## ChatGPT

With the plugin, in the ChatGPT desktop app (Codex): open the **Plugins** tab,
find Mosio, open it and press **+**. When it asks, connect the MCP server and
sign in to Mosio. Then open a new chat and ask it to use the plugin.

With a connector, in ChatGPT:

1. Open **Settings > Apps & Connectors** and create a new connector.
2. Paste `https://mcp.mosio.me/mcp`. Choose OAuth for sign-in. Leave the client
   ID and secret empty: ChatGPT registers itself.
3. Sign in to Mosio, pick the workspace, and allow it.
4. Start a new chat and ask for a video.

The ChatGPT screens change often and can depend on your plan. If you don't see
these names, look for the place to add an app or connector by URL.

## Claude Code, Codex and Cursor

These are AI agents that run in a terminal or your code editor. There are two
ways in.

**The Mosio CLI** (local tools that render on your computer, plus the cloud
tools). Install the Mosio command first (see [install](install.md)). Then run:

```sh
mosio mcp install
```

Without `--no-cloud`, this adds two connections: the local `mosio` tools and
the online `mosio-cloud` tools. It does not write any password or token into
your settings.

Then sign in once:

- **Claude Code:** type `/mcp`, choose `mosio-cloud`, then choose Authenticate.
- **Codex:** run `codex mcp login mosio-cloud` and approve the link in your
  browser.
- **Cursor:** sign in to `mosio-cloud` when Cursor asks.

**Cloud only** (nothing installed on your computer). The plugin brings the
cloud tools and the skills:

- **Claude Code:**

  ```
  /plugin marketplace add usemosio/plugin
  /plugin install mosio@mosio
  ```

  Then type `/mcp`, choose `mosio`, sign in to Mosio, and start with
  `/mosio:video`.
- **Codex CLI:** type `/plugins`, pick Mosio, install it and sign in. Start a
  new session so its skills are read.
- **Cursor**, or any other client that supports MCP: add the connector by
  hand. This gives the cloud tools without the plugin's skills; the
  assistant reads the rules from the server instead. In Cursor, the **Add to
  Cursor** button in the [README](../../README.md#ways-to-use-it) does it in
  one click, or add an entry under `mcpServers` in `~/.cursor/mcp.json`:
  `"mosio-cloud": {"url": "https://mcp.mosio.me/mcp"}`. In Claude Code without
  the plugin: `claude mcp add --transport http mosio-cloud https://mcp.mosio.me/mcp`.
  Then sign in when the client asks.

Steps and checks are in the [Cloud quickstart](../QUICKSTART-CLOUD.md). Keep
your agent open in a project folder. See [your first video](first-video.md).

If your tool can't use OAuth, make an API key in **Pengaturan > API key** and
send it in the `x-api-key` header. Claude and ChatGPT don't need one.

## What you can ask for

Talk normally. Your assistant picks the tools. For example:

- "Make a 20-second vertical promo for my coffee shop, with a voice-over."
- "Show me three looks for this video, then continue with the second."
- "Render it as a draft so I can check the timing."
- "Save what we found as notes, and turn the best ones into a brief."
- "Post the finished video to my Instagram tomorrow at 7 pm."
- "How did my posts do last month?"

A video preview can appear as a card in the chat. The card plays the video. It
can render it or open it in Studio. Preview is free. Rendering uses credits.

The assistant works in the workspace you picked when you connected. Every call
is made for that workspace only.

## The main tools

You don't need to remember these names. They help you read what the assistant
is doing.

**Projects and compositions.** A composition is the video's source: an HTML
page with motion.

| Tool | What it does |
|---|---|
| `get_workspace_context` | Shows where your video work stands: brands, notes, plans in progress, latest videos. |
| `get_project` | Reads a video's current source, including edits you made in Studio. |
| `get_composition_guide` | Gives the assistant the rules and the chosen look for writing a video. |
| `edit_composition` | Writes or changes a video's source on the server. |
| `list_recipes`, `recommend_recipes`, `show_recipes` | Find, suggest and show looks (recipes). |
| `preview_storyboard` | Shows the story as sketches and the looks to choose from. |
| `open_studio` | Saves a previewed video and gives you its dashboard link. |

**Preview and render.**

| Tool | What it does |
|---|---|
| `preview_composition` | Checks a video and plays a free preview. Saves nothing. |
| `inspect_composition` | Takes still frames and finds problems such as text outside its box or low contrast. |
| `render_composition` | Renders the MP4. Costs credits equal to the length. Draft or final quality. |
| `get_status` | Shows progress and, when done, a download link that works for one hour. |
| `cancel_video` | Stops a waiting or running render and gives the credits back. |
| `get_composition_bundle` | For agents with a terminal: lets them check, and on some plans render, on your own computer. |

**Voice.**

| Tool | What it does |
|---|---|
| `list_voices` | Lists voice providers and voices you can use. |
| `create_voiceover` | Turns a script, or a dialogue, into a voice-over. |
| `create_sound` | Makes background music or one sound effect. |

Voice providers are Google Gemini and ElevenLabs. The workspace owner or an
admin connects them in **Pengaturan > Umum**.

**Media.** Your own photos, footage and sound.

| Tool | What it does |
|---|---|
| `upload_media`, `create_media_upload`, `complete_media_upload`, `import_media` | Add files from your device or from the chat. |
| `list_media`, `inspect_media` | List files and look inside one: length, cuts, silences, and speech as text. |
| `make_cutout` | Cuts a person out of a short stretch of video so text can sit behind them. |
| `import_reference` | Imports a public video link to study. A reference can't be used as footage or posted. |

**Recipes and registry.**

| Tool | What it does |
|---|---|
| `search_registry`, `get_registry_item`, `skill_library` | Find ready-made scenes, guides and skills. |
| `create_user_recipe` and related tools | Make your own look from a reference video you upload. You must agree first. |

**Notes and plans.**

| Tool | What it does |
|---|---|
| `add_note`, `list_notes`, `update_note`, `delete_note` | Keep ideas, research, data and references in **Catatan**. |
| `save_production_plan`, `get_production_plan`, `list_production_plans` | Save a brief with its story, look and voice-over script, and come back to it later. |
| `promote_notes` | Turn chosen notes into a plan. |

**Kit** (formerly Brand).

| Tool | What it does |
|---|---|
| `list_kits`, `get_kit`, `get_kit_history` | Read a Kit (facts, voice, colours, fonts) and its revisions. One Kit may be marked `suggested`; no Kit is used unless one is picked. |
| `update_kit`, `propose_kit_change` | Change a Kit, or suggest a change that a person approves in the dashboard. |
| `apply_kit_to_project`, `remove_kit_from_project`, `set_project_kit_variant`, `check_kit_consistency` | Use a Kit in a project or stop using it, pick its seasonal variant, check the scenes against it. |
| `list_brands`, `get_brand`, `create_brand`, `update_brand` | Deprecated aliases of the Kit tools; they keep working and answer with a notice. |

**Social.**

| Tool | What it does |
|---|---|
| `list_social_accounts`, `get_social_calendar` | See connected accounts and the content calendar. |
| `create_social_post`, `update_social_post`, `cancel_social_post`, `retry_social_post` | Make, change, cancel or retry a post. |
| `get_social_insights`, `get_social_best_times` | See how a post did and when your audience is active. |
| `list_social_comments`, `reply_social_comment`, `hide_social_comment` | Read, answer or hide comments. |
| `list_social_conversations`, `list_social_messages`, `send_social_dm` | Read and answer direct messages. |
| `get_performance`, `set_performance_goal` | Check results over time and set a monthly views goal. |

A good assistant shows you a post, reply or message before it publishes or
sends it.

**Research.**

| Tool | What it does |
|---|---|
| `research_video_topic` | Searches the web for a topic and returns sources with the passages that matter. |
| `search_posts`, `find_outliers`, `list_accounts`, `study_post` | Look through posts saved by the Mosio browser extension (Discover), and study one. |
| `breakdown_posts`, `breakdown_links` | Break down several videos together to learn a concept. |

The set of tools can change. Some appear only when a feature is switched on for
your workspace.

## See and remove connections

Open **Pengaturan > Aplikasi terhubung**. The list **Sudah diizinkan**
(already allowed) shows each assistant you approved and what it can do. Choose
**Cabut akses** (revoke access) to cut one off. The assistant has to sign in
again to come back.

## If it doesn't work

- Make sure you signed in to Mosio, and picked the right workspace.
- Start a new chat after you add the connector.
- In Claude Code, run `/mcp` and look for `mosio-cloud`. If it says it needs
  authentication, choose Authenticate.
- A render that is refused usually means there are not enough credits. See
  [plans and storage](plans-and-storage.md).
- For other problems, see [troubleshooting](troubleshooting.md).

Next: [the dashboard](cloud-dashboard.md).
