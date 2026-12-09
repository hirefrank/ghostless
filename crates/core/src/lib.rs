//! Pure Rust core library for `ghostless`.
//!
//! Boundary invariant: this crate must NEVER depend on `tauri` or `clap`.

pub mod error;
pub mod io;
pub mod paths;
pub mod schema;
pub mod tells;
pub mod text;

pub use error::CoreError;
