//! What the commands and the daemon say to each other, as one line of JSON each.

use serde::{Deserialize, Serialize};

use crate::history::Entry;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Command {
    Start,
    Stop,
    Toggle,
    Cancel,
    /// Before the screen locks. Keeps what was said, and types nothing.
    Finish,
    Status {
        follow: bool,
    },
    History,
    Type(Option<u64>),
    /// Asks for one text, to copy it.
    Text(Option<u64>),
    Clear,
    /// Loads another model.
    Use(String),
    Reload,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// The version of the daemon.
    pub version: String,
    pub result: Result<Answer, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    Done,
    Status(Status),
    History(Vec<Entry>),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// The microphone is being opened, and does not hear anything yet.
    Opening,
    Listening,
    /// Transcribing or typing.
    Working,
    Loading,
    NoModel,
    Idle,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    pub model: String,
    /// What the model runs on. Nothing if none is loaded.
    pub device: Option<String>,
    /// Whether the model takes the vocabulary into account.
    pub vocabulary: bool,
    /// Why there is no model, or why it runs on the CPU.
    pub problem: Option<String>,
}

pub fn to_line(message: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(message)
        .map(|line| line + "\n")
        .map_err(|error| error.to_string())
}

pub fn from_line<'a, T: Deserialize<'a>>(line: &'a str) -> Result<T, String> {
    // Without the details, as they can quote what was said.
    serde_json::from_str(line).map_err(|_| "the message makes no sense".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_one_line_and_comes_back_the_same() {
        let text = "a\nb \"c\" \u{e9}";
        let reply = Reply {
            version: "1".into(),
            result: Ok(Answer::Text(text.into())),
        };
        let line = to_line(&reply).unwrap();
        assert_eq!(line.matches('\n').count(), 1);
        assert_eq!(from_line(&line), Ok(reply));
        for command in [
            Command::Start,
            Command::Status { follow: true },
            Command::Type(None),
            Command::Type(Some(3)),
            Command::Use("x".into()),
        ] {
            assert_eq!(from_line(&to_line(&command).unwrap()), Ok(command));
        }
    }

    #[test]
    fn damaged_messages_are_errors() {
        for line in [
            "",
            "{",
            "\"fly\"",
            "{\"type\":-1}",
            "{\"status\":{}}",
            "\"start\" \"stop\"",
            "null",
        ] {
            assert!(from_line::<Command>(line).is_err(), "{line}");
        }
        let error = from_line::<Command>("\"what was said\"").unwrap_err();
        assert!(!error.contains("said"), "{error}");
    }
}
