// Starting the daemon and the main window, or asking the copies that are
// already up to come forward.
//
// The window is its own program and the daemon is another, so this file knows
// where they live and how to knock on their doors. Opening the window from the
// menu has to bring the daemon with it: a window on its own has no tray icon
// and no hotkey behind it.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{project_root, trigger};

/// Opens the window, and makes sure the daemon is up first so the tray and the
/// shortcut work the moment it appears.
pub fn window() -> Result<(), String> {
    // The menu runs this one alone, so the tray and the shortcut come with it.
    ensure_daemon()?;

    if let Ok(mut door) = UnixStream::connect(crate::window_socket_path()) {
        door.write_all(b"show\n")
            .map_err(|why| format!("the window did not answer: {why}"))?;
        return Ok(());
    }

    let exe = project_root().join("window/target/release/aris-translate-window");
    if !exe.is_file() {
        return Err(format!(
            "the window has not been built yet: {}",
            exe.display()
        ));
    }

    Command::new(&exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|why| format!("the window would not start: {why}"))
}

/// True when a daemon is listening for the shortcut.
pub fn daemon_is_up() -> bool {
    UnixStream::connect(trigger::socket_path()).is_ok()
}

/// Starts the daemon if nothing is listening, and waits until it answers.
///
/// A socket file left behind by a killed daemon looks like a live one to a
/// plain connect, so the answer is a write, not just the connection.
pub fn ensure_daemon() -> Result<(), String> {
    if daemon_is_up() {
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|why| format!("cannot find myself: {why}"))?;
    Command::new(&exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|why| format!("the daemon would not start: {why}"))?;

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if daemon_is_up() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("the daemon started but never answered".to_string())
}
