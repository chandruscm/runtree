#![warn(clippy::print_stdout, clippy::print_stderr)]

pub mod clipboard;
pub mod command;
pub mod composition;
pub mod config;
pub mod cow;
pub mod detector;
pub mod diff;
pub mod docs;
pub mod inspect;
pub mod opener;
pub mod paths;
pub mod process_probe;
pub mod prompt;
pub mod resolver;
pub mod runtime;
pub mod scaffolder;
pub mod skill;
pub mod state;
pub use runtree_protocol::template;
pub mod timestamp;
pub mod worktree_state;
pub mod worktrees;

#[cfg(test)]
mod tests;
