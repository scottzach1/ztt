//! The only place that starts programs. Never a shell, and what was said is never an
//! argument, because other users could read it there.

use std::io;
use std::process::{Child, Command, Stdio};

/// Writes what the microphone hears to a pipe, as 16000 `f32` a second.
pub fn parec(microphone: &str) -> io::Result<Child> {
    let mut command = Command::new("parec");
    command.args([
        "--raw",
        "--format=float32le",
        "--rate=16000",
        "--channels=1",
        "--latency-msec=20",
        "--client-name=ztt",
    ]);
    if !microphone.is_empty() {
        command.arg(format!("--device={microphone}"));
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()
}

pub fn notify(message: &'static str) -> io::Result<Child> {
    let mut command = Command::new("notify-send");
    command.args(["--app-name=ztt", "ztt", message]);
    command.stdin(Stdio::null()).stdout(Stdio::null()).spawn()
}
