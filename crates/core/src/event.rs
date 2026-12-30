//! What the session hears from the daemon, and what it wants done.

use crate::config::{Config, Device};
use crate::keys::Key;
use crate::message::{Answer, Command, Status};

/// Milliseconds on a clock that never goes back.
pub type Millis = u64;
/// The number of one dictation.
pub type Take = u64;
/// The number of a connection that waits for an answer.
pub type Client = u64;

#[derive(Debug)]
pub enum Event {
    Command(Client, Command),
    /// The config was read again because this client asked for it.
    Config(Client, Result<Config, String>),
    /// The first samples of a recording arrived.
    Sound(Take),
    Recorded(Take, Recorded),
    /// The engine is done with a preview. The text only goes to the screen.
    Previewed,
    Transcribed(Result<Transcript, String>),
    Typed(Result<(), String>),
    Loaded(Loaded),
    /// The computer was suspended, and may show the lock screen now.
    Slept,
    /// It is `deadline`, or later.
    Tick,
}

#[derive(Debug)]
pub struct Transcript {
    pub text: String,
    /// False if the model gave up before the end.
    pub is_complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// How much there was before `StopRecording`.
    pub sound: Millis,
    /// If it ended without having been asked to stop: why nothing can be heard.
    pub failed: Option<Notice>,
}

/// What the engine has after it tried to load a model.
#[derive(Debug)]
pub struct Loaded {
    pub model: Option<Model>,
    /// Why it is not the model that was asked for.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub name: String,
    pub device: String,
    pub vocabulary: bool,
    /// So it is quick enough for previews.
    pub on_gpu: bool,
    /// Why it runs on the CPU although the config says otherwise.
    pub problem: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Record(Take),
    /// Go on for the end of the last word, then stop.
    StopRecording(Take),
    /// Stop at once if it is still being recorded, and forget the samples.
    Discard(Take),
    /// Show the last words of this recording, which goes on.
    Preview(Take),
    /// Uses up the samples.
    Transcribe(Take),
    CancelTranscription,
    Type(Vec<Key>),
    CancelTyping,
    Load(String, Device),
    Reply(Client, Result<Answer, String>),
    Status(Status),
    Notify(Notice),
    /// End the process, because the engine does not react any more.
    Abort,
}

/// Shown to the user when no command is there to say it. Never contains what was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    NoSound,
    NoMicrophone,
    /// The one in the config.
    MicrophoneMissing,
    NoSoundServer,
    NoParec,
    Busy,
    NoModel,
    TooLong,
    Slept,
    Finished,
    MicrophoneLost,
    TranscribingFailed,
    Incomplete,
    TookTooLong,
    CannotType,
    TypingFailed,
}

impl Notice {
    pub fn message(self) -> &'static str {
        match self {
            Self::NoSound => "The microphone gives no sound.",
            Self::NoMicrophone => "No microphone was found. Is it plugged in?",
            Self::MicrophoneMissing => {
                "The microphone in the config was not found. Is it plugged in?"
            }
            Self::NoSoundServer => "The sound server cannot be reached.",
            Self::NoParec => "`parec` is not installed, so ztt cannot record.",
            Self::Busy => "Still working on the last two dictations.",
            Self::NoModel => "There is no model. Run `ztt status` to see why.",
            Self::TooLong => "The dictation was too long to be typed. It is in the history.",
            Self::Slept => "The computer slept, so nothing is typed. See the history.",
            Self::Finished => "The dictation is in the history, and was not typed to the end.",
            Self::MicrophoneLost => {
                "The microphone stopped by itself. What it heard is in the history."
            }
            Self::TranscribingFailed => "The dictation could not be transcribed.",
            Self::Incomplete => {
                "The model gave up before the end. What it wrote is in the history."
            }
            Self::TookTooLong => "Transcribing took too long.",
            Self::CannotType => {
                "The text has letters that ztt cannot type yet. It is in the history."
            }
            Self::TypingFailed => "The text could not be typed. It is in the history.",
        }
    }
}
