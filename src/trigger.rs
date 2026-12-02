// Asking the running app to look at the selection again.
//
// A socket rather than a global grab: any shortcut KDE, the shell or a script
// can run is enough to fire it, and nothing shadows a key the whole session.

use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    dir.join("aris-translate.sock")
}

/// Tells a running app to translate whatever is selected. Errors if none is up.
pub fn poke() -> std::io::Result<()> {
    let mut s = UnixStream::connect(socket_path())?;
    s.write_all(b"go\n")
}

pub struct Server {
    listener: UnixListener,
    path: PathBuf,
}

impl Server {
    /// Takes the socket for this process. One that is already taken stays with
    /// whoever has it: two daemons would fight over the shortcut.
    pub fn bind() -> std::io::Result<Self> {
        let path = socket_path();
        if UnixStream::connect(&path).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "another daemon is listening",
            ));
        }
        // Nobody answered: the file is a leftover from a daemon that was killed.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, path })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.listener.as_fd()
    }

    /// True when a trigger actually arrived.
    pub fn accept(&self) -> bool {
        match self.listener.accept() {
            Ok((mut stream, _)) => {
                let mut buf = [0u8; 32];
                let _ = stream.read(&mut buf);
                true
            }
            Err(_) => false,
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
