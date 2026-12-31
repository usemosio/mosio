//! The command line: the clap types, the commands they run and the dispatch in `run`.

use super::*;

mod args;
mod cmd;
mod commands;
mod engine;
mod frame_spec;
mod help;
mod render_cmds;
mod render_path;
mod render_quality;
mod render_warn;
mod run;
mod run_more;
mod subcmds;

pub(crate) use self::args::*;
pub(crate) use self::cmd::*;
pub(crate) use self::commands::*;
#[cfg(test)]
pub(crate) use self::engine::{Engine, Gl};
pub(crate) use self::engine::{EngineArgs, find_binary as find_mnext, gl_info as mnext_gl_info};
pub(crate) use self::frame_spec::*;
pub(crate) use self::render_cmds::*;
#[cfg(test)]
pub(crate) use self::render_quality::DRAFT_CAPTURE;
pub(crate) use self::render_quality::MASTER_CAPTURE;
pub(crate) use self::run::*;
use self::run_more::*;
pub(crate) use self::subcmds::*;
