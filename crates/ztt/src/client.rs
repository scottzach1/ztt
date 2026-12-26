//! What a command does: ask the daemon, and print the answer.

use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use ztt_core::message::{Answer, Command, Reply, from_line, to_line};

use crate::files;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The daemon answers at once, unless it has to load a model.
const PATIENCE: Duration = Duration::from_secs(5);

pub fn run(command: &Command) -> Result<(), String> {
    let mut stream = UnixStream::connect(files::socket()?).map_err(|error| match error.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            "the daemon is not running. Start it with `systemctl --user restart ztt.service`".into()
        }
        _ => format!("cannot reach the daemon: {error}"),
    })?;
    let failed = |error: io::Error| match error.kind() {
        ErrorKind::WouldBlock => "the daemon does not answer".into(),
        _ => format!("lost the daemon: {error}"),
    };
    let is_slow = matches!(command, Command::Use(_) | Command::Reload);
    let is_endless = matches!(command, Command::Status { follow: true });
    stream
        .set_write_timeout(Some(PATIENCE))
        .and_then(|()| stream.set_read_timeout((!is_slow).then_some(PATIENCE)))
        .and_then(|()| stream.write_all(to_line(command).unwrap_or_default().as_bytes()))
        .map_err(failed)?;

    let mut replies = BufReader::new(stream);
    let mut is_first = true;
    loop {
        let mut line = String::new();
        if replies.read_line(&mut line).map_err(failed)? == 0 {
            return Err("the daemon ended".into());
        }
        let reply: Reply = from_line(&line)?;
        if is_first && reply.version != VERSION {
            eprintln!(
                "ztt: the daemon has version {} and this is {VERSION}. \
                 Run `systemctl --user restart ztt.service`",
                reply.version
            );
        }
        show(reply.result?)?;
        if !is_endless {
            return Ok(());
        }
        if is_first {
            // The next one can take hours.
            replies.get_ref().set_read_timeout(None).map_err(failed)?;
        }
        is_first = false;
    }
}

fn show(answer: Answer) -> Result<(), String> {
    match answer {
        Answer::Done => Ok(()),
        Answer::Status(status) => print(to_line(&status)?.trim_end()),
        Answer::Text(text) => print(&text),
        Answer::History(entries) => entries
            .iter()
            .try_for_each(|entry| print(&format!("{}  {}", entry.number, entry.text))),
    }
}

/// Not with `println`, which panics when nobody reads the output any more.
pub fn print(text: &str) -> Result<(), String> {
    writeln!(io::stdout(), "{text}").map_err(|error| format!("cannot print: {error}"))
}
