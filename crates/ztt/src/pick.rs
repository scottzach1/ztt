//! Choosing an earlier dictation in a menu, and copying one.

use std::io::Write;
use std::process::{Child, Output};

use ztt_core::history::Entry;
use ztt_core::message::{Answer, Command};

use crate::cli::Failure;
use crate::{client, files, programs};

/// What rofi and fuzzel exit with for Alt+1.
const COPY: i32 = 10;
/// And when the user closes them.
const CANCELLED: [i32; 2] = [1, 2];

pub fn pick() -> Result<(), Failure> {
    let config = or_notify(files::read_config(), "There is a mistake in the config.");
    let config = config.map_err(Failure::usage)?;
    let answer = or_notify(client::ask(&Command::History), "ztt does not answer.")?;
    let Answer::History(entries) = answer else {
        return Err(unexpected().into());
    };
    if entries.is_empty() {
        let message = "There are no dictations yet.";
        return Ok(or_notify(Err(message.into()), message)?);
    }
    let name = config.menu.first().cloned().unwrap_or_default();
    let output = programs::menu(&config.menu)
        .and_then(|menu| give(menu, &lines(&entries)))
        .map_err(|error| format!("{name}: {error}"));
    let output = or_notify(output, "The menu could not be opened.")?;
    let number = number(&output.stdout);
    match (output.status.code(), number) {
        (Some(0), Some(_)) => {
            let message = "It could not be typed. Alt+1 in the menu may still copy it.";
            Ok(or_notify(client::run(&Command::Type(number)), message)?)
        }
        (Some(COPY), Some(_)) => Ok(or_notify(copy(number), "It could not be copied.")?),
        (Some(code), None) if code == 0 || CANCELLED.contains(&code) => Err(Failure {
            code: 3,
            message: "nothing was picked".into(),
        }),
        _ => {
            let error = format!("{name} ended with {}", output.status);
            Ok(or_notify(Err(error), "The menu failed.")?)
        }
    }
}

/// Nobody sees what a hotkey prints.
fn or_notify<T>(result: Result<T, String>, message: &'static str) -> Result<T, String> {
    result.inspect_err(|_| {
        let _ = programs::notify(message);
    })
}

/// As "sensitive", which tells clipboard managers not to keep it.
pub fn copy(number: Option<u64>) -> Result<(), String> {
    let Answer::Text(text) = client::ask(&Command::Text(number))? else {
        return Err(unexpected());
    };
    let failed = |error| format!("wl-copy: {error}");
    let output = give(programs::copy().map_err(failed)?, &text).map_err(failed)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("wl-copy ended with {}", output.status))
    }
}

fn unexpected() -> String {
    "the daemon gave another answer than expected".into()
}

fn lines(entries: &[Entry]) -> String {
    let lines = entries
        .iter()
        .map(|entry| format!("{}  {}\n", entry.number, entry.text));
    lines.collect()
}

/// Only the number counts, so it does not matter if the menu changes the text.
fn number(line: &[u8]) -> Option<u64> {
    let line = String::from_utf8_lossy(line);
    line.split_whitespace().next()?.parse().ok()
}

fn give(mut child: Child, text: &str) -> std::io::Result<Output> {
    if let Some(mut input) = child.stdin.take() {
        // A menu can be closed before it has read everything.
        let _ = input.write_all(text.as_bytes());
    }
    #[allow(clippy::disallowed_methods, reason = "a command may wait")]
    child.wait_with_output()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_number_counts() {
        assert_eq!(number(b"12  3 text\n"), Some(12));
        for line in [&b""[..], b"\n", b"text", b"-1", b"\xff"] {
            assert_eq!(number(line), None);
        }
    }
}
