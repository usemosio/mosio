# The Mosio registry

The registry is a catalog of reusable items for your agent and video projects.

- A **skill** teaches your agent a task. It can include Python or JavaScript
  scripts, examples and media.
- A **recipe** shows how to make a certain kind of video. It can have a
  sample project your agent can learn from.
- A **component** is a part you can reuse, such as an animated chart. Mosio
  installs ready-made scenes and fonts into your project.

Mosio scans submitted versions for risky code. Only versions that the Mosio
team approves are available to install from Mosio's hosted registry. You
can also use separately maintained registries, whose publishers set their own
rules. Before installing a skill with scripts, Mosio lists them and asks
you to confirm. Installing copies the files. Review the scripts and their
source before letting your agent run them.

## Find and install an item

Run these inside your video project. Each item has an ID such as
`@mosio/blueprint`. The part before the slash tells you which collection
the item belongs to.

```sh
mosio search "how a gear works" --type recipe --official
mosio registry show @mosio/blueprint
mosio add @mosio/blueprint
```

`show` gives you the version, license, source and file list. The last
command copies the sample to `reference/blueprint/` and pins the recipe.
A pin records which version your project uses. Mosio keeps a copy of that
version under `.mosio/registry/`. To read a recipe or guide without
installing it, run `mosio registry get @mosio/blueprint`.

For a ready-made scene, try `mosio add @mosio/animated-bar-chart`.
The scene goes in `scenes/` and appears on your timeline. Fonts go in
`assets/fonts/`.

For a skill, search with `mosio search "storyboard" --type skill`, or use
the full ID the publisher gave you. In the examples below, replace
`@publisher/skill-name` with that ID.

```sh
mosio registry show @publisher/skill-name
mosio add @publisher/skill-name --agent claude
```

Use `--agent agents` for Codex's `.agents/skills/` folder or
`--agent cursor` for `.cursor/skills/`. Claude Code uses
`.claude/skills/`. Add `--global` to put the skill in the corresponding
folder under your home folder and use it across projects.
Mosio records what it installed in the project's `.mosio/skills.lock.json`
or in `~/.mosio/skills.lock.json` for a global install. Run `mosio install`
in a project to restore missing skill files from that record. Use
`mosio install --global` to restore global skills.

## Update or remove an item

- **Skill.** Run the same `mosio add` command again to update it. Run
  `mosio remove @publisher/skill-name` to remove it. Add `--global` if
  you installed it globally. Mosio keeps files you edited.
- **Recipe.** Run `mosio registry get @mosio/blueprint --latest` to read
  the latest version. Run `mosio registry get @mosio/blueprint --to .`
  to update the pin and saved copy. Review your own scenes and the sample
  under `reference/` if you want to apply any changes from the new recipe.
  To remove the recipe, remove its entry in `mosio.json` and
  `.mosio/registry-lock.json` together. You can then delete its saved copy
  and sample folder.
- **Scene.** Add the current version under a new name, for example
  `mosio add @mosio/animated-bar-chart --as chart-new`. Preview it
  before replacing the old scene. To remove a scene, delete its entry
  from `mosio.json` and remove its file from `scenes/`. Update any
  transitions that refer to that scene.
- **Font.** Run its `mosio add` command again. If Mosio reports a file
  conflict, ask your agent to review the current font files before
  replacing them. To remove a font, switch any scenes that use it to
  another font. Ask your agent to remove its rules from `shared/fonts.css`,
  its unused files from `assets/fonts/`, and its entries from `mosio.json`
  and `.mosio/registry-lock.json`.

Run `mosio check .` after changing project files. For all registry options
and file locations, see the [registry reference](../REGISTRY.md).

## Ask your agent to do it

Open the project in your agent. Try this prompt.

> Search the official Mosio registry for a recipe about how bicycle gears
> work. Show me the ID and license before adding it to this project.

Your agent can run the same commands in its terminal. For an update or
removal, give it the exact item ID and tell it whether you installed the
skill for this project or globally. If a skill contains scripts, read
Mosio's confirmation and approve the install in your terminal.
