//! The only place that starts programs. Never a shell, and what was said is never an
//! argument, because other users could read it there.

use std::fs::File;
use std::io;
use std::process::{Child, Command, Stdio};

/// Writes what the microphone hears to a pipe, as 16000 `f32` a second. To another one it
/// writes, always in English, which microphone that is.
pub fn parec(microphone: &str) -> io::Result<Child> {
    let mut command = Command::new("parec");
    command.args([
        "--raw",
        "--format=float32le",
        "--rate=16000",
        "--channels=1",
        "--latency-msec=20",
        "--client-name=ztt",
        "--verbose",
    ]);
    command.env("LC_ALL", "C").stderr(Stdio::piped());
    // They change what it writes, or send it elsewhere.
    let variables = std::env::vars_os().map(|(name, _)| name);
    for name in variables.filter(|it| it.as_encoded_bytes().starts_with(b"PULSE_LOG")) {
        command.env_remove(name);
    }
    if !microphone.is_empty() {
        command.arg(format!("--device={microphone}"));
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()
}

/// Asks the sound server for something, or tells it. What it prints is always in English.
pub fn pactl(args: &[&str]) -> io::Result<Child> {
    let mut command = Command::new("pactl");
    command.args(args).env("LC_ALL", "C").stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
}

/// Downloads into `file`, and shows how far it is. It gives up on more than `size` bytes.
pub fn curl(url: &str, size: u64, file: File) -> io::Result<Child> {
    let mut command = Command::new("curl");
    // The first one ignores ~/.curlrc, which could turn off the others.
    command.args(["--disable", "--fail", "--location", "--proto", "=https"]);
    command.args(["--tlsv1.2", "--max-filesize", &size.to_string()]);
    // Not for ever, if nothing comes any more.
    command.args(["--connect-timeout", "20", "--speed-limit", "1000"]);
    command.args(["--speed-time", "30", url]);
    command.stdin(Stdio::null()).stdout(file).spawn()
}

/// Prints the file of the font that fits this name best.
pub fn font(name: &str) -> io::Result<Child> {
    let mut command = Command::new("fc-match");
    command.args(["--format=%{file}", "--", name]);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()
}

/// Prints whether the desktop is light or dark, and its accent colour, as JSON. It only asks a
/// portal that already runs.
pub fn appearance() -> io::Result<Child> {
    let mut command = Command::new("busctl");
    command.args(["--user", "--json=short", "--timeout=1", "--auto-start=no"]);
    command.args(["call", "org.freedesktop.portal.Desktop"]);
    command.args(["/org/freedesktop/portal/desktop"]);
    command.args(["org.freedesktop.portal.Settings", "ReadAll"]);
    command.args(["as", "1", "org.freedesktop.appearance"]);
    command.stdin(Stdio::null()).stdout(Stdio::piped());
    // Without a portal it complains each time.
    command.stderr(Stdio::null()).spawn()
}

/// A menu that the user has chosen. It gets the lines and gives back one.
pub fn menu(words: &[String]) -> io::Result<Child> {
    let (program, args) = words.split_first().ok_or(io::ErrorKind::InvalidInput)?;
    let mut command = Command::new(program);
    command.args(args);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()
}

/// It stays in the background, so it must not keep the output of the command open.
pub fn copy() -> io::Result<Child> {
    let mut command = Command::new("wl-copy");
    command.args(["--sensitive", "--type", "text/plain;charset=utf-8"]);
    command.stdin(Stdio::piped()).stdout(Stdio::null());
    command.stderr(Stdio::null()).spawn()
}

pub fn notify(message: &'static str) -> io::Result<Child> {
    let mut command = Command::new("notify-send");
    command.args(["--app-name=ztt", "ztt", message]);
    command.stdin(Stdio::null()).stdout(Stdio::null()).spawn()
}
