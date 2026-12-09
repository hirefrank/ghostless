//! Pure Rust core library for `ghostless`.
//!
//! Boundary invariant: this crate must NEVER depend on `tauri` or `clap`.

pub mod build;
pub mod checks;
pub mod difflib;
pub mod error;
pub mod eval;
pub mod export;
pub mod guide;
pub mod io;
pub mod judge;
pub mod learn;
pub mod mt19937;
pub mod paths;
pub mod project;
pub mod rules;
pub mod schema;
pub mod sessions;
pub mod stats;
pub mod tells;
pub mod text;
pub mod updatecheck;
pub mod updater;

pub use error::CoreError;

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
