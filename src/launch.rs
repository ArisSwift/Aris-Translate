// Starting the main window, or asking the copy that is already up to come
// forward.
//
// The window is its own program, so this one only knows where it lives and how
// to knock on its door.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::Command;

use crate::project_root;

/// Opens the window. A second call while it is open asks the running copy
/// instead of starting another.
pub fn window() -> Result<(), String> {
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
        .spawn()
        .map(|_| ())
        .map_err(|why| format!("the window would not start: {why}"))
}
