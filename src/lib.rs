//! A screen translator that keeps everything on this machine.
//!
//! The pieces stay apart on purpose:
//!
//! - [`selection`] reads what is highlighted, no prompt attached
//! - [`engine`] turns one language into another through a sidecar process
//! - [`paint`] draws the panel and knows nothing about windows
//! - [`overlay`] puts that drawing on screen above everything else
//! - [`trigger`] is how something outside the app asks it to look again
//! - [`lang`] decides which way round a piece of text goes

pub mod clipboard;
pub mod engine;
pub mod launch;
pub mod lang;
pub mod overlay;
pub mod paint;
pub mod selection;
pub mod theme;
pub mod tray;
pub mod trigger;

/// Where the main window listens, and where a second copy of it finds the
/// first one. The runtime dir is per-login and cleaned by the system.
pub fn window_socket_path() -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("aris-translate-window.sock")
}

/// Where the engine, its models and its themes live.
///
/// A shortcut or a launcher starts the app from some other directory, so the
/// paths cannot be relative to the current one. Walk up from the binary, then
/// fall back to where it was built from.
pub fn project_root() -> std::path::PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1).take(4) {
            candidates.push(dir.to_path_buf());
        }
    }
    candidates.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")));

    candidates
        .into_iter()
        .find(|dir| dir.join("tools/translate_service.py").exists())
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}
