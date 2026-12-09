//! Unified dual-mode `ghostless` binary (Plan Sections 6 & 7).
//!
//! Dispatches CLI arguments *before* any Tauri/GTK initialization so every
//! headless CLI invocation runs on stdio and exits without needing a display.
//! Only GUI-mode launches apply the Linux Wayland DMA-BUF guard (when unset)
//! and boot the Tauri v2 shell.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ghostless_cmd::dispatch::{self, LaunchOptions, Mode};

#[cfg(target_os = "linux")]
const WEBKIT_DISABLE_DMABUF_RENDERER: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

#[cfg(target_os = "linux")]
fn apply_linux_dmabuf_guard() {
    if dispatch::should_set_linux_dmabuf_guard(
        std::env::var_os(WEBKIT_DISABLE_DMABUF_RENDERER).as_deref(),
    ) {
        // SAFETY: Called on the main thread before spawning worker threads or
        // initializing GTK/WebKitGTK/Tauri (Plan Section 6).
        unsafe {
            std::env::set_var(WEBKIT_DISABLE_DMABUF_RENDERER, "1");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn apply_linux_dmabuf_guard() {}

fn run_gui(launch: LaunchOptions) {
    apply_linux_dmabuf_guard();

    tauri::Builder::default()
        .manage(launch)
        .run(tauri::generate_context!())
        .expect("error while running Ghostless desktop application");
}

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    match dispatch::dispatch(&args) {
        Ok(Mode::Cli) => {
            let code = ghostless_cmd::run(args);
            std::process::exit(code);
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(err.exit_code);
        }
        Ok(Mode::Gui(launch)) => run_gui(launch),
    }
}
