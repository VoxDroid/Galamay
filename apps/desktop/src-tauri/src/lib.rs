//! The Galamay desktop app.
//!
//! It hosts the engine (`galamay-engine`) in its own process, with the data
//! in the app's data folder, and is where the user pairs the browser
//! extension, grants folders, answers approvals, and looks at history and
//! undoes changes.
//!
//! - [`core`]: the command layer over a real engine, with no Tauri in it,
//!   so it can be tested against a temporary data folder.
//! - [`validate`]: checks on everything the window sends.
//! - [`store`]: the app's own small file, its preferences (task goals and
//!   states are the engine's).
//! - [`selfcheck`]: whether what Galamay needs works, tried on request.
//! - `portable`: the copy that runs from its own folder without an installer.
//! - `updates`: looking for a newer release and installing it.
//! - `commands` and `shell`: the Tauri side (commands, window, tray, single
//!   instance, quitting).

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod autostart;
#[cfg(test)]
mod command_tests;
mod commands;
pub mod core;
pub mod error;
pub mod model;
mod notify;
mod opener;
mod portable;
pub mod selfcheck;
mod shell;
pub mod sites;
pub mod store;
mod updates;
pub mod validate;

pub use shell::{DATA_DIR_ENV, DATA_DIR_FLAG, run};
