//! Pure Rust core library for `ghostless`.
//!
//! Boundary invariant: this crate must NEVER depend on `tauri` or `clap`.

pub mod build;
pub mod checks;
pub mod difflib;
pub mod error;
pub mod export;
pub mod guide;
pub mod io;
pub mod judge;
pub mod learn;
pub mod paths;
pub mod project;
pub mod rules;
pub mod schema;
pub mod sessions;
pub mod stats;
pub mod tells;
pub mod text;

pub use error::CoreError;
