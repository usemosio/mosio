//! The top-level help: commands grouped by what a person does, with a first-steps block.
//! clap lists subcommands flat in declaration order, so `mosio --help` prints this text instead of the generated list;
//! a test keeps it in step with `Cmd` (every visible command is listed once, nothing else is).

pub(crate) const HELP_TEMPLATE: &str = "\
{about}

{usage-heading} {usage}
{after-help}

Options:
{options}";

pub(crate) const GROUPED: &str = "\
First steps:
  mosio init my-video          Create a project in ./my-video
  mosio preview my-video       See stills of it, free and fast
  mosio studio my-video        Open it in Studio on this machine: play, edit, review
  mosio render my-video        Render the video (`output` in the answer is the file)
  mosio doctor                 Check that Chromium, FFmpeg and fonts are in place
  mosio mcp install            Let Claude Code, Codex or Cursor drive Mosio
  mosio <command> --help       Arguments and examples of one command

Make and edit:
  init                 Create a new project with one starter scene
  edit                 Change text, style and timing by element ID
  ids                  List element IDs (--write adds missing ones)
  text-runs            An element's text runs and whether `edit text` can change them
  scene                Inspect a scene
  videos               Several videos in one project: list, duplicate, set the active one
  media                Probe, transcribe, cut and prepare audio and video files
  models               Speech models for transcription: list, pull, rm
  import-hyperframes   Convert a HyperFrames project into a Mosio project
  add                  Add ready-made scenes, effects and fonts from the registry
  search               Find registry items by words
  remove               Remove an item that `add` installed
  install              Restore a project's registry items and verify them
  registry             Search, list and add registry items
  notes                Review notes on a frame or time range

Check and preview:
  check                Lint a project without rendering
  fix                  Make a project renderable offline (libraries, downloads, paths)
  preview              Stills at chosen frames, a contact sheet and element boxes
  stills               A contact sheet at time anchors (scene start, transition end, 1.5s ...)
  review-sheet         One image of the seams between scenes
  inspect              Visual QA: overflow, covered text, contrast, fonts, errors
  plan                 Dry run: what a render would reuse and what it would redo
  frames               Render single frames and hash them

Render:
  render               Render the video (incremental; records a revision)
  render-assemble      Join the parts of a split render
  renders              Render external sources (Blender)
  inspect3d            Inspect a 3D scene or a Blender render
  assets3d             Analyse glTF/GLB assets

History:
  status               What changed since the last revision
  log                  Revision history
  commit               Save the project as a revision
  diff                 Compare two revisions
  show                 A revision's mosio.json, read-only
  rollback             Restore a revision
  undo                 Step the current take back to before its last move
  reflog               The moves of a take
  take                 Named lines of work: try two directions, keep one (experimental)
  tag                  Name an approved revision (experimental)
  merge                Merge a take or revision into the current take (experimental)
  migrate              Upgrade mosio.json to the current format

Sync (experimental):
  remote               Name another copy of the project
  push                 Send a take and tags to a remote
  fetch                Download what a remote has
  pull                 Move a take forward to the remote's tip
  clone                Copy a remote into a new project directory
  git                  Export history to git or import from it
  fsck                 Check the revision and blob stores
  gc                   Delete blobs nothing uses any more

Account, agents and Studio:
  login                Sign in to Mosio Cloud (optional)
  logout               Sign out
  whoami               Show the signed-in account
  cloud                Cloud tools for agents (needs `mosio login`)
  kit                  The project's Kit: check, apply, pull, push, status, diff, log
  mcp                  Serve Mosio to an agent over MCP, or install it into Claude Code, Codex, Cursor
  studio               Open a project in the local Studio
  agent                Whether an agent is connected through `mosio mcp`
  focus                What the person is looking at in Studio

Machine and cache:
  setup                Download the pinned toolchain (Chromium, FFmpeg, fonts) into $MOSIO_HOME
  doctor               Verify the toolchain (Chromium, FFmpeg, fonts)
  caps                 What this machine can render
  cache                Inspect the render cache
  oracle               Clean-render hashes for comparison

Every command answers with one JSON document on stdout (exit 0 ok, 1 not ok, 2 error, 130 cancelled);
an error has `code`, `error` and, where there is one, `fix`.";

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    #[test]
    fn every_command_is_listed_once_and_only_real_ones() {
        // building the whole command tree needs more stack than a test thread has (see main.rs `user_values_may_start_with_a_hyphen`)
        std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(check_listing).unwrap().join().unwrap();
    }

    fn check_listing() {
        let cmd = crate::cli::Cli::command();
        let listed: Vec<&str> = super::GROUPED
            .lines()
            .filter(|l| l.starts_with("  ") && !l.starts_with("  mosio "))
            .filter_map(|l| l.split_whitespace().next())
            .collect();
        for c in cmd.get_subcommands().filter(|c| !c.is_hide_set() && c.get_name() != "help") {
            let n = listed.iter().filter(|l| **l == c.get_name()).count();
            assert_eq!(n, 1, "`{}` must be listed exactly once in cli/help.rs", c.get_name());
        }
        for l in &listed {
            assert!(cmd.find_subcommand(l).is_some(), "`{l}` in cli/help.rs is not a command");
        }
    }

    #[test]
    fn media_upload_help_names_the_api_key() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut cmd = crate::cli::Cli::command();
                let up = cmd.find_subcommand_mut("media").unwrap().find_subcommand_mut("upload").unwrap();
                let help = up.render_long_help().to_string();
                assert!(help.contains("MOSIO_API_KEY") && help.contains("API key page"), "{help}");
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
