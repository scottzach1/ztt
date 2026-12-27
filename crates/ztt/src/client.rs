//! What a command does: ask the daemon, and print the answer.

use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use ztt_core::message::{Answer, Command, Reply, from_line, to_line};

use crate::{VERSION, files};

/// The daemon answers at once, unless it has to load a model.
const PATIENCE: Duration = Duration::from_secs(5);

/// Asks once.
pub fn ask(command: &Command) -> Result<Answer, String> {
    let mut answers = Answers::to(command)?;
    answers.next()
}

/// Prints what comes back.
pub fn run(command: &Command) -> Result<(), String> {
    let mut answers = Answers::to(command)?;
    show(answers.next()?)?;
    if matches!(command, Command::Status { follow: true }) {
        // The next one can take hours.
        let stream = answers.replies.get_ref();
        stream.set_read_timeout(None).map_err(failed)?;
        loop {
            show(answers.next()?)?;
        }
    }
    Ok(())
}

fn failed(error: io::Error) -> String {
    match error.kind() {
        ErrorKind::WouldBlock => "the daemon does not answer".into(),
        _ => format!("lost the daemon: {error}"),
    }
}

struct Answers {
    replies: BufReader<UnixStream>,
    is_checked: bool,
}

impl Answers {
    fn to(command: &Command) -> Result<Self, String> {
        let socket = files::socket()?;
        #[allow(clippy::disallowed_methods, reason = "a command may wait")]
        let mut stream = UnixStream::connect(&socket).map_err(|error| match error.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
                "the daemon is not running. Start it with `systemctl --user restart ztt.service`"
                    .into()
            }
            _ => format!("cannot reach the daemon: {error}"),
        })?;
        // Otherwise it could be the socket of another user.
        for folder in socket.ancestors().skip(1).take(2) {
            files::check_private(folder)?;
        }
        let is_slow = matches!(command, Command::Use(_) | Command::Reload);
        let line = to_line(command)?;
        stream
            .set_write_timeout(Some(PATIENCE))
            .and_then(|()| stream.set_read_timeout((!is_slow).then_some(PATIENCE)))
            .and_then(|()| stream.write_all(line.as_bytes()))
            .map_err(failed)?;
        Ok(Self {
            replies: BufReader::new(stream),
            is_checked: false,
        })
    }

    fn next(&mut self) -> Result<Answer, String> {
        let mut line = String::new();
        if self.replies.read_line(&mut line).map_err(failed)? == 0 {
            return Err("the daemon ended".into());
        }
        let reply: Reply = from_line(&line)?;
        if reply.version != VERSION && !self.is_checked {
            eprintln!(
                "ztt: the daemon has version {} and this is {VERSION}. \
                 Run `systemctl --user restart ztt.service`",
                reply.version
            );
        }
        self.is_checked = true;
        reply.result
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
