// The translation engine, which lives in a small Python sidecar.
//
// It speaks one JSON object per line in each direction. Keeping it to a pipe
// means the engine can be replaced with native Rust later without the rest of
// the app noticing.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};

pub struct Engine {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Engine {
    /// `python` and `script` are explicit so tests can point at a stub.
    pub fn spawn(python: &str, script: &str) -> std::io::Result<Self> {
        let mut command = Command::new(python);
        command
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());

        // The sidecar is the parent's to keep alive and to take down. Without
        // this, a window or daemon that is killed leaves a Python process
        // holding the model in memory until somebody notices.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }

        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
        Ok(Self { child, stdin, stdout })
    }

    pub fn translate(&mut self, pair: &str, text: &str) -> Option<String> {
        let req = serde_json::json!({ "pair": pair, "text": text });
        writeln!(self.stdin, "{req}").ok()?;
        self.stdin.flush().ok()?;
        let mut line = String::new();
        self.stdout.read_line(&mut line).ok()?;
        let reply: serde_json::Value = serde_json::from_str(&line).ok()?;
        reply.get("text")?.as_str().map(str::to_string)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
