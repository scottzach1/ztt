//! Arguments and exit codes.

use std::ffi::OsString;

use ztt_core::message::Command;

use crate::{VERSION, client, daemon, models, pick};

const USAGE: &str = "\
Usage: ztt COMMAND

  start, stop         hold to talk, or tap twice to talk until the next tap
  toggle              tap to start, tap to stop
  cancel              stop everything: recording, transcribing and typing
  finish              stop, but only write it to the history: before the screen locks
  status [--follow]   what ztt is doing, as JSON
  pick                choose an earlier dictation in a menu, to type or copy it
  history             print them with their numbers, newest first
  type [NUMBER]       type one again, or the newest
  copy [NUMBER]       copy one, or the newest
  clear               forget them all
  model list          the models, with a * for yours
  model get NAME      download one
  model use NAME      switch to it, also after a restart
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

fn parse(number: &str) -> Result<u64, Failure> {
    let error = |_| Failure::usage(format!("{number:?} is not a number from `ztt history`"));
    number.parse().map_err(error)
}

pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Failure> {
    let args: Result<Vec<String>, _> = args.map(OsString::into_string).collect();
    let args = args.map_err(|_| Failure::usage("the arguments are not UTF-8"))?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let command = match args[..] {
        ["daemon"] => return daemon::run(),
        ["help" | "--help" | "-h"] => return Ok(client::print(USAGE)?),
        ["--version"] => return Ok(client::print(VERSION)?),
        ["start"] => Command::Start,
        ["stop"] => Command::Stop,
        ["toggle"] => Command::Toggle,
        ["cancel"] => Command::Cancel,
        ["finish"] => Command::Finish,
        ["status"] => Command::Status { follow: false },
        ["status", "--follow"] => Command::Status { follow: true },
        ["history"] => Command::History,
        ["pick"] => return pick::pick(),
        ["copy"] => return Ok(pick::copy(None)?),
        ["copy", number] => return Ok(pick::copy(Some(parse(number)?))?),
        ["type"] => Command::Type(None),
        ["type", number] => Command::Type(Some(parse(number)?)),
        ["clear"] => Command::Clear,
        ["model", "list"] => return Ok(models::list()?),
        ["model", "get", name] => return Ok(models::get(name)?),
        ["model", "use", name] => return Ok(models::choose(name)?),
        ["reload"] => Command::Reload,
        _ => return Err(Failure::usage(USAGE)),
    };
    Ok(client::run(&command)?)
}
