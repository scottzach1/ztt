//! Arguments and exit codes.

use std::ffi::OsString;

use ztt_core::message::Command;

use crate::{client, daemon};

const USAGE: &str = "\
Usage: ztt COMMAND

  start, stop         hold to talk
  toggle              tap to start, tap to stop
  cancel              stop everything: recording, transcribing and typing
  status [--follow]   what ztt is doing, as JSON
  history             what was said, newest first
  reload              read the config again, and load the model if it changed
  daemon              the background process, which systemd starts";

pub struct Failure {
    pub code: u8,
    pub message: String,
}

impl Failure {
    /// Wrong usage or config.
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { code: 1, message }
    }
}

pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Failure> {
    let args: Result<Vec<String>, _> = args.map(OsString::into_string).collect();
    let args = args.map_err(|_| Failure::usage("the arguments are not UTF-8"))?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let command = match args[..] {
        ["daemon"] => return daemon::run(),
        ["help" | "--help" | "-h"] => return Ok(client::print(USAGE)?),
        ["--version"] => return Ok(client::print(env!("CARGO_PKG_VERSION"))?),
        ["start"] => Command::Start,
        ["stop"] => Command::Stop,
        ["toggle"] => Command::Toggle,
        ["cancel"] => Command::Cancel,
        ["status"] => Command::Status { follow: false },
        ["status", "--follow"] => Command::Status { follow: true },
        ["history"] => Command::History,
        ["reload"] => Command::Reload,
        _ => return Err(Failure::usage(USAGE)),
    };
    Ok(client::run(&command)?)
}
