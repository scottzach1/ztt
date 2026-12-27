//! What happens next. Every event goes in here with the time, and effects come out, which
//! the daemon carries out. See "A dictation" in docs/architecture.md.

use crate::config::{Config, Device, check_model_name};
use crate::history::History;
use crate::keys::{Key, keys};
use crate::message::{Answer, Command, State, Status};
use crate::text::clean;

/// Milliseconds on a clock that never goes back.
pub type Millis = u64;
/// The number of one dictation.
pub type Take = u64;
/// The number of a connection that waits for an answer.
pub type Client = u64;

/// After a `stop`, a `start` is a tap whose `stop` came first, or a late repeat.
const AFTER_STOP: Millis = 300;
/// The key may still be held, and starts to repeat after 400 ms.
const WHILE_HELD: Millis = 500;
const BETWEEN_TOGGLES: Millis = 300;
/// `stop` this soon after `start` is a tap, and ends nothing yet.
const TAP: Millis = 300;
/// How long a second tap can take to come.
const SECOND_TAP: Millis = 300;
/// Less sound than this before `stop` is an accident.
const ACCIDENT: Millis = 200;
/// Between two looks at what was said so far, and before the first one.
const PREVIEWS: Millis = 400;
const NO_SOUND: Millis = 3_000;
/// And as long as the recording. A CPU took 6 seconds for 105 of speech.
const TRANSCRIBING: Millis = 30_000;
const CANCELLING: Millis = 10_000;
/// And `EACH_KEY`, which takes 3 when the compositor is not busy.
const TYPING: Millis = 10_000;
const EACH_KEY: Millis = 50;
/// Far more than it needs, as the shaders can be new and the disk slow.
const LOADING: Millis = 300_000;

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
    /// Without having been asked to stop.
    pub by_itself: bool,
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
    Busy,
    NoModel,
    TooLong,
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
            Self::Busy => "Still working on the last two dictations.",
            Self::NoModel => "There is no model. Run `ztt status` to see why.",
            Self::TooLong => "The dictation was too long to be typed. It is in the history.",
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

#[derive(Debug)]
struct Recording {
    take: Take,
    since: Millis,
    heard: bool,
    stopping: bool,
    hotkey: Hotkey,
    /// Why it ends without `stop`, so that it is not typed.
    ended: Option<Notice>,
}

/// What the hotkey for `start` and `stop` did. Two taps make a recording go on until the
/// next press.
#[derive(Clone, Copy, Debug)]
enum Hotkey {
    Held,
    /// It did not start the recording, or was pressed long before. So the next `stop` is no tap.
    HeldLonger,
    TappedOnce {
        until: Millis,
        /// The `stop` of the second tap came before its `start`.
        is_released: bool,
    },
    TappedTwice {
        /// When the second press came. If it is a long one, it is no tap but holds.
        since: Millis,
        /// Until then, `start` only comes from the key that is still held.
        is_released: bool,
    },
}

/// A recording that is complete.
#[derive(Debug)]
struct Waiting {
    take: Take,
    sound: Millis,
    ended: Option<Notice>,
}

/// What the engine or the typist is doing. It stays until they answer, also after it was
/// cancelled, so that nobody gets a second piece of work or the wrong answer.
#[derive(Debug)]
struct Work {
    kind: Kind,
    cancelled: bool,
}

#[derive(Debug)]
enum Kind {
    Transcribing {
        deadline: Millis,
        ended: Option<Notice>,
    },
    Typing {
        deadline: Millis,
    },
}

/// While `start` does nothing.
#[derive(Debug)]
struct Quiet {
    until: Millis,
    /// Whether each `start` makes it longer, because it comes from a held key.
    held: bool,
}

#[derive(Debug)]
struct Loading {
    /// Go into the config once they worked.
    name: String,
    device: Device,
    client: Option<Client>,
    deadline: Millis,
}

#[derive(Debug)]
pub struct Session {
    config: Config,
    history: History,
    last_take: Take,
    recording: Option<Recording>,
    waiting: Option<Waiting>,
    work: Option<Work>,
    loading: Option<Loading>,
    model: Option<Model>,
    problem: Option<String>,
    quiet: Option<Quiet>,
    /// Until then, a `start` can come from a key whose first one did nothing.
    may_repeat: Option<Millis>,
    /// The engine makes a preview, perhaps of a recording that is over.
    /// Until then, it has to answer.
    previewing: Option<Millis>,
    next_preview: Millis,
    last_toggle: Option<Millis>,
    last_status: Option<Status>,
}

impl Session {
    pub fn new(config: Config) -> (Self, Vec<Effect>) {
        let mut session = Self {
            history: History::new(config.history),
            config,
            last_take: 0,
            recording: None,
            waiting: None,
            work: None,
            loading: None,
            model: None,
            problem: None,
            quiet: None,
            may_repeat: None,
            previewing: None,
            next_preview: 0,
            last_toggle: None,
            last_status: None,
        };
        let mut effects = Vec::new();
        let (name, device) = (session.config.model.clone(), session.config.device);
        session.load(name, device, None, 0, &mut effects);
        session.report_status(&mut effects);
        (session, effects)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn status(&self) -> Status {
        let state = match &self.recording {
            Some(Recording {
                heard: false,
                stopping: false,
                ..
            }) => State::Opening,
            Some(Recording {
                stopping: false, ..
            }) => State::Listening,
            _ if self.work.is_some() || self.recording.is_some() => State::Working,
            _ if self.loading.is_some() => State::Loading,
            _ if self.model.is_none() => State::NoModel,
            _ => State::Idle,
        };
        let model = self.model.as_ref();
        Status {
            state,
            model: model
                .map_or(&self.config.model, |model| &model.name)
                .clone(),
            device: model.map(|model| model.device.clone()),
            vocabulary: model.is_some_and(|model| model.vocabulary),
            problem: self
                .problem
                .clone()
                .or_else(|| model.and_then(|model| model.problem.clone())),
        }
    }

    /// When a `Tick` is due.
    pub fn deadline(&self) -> Option<Millis> {
        let recording = self
            .recording
            .as_ref()
            .filter(|recording| !recording.stopping);
        let recording = recording.map(|recording| recording.since + self.patience(recording));
        let work = self.work.as_ref().and_then(|work| match work.kind {
            Kind::Transcribing { deadline, .. } => Some(deadline),
            // Hanging up always works.
            Kind::Typing { deadline } => (!work.cancelled).then_some(deadline),
        });
        let loading = self.loading.as_ref().map(|loading| loading.deadline);
        let tap = self.second_tap();
        let deadlines = recording.into_iter().chain(tap).chain(self.preview());
        let deadlines = deadlines.chain(self.previewing);
        deadlines.chain(work).chain(loading).min()
    }

    /// When it is too late for one.
    fn second_tap(&self) -> Option<Millis> {
        match self.recording.as_ref()?.hotkey {
            Hotkey::TappedOnce { until, .. } => Some(until),
            _ => None,
        }
    }

    /// When the next preview is due. Never while something else needs the engine.
    fn preview(&self) -> Option<Millis> {
        let recording = self.recording.as_ref()?;
        let is_wanted = self.config.orb && self.config.live_text;
        let is_quick = self.model.as_ref().is_some_and(|model| model.on_gpu);
        let is_free = self.work.is_none() && self.loading.is_none() && self.previewing.is_none();
        let is_open = recording.heard && !recording.stopping;
        (is_wanted && is_quick && is_free && is_open).then_some(self.next_preview)
    }

    fn patience(&self, recording: &Recording) -> Millis {
        let longest = Millis::from(self.config.max_seconds) * 1000;
        if recording.heard {
            longest
        } else {
            longest.min(NO_SOUND)
        }
    }

    pub fn handle(&mut self, event: Event, now: Millis) -> Vec<Effect> {
        let mut effects = Vec::new();
        match event {
            Event::Command(client, command) => self.command(client, command, now, &mut effects),
            Event::Config(client, config) => self.reload(client, config, now, &mut effects),
            Event::Sound(take) => {
                if let Some(recording) = self.recording.as_mut().filter(|it| it.take == take) {
                    recording.heard = true;
                    self.next_preview = now + PREVIEWS;
                }
            }
            Event::Recorded(take, recorded) => self.recorded(take, recorded, now, &mut effects),
            Event::Previewed => {
                self.previewing = None;
                self.next_preview = now + PREVIEWS;
            }
            Event::Transcribed(result) => self.transcribed(result, now, &mut effects),
            Event::Typed(result) => {
                let cancelled = self.work.take().is_none_or(|work| work.cancelled);
                if result.is_err() && !cancelled {
                    effects.push(Effect::Notify(Notice::TypingFailed));
                }
            }
            Event::Loaded(loaded) => self.loaded(loaded, now, &mut effects),
            Event::Tick => self.tick(now, &mut effects),
        }
        self.transcribe_next(now, &mut effects);
        if self.preview().is_some_and(|due| now >= due)
            && let Some(recording) = &self.recording
        {
            effects.push(Effect::Preview(recording.take));
            self.previewing = Some(now + TRANSCRIBING + CANCELLING);
        }
        self.report_status(&mut effects);
        effects
    }

    fn command(
        &mut self,
        client: Client,
        command: Command,
        now: Millis,
        effects: &mut Vec<Effect>,
    ) {
        let answer = match command {
            Command::Start => self.start(now, effects).map(|()| Answer::Done),
            Command::Stop => {
                self.stop(now, effects);
                Ok(Answer::Done)
            }
            Command::Toggle => self.toggle(now, effects).map(|()| Answer::Done),
            Command::Cancel => {
                self.cancel(now, effects);
                Ok(Answer::Done)
            }
            Command::Status { .. } => Ok(Answer::Status(self.status())),
            Command::History => Ok(Answer::History(self.history.entries())),
            Command::Type(number) => self.type_again(number, now, effects).map(|()| Answer::Done),
            Command::Text(number) => self
                .history
                .text(number)
                .map(|text| Answer::Text(text.into())),
            Command::Clear => {
                self.history.clear();
                Ok(Answer::Done)
            }
            Command::Use(name) => match check_model_name(&name).and_then(|()| self.check_free()) {
                Ok(()) => return self.load(name, self.config.device, Some(client), now, effects),
                Err(error) => Err(error),
            },
            Command::Reload => Err("the daemon has to read the config first".into()),
        };
        effects.push(Effect::Reply(client, answer));
    }

    fn start(&mut self, now: Millis, effects: &mut Vec<Effect>) -> Result<(), String> {
        // First, as a held key can go on repeating while a recording still ends.
        if let Some(quiet) = self.quiet.as_mut().filter(|quiet| now < quiet.until) {
            if quiet.held {
                quiet.until = now + WHILE_HELD;
            }
            self.may_repeat = Some(now + WHILE_HELD);
            return Ok(());
        }
        self.forget_single_tap(now, effects);
        if let Some(recording) = self.recording.as_mut() {
            if recording.stopping {
                self.may_repeat = Some(now + WHILE_HELD);
            }
            match recording.hotkey {
                Hotkey::TappedOnce { is_released, .. } => {
                    recording.hotkey = Hotkey::TappedTwice {
                        since: now,
                        is_released,
                    };
                }
                Hotkey::TappedTwice {
                    is_released: true, ..
                } => {
                    self.expect_held_key(now);
                    self.stop_recording(effects);
                }
                _ => {}
            }
            return Ok(());
        }
        let problem = if self.model.is_none() && self.loading.is_none() {
            Some(Notice::NoModel)
        } else if self.waiting.is_some() {
            Some(Notice::Busy)
        } else {
            None
        };
        if let Some(notice) = problem {
            // A held key would show it 40 times a second.
            self.expect_held_key(now);
            effects.push(Effect::Notify(notice));
            return Err(notice.message().into());
        }
        self.last_take += 1;
        let take = self.last_take;
        self.recording = Some(Recording {
            take,
            since: now,
            heard: false,
            stopping: false,
            hotkey: if self.may_repeat.is_some_and(|until| now < until) {
                Hotkey::HeldLonger
            } else {
                Hotkey::Held
            },
            ended: None,
        });
        effects.push(Effect::Record(take));
        Ok(())
    }

    fn stop(&mut self, now: Millis, effects: &mut Vec<Effect>) {
        self.may_repeat = None;
        if let Some(recording) = self.recording.as_mut().filter(|it| !it.stopping) {
            match &mut recording.hotkey {
                Hotkey::Held if now < recording.since + TAP => {
                    recording.hotkey = Hotkey::TappedOnce {
                        until: now + SECOND_TAP,
                        is_released: false,
                    };
                    return;
                }
                Hotkey::Held | Hotkey::HeldLonger => {}
                Hotkey::TappedTwice {
                    since,
                    is_released: false,
                } if now >= *since + TAP => {}
                Hotkey::TappedOnce { is_released, .. }
                | Hotkey::TappedTwice { is_released, .. } => {
                    *is_released = true;
                    return;
                }
            }
        }
        self.stop_now(now, effects);
    }

    fn stop_now(&mut self, now: Millis, effects: &mut Vec<Effect>) {
        self.quiet = Some(Quiet {
            until: now + AFTER_STOP,
            held: false,
        });
        self.stop_recording(effects);
    }

    fn stop_recording(&mut self, effects: &mut Vec<Effect>) {
        if let Some(recording) = self
            .recording
            .as_mut()
            .filter(|recording| !recording.stopping)
        {
            recording.stopping = true;
            recording.hotkey = Hotkey::Held;
            effects.push(Effect::StopRecording(recording.take));
        }
    }

    /// One tap is an accident.
    fn forget_single_tap(&mut self, now: Millis, effects: &mut Vec<Effect>) {
        if self.second_tap().is_some_and(|until| now >= until)
            && let Some(recording) = self.recording.take()
        {
            effects.push(Effect::Discard(recording.take));
        }
    }

    fn toggle(&mut self, now: Millis, effects: &mut Vec<Effect>) -> Result<(), String> {
        let last = self.last_toggle.replace(now);
        if last.is_some_and(|last| now < last + BETWEEN_TOGGLES) {
            return Ok(());
        }
        if self.recording.is_some() {
            self.stop_now(now, effects);
            Ok(())
        } else {
            self.start(now, effects)?;
            if let Some(recording) = &mut self.recording {
                recording.hotkey = Hotkey::HeldLonger;
            }
            Ok(())
        }
    }

    fn cancel(&mut self, now: Millis, effects: &mut Vec<Effect>) {
        self.expect_held_key(now);
        let recording = self.recording.take().map(|recording| recording.take);
        let waiting = self.waiting.take().map(|waiting| waiting.take);
        effects.extend(recording.into_iter().chain(waiting).map(Effect::Discard));
        if let Some(work) = self.work.as_mut().filter(|work| !work.cancelled) {
            work.cancelled = true;
            effects.push(match &mut work.kind {
                Kind::Transcribing { deadline, .. } => {
                    // Not sooner, as some models only stop between long pieces.
                    *deadline = now.max(*deadline) + CANCELLING;
                    Effect::CancelTranscription
                }
                Kind::Typing { .. } => Effect::CancelTyping,
            });
        }
    }

    fn expect_held_key(&mut self, now: Millis) {
        self.quiet = Some(Quiet {
            until: now + WHILE_HELD,
            held: true,
        });
    }

    fn type_again(
        &mut self,
        number: Option<u64>,
        now: Millis,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        if self.work.is_some() {
            return Err("still working on a dictation".into());
        }
        let keys = self.keys(self.history.text(number)?);
        let keys = keys.map_err(|_| Notice::CannotType.message())?;
        self.type_keys(keys, now, effects);
        Ok(())
    }

    fn keys(&self, text: &str) -> Result<Vec<Key>, char> {
        let space = if self.config.trailing_space { " " } else { "" };
        keys(&format!("{text}{space}"))
    }

    fn type_keys(&mut self, keys: Vec<Key>, now: Millis, effects: &mut Vec<Effect>) {
        self.work = Some(Work {
            kind: Kind::Typing {
                deadline: now + TYPING + EACH_KEY * keys.len() as Millis,
            },
            cancelled: false,
        });
        effects.push(Effect::Type(keys));
    }

    fn recorded(&mut self, take: Take, recorded: Recorded, now: Millis, effects: &mut Vec<Effect>) {
        // Otherwise it was cancelled.
        let Some(recording) = self.recording.take_if(|recording| recording.take == take) else {
            return;
        };
        let mut ended = recording.ended;
        if recorded.by_itself && !recording.stopping {
            self.expect_held_key(now);
            ended = Some(Notice::MicrophoneLost);
        }
        if recorded.sound < ACCIDENT {
            effects.push(Effect::Discard(take));
            if ended.is_some() {
                effects.push(Effect::Notify(Notice::NoSound));
            }
            return;
        }
        // Nothing can wait already, because `start` would have refused.
        self.waiting = Some(Waiting {
            take,
            sound: recorded.sound,
            ended,
        });
    }

    fn transcribe_next(&mut self, now: Millis, effects: &mut Vec<Effect>) {
        if self.work.is_some() || self.loading.is_some() {
            return;
        }
        if let Some(Waiting { take, sound, ended }) = self.waiting.take() {
            if self.model.is_none() {
                effects.extend([Effect::Discard(take), Effect::Notify(Notice::NoModel)]);
                return;
            }
            let kind = Kind::Transcribing {
                deadline: now + TRANSCRIBING + sound,
                ended,
            };
            self.work = Some(Work {
                kind,
                cancelled: false,
            });
            effects.push(Effect::Transcribe(take));
        }
    }

    fn transcribed(
        &mut self,
        result: Result<Transcript, String>,
        now: Millis,
        effects: &mut Vec<Effect>,
    ) {
        let Some(Work {
            kind: Kind::Transcribing { ended, .. },
            cancelled: false,
        }) = self.work.take()
        else {
            return;
        };
        let Ok(Transcript { text, is_complete }) = result else {
            effects.push(Effect::Notify(Notice::TranscribingFailed));
            return;
        };
        let text = clean(&text, &self.config.replacements);
        if text.is_empty() {
            return;
        }
        let keys = self.keys(&text);
        self.history.add(text);
        let ended = ended.or((!is_complete).then_some(Notice::Incomplete));
        match (ended, keys) {
            (Some(notice), _) => effects.push(Effect::Notify(notice)),
            (None, Err(_)) => effects.push(Effect::Notify(Notice::CannotType)),
            (None, Ok(keys)) => self.type_keys(keys, now, effects),
        }
    }

    fn check_free(&self) -> Result<(), String> {
        if self.loading.is_some() {
            return Err("a model is still being loaded".into());
        }
        if self.recording.is_some() || self.waiting.is_some() || self.work.is_some() {
            return Err("still working on a dictation".into());
        }
        Ok(())
    }

    fn reload(
        &mut self,
        client: Client,
        config: Result<Config, String>,
        now: Millis,
        effects: &mut Vec<Effect>,
    ) {
        let config = match config.and_then(|config| self.check_free().map(|()| config)) {
            Ok(config) => config,
            Err(error) => return effects.push(Effect::Reply(client, Err(error))),
        };
        let loaded = self.model.as_ref().map(|model| model.name.as_str());
        let is_same = loaded == Some(&config.model) && self.config.device == config.device;
        self.history.set_limit(config.history);
        let (name, device) = (config.model.clone(), config.device);
        // Until the new model works, these still say what is loaded.
        self.config = Config {
            model: std::mem::take(&mut self.config.model),
            device: self.config.device,
            ..config
        };
        if is_same {
            effects.push(Effect::Reply(client, Ok(Answer::Done)));
        } else {
            self.load(name, device, Some(client), now, effects);
        }
    }

    fn load(
        &mut self,
        name: String,
        device: Device,
        client: Option<Client>,
        now: Millis,
        effects: &mut Vec<Effect>,
    ) {
        effects.push(Effect::Load(name.clone(), device));
        self.loading = Some(Loading {
            name,
            device,
            client,
            deadline: now + LOADING,
        });
    }

    fn loaded(&mut self, loaded: Loaded, now: Millis, effects: &mut Vec<Effect>) {
        let Some(loading) = self.loading.take() else {
            return;
        };
        self.model = loaded.model;
        // If there is another model, that one has no problem.
        self.problem = loaded.error.clone().filter(|_| self.model.is_none());
        if loaded.error.is_none() || self.model.is_none() {
            self.config.model = loading.name;
            self.config.device = loading.device;
        }
        if let Some(client) = loading.client {
            effects.push(Effect::Reply(
                client,
                loaded.error.map_or(Ok(Answer::Done), Err),
            ));
        }
        if self.model.is_none()
            && let Some(recording) = self.recording.take()
        {
            // Nothing could be done with it.
            if !recording.stopping {
                self.expect_held_key(now);
            }
            effects.extend([
                Effect::Discard(recording.take),
                Effect::Notify(Notice::NoModel),
            ]);
        }
    }

    fn tick(&mut self, now: Millis, effects: &mut Vec<Effect>) {
        let loading = self.loading.as_ref().map(|loading| loading.deadline);
        if loading
            .into_iter()
            .chain(self.previewing)
            .any(|it| now >= it)
        {
            effects.push(Effect::Abort);
        }
        self.forget_single_tap(now, effects);
        let is_over = |recording: &Recording| {
            !recording.stopping && now >= recording.since + self.patience(recording)
        };
        if self.recording.as_ref().is_some_and(is_over)
            && let Some(mut recording) = self.recording.take()
        {
            self.expect_held_key(now);
            if recording.heard {
                recording.stopping = true;
                recording.ended = Some(Notice::TooLong);
                effects.push(Effect::StopRecording(recording.take));
                self.recording = Some(recording);
            } else {
                effects.extend([
                    Effect::Discard(recording.take),
                    Effect::Notify(Notice::NoSound),
                ]);
            }
        }
        let Some(work) = self.work.as_mut() else {
            return;
        };
        match &mut work.kind {
            Kind::Transcribing { deadline, .. } if now >= *deadline => {
                if work.cancelled {
                    effects.push(Effect::Abort);
                } else {
                    work.cancelled = true;
                    *deadline = now + CANCELLING;
                    effects.extend([
                        Effect::CancelTranscription,
                        Effect::Notify(Notice::TookTooLong),
                    ]);
                }
            }
            Kind::Typing { deadline } if now >= *deadline && !work.cancelled => {
                work.cancelled = true;
                effects.extend([Effect::CancelTyping, Effect::Notify(Notice::TypingFailed)]);
            }
            _ => {}
        }
    }

    fn report_status(&mut self, effects: &mut Vec<Effect>) {
        let status = self.status();
        if self.last_status.as_ref() != Some(&status) {
            effects.push(Effect::Status(status.clone()));
            self.last_status = Some(status);
        }
    }
}
