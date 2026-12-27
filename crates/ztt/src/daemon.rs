//! The main loop. It tells the session what happens, and carries out what that decides.

use std::collections::{HashMap, VecDeque};
use std::os::unix::net::UnixStream;
use std::process::Child;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};
use ztt_core::event::{Client, Effect, Event, Loaded, Millis, Recorded, Take, Transcript};
use ztt_core::message::{Answer, Command, Reply, State, to_line};
use ztt_core::session::Session;
use ztt_core::text::clean;

use crate::cli::Failure;
use crate::engine::{Engine, PREVIEW};
use crate::orb::{Loudness, Orb};
use crate::recorder::Recording;
use crate::socket::Socket;
use crate::typist::Typist;
use crate::wake::{Inbox, Outbox, channel};
use crate::{files, programs};

/// What the other threads tell the main loop.
pub enum Message {
    Sound(Take),
    Recorded(Take, Recorded, Vec<f32>),
    Loaded(Loaded),
    /// What was said so far, unless that failed.
    Previewed(Take, Option<String>),
    Transcribed(Result<Transcript, String>),
    Typed(Result<(), String>),
}

struct Daemon {
    session: Session,
    socket: Socket,
    engine: Engine,
    typist: Typist,
    orb: Orb,
    loudness: Loudness,
    outbox: Outbox<Message>,
    since: Instant,
    recordings: HashMap<Take, Recording>,
    samples: HashMap<Take, Vec<f32>>,
    notifications: Vec<Child>,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.recordings.drain().for_each(|(_, it)| it.end());
    }
}

/// Returns when the compositor ends.
pub fn run() -> Result<(), Failure> {
    refuse_debugging().map_err(Failure::usage)?;
    protect_memory()?;
    let config = files::read_config().map_err(Failure::usage)?;
    let socket = Socket::bind(&files::socket()?)?;
    let compositor = files::compositor()?;
    let compositor = UnixStream::connect(&compositor)
        .map_err(|error| format!("{}: {error}", compositor.display()))?;
    let (outbox, inbox) = channel()?;
    let (session, effects) = Session::new(config);
    let loudness = Loudness::default();
    let look = session.config().look.clone();
    let mut daemon = Daemon {
        session,
        socket,
        engine: Engine::start(outbox.clone())?,
        typist: Typist::start(outbox.clone())?,
        orb: Orb::start(loudness.clone(), look)?,
        loudness,
        outbox,
        since: Instant::now(),
        recordings: HashMap::new(),
        samples: HashMap::new(),
        notifications: Vec::new(),
    };
    daemon.carry_out(effects);
    while daemon.wait(&compositor, &inbox)? {
        daemon.go_on(&inbox);
    }
    Ok(())
}

/// Libraries read these by themselves, and write to the disk or the journal what was said.
fn refuse_debugging() -> Result<(), String> {
    let mut names = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    match names.find(|name| name.starts_with("TRANSCRIBE_") || name == "WAYLAND_DEBUG") {
        Some(name) => Err(format!("${name} is set, which could reveal what is said")),
        None => Ok(()),
    }
}

/// Nothing that was said may reach the disk, not even if ztt crashes.
fn protect_memory() -> Result<(), String> {
    set_dumpable_behavior(DumpableBehavior::NotDumpable)
        .and_then(|()| {
            // Also for `parec`, which hears the same but starts dumpable again.
            let none = Rlimit {
                current: Some(0),
                maximum: Some(0),
            };
            setrlimit(Resource::Core, none)
        })
        .map_err(|error| format!("cannot turn off core dumps: {error}"))?;
    // The message of a panic can quote a text, and the journal is on disk.
    std::panic::set_hook(Box::new(|panic| match panic.location() {
        Some(place) => eprintln!("ztt: crashed at {place}"),
        None => eprintln!("ztt: crashed"),
    }));
    Ok(())
}

impl Daemon {
    fn now(&self) -> Millis {
        self.since.elapsed().as_millis() as Millis
    }

    /// Returns false once the compositor is gone.
    fn wait(&self, compositor: &UnixStream, inbox: &Inbox<Message>) -> Result<bool, String> {
        let session = self.session.deadline();
        let session = session.map(|deadline| self.since + Duration::from_millis(deadline));
        let is_notifying = !self.notifications.is_empty();
        let reap = is_notifying.then(|| Instant::now() + Duration::from_secs(1));
        let deadlines = session.into_iter().chain(self.socket.deadline());
        let deadline = deadlines.chain(reap).min();
        let timeout = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
        let timeout = timeout.and_then(|timeout| Timespec::try_from(timeout).ok());
        let mut fds = vec![
            // Nothing is ever asked of it, so all that can come is its end.
            PollFd::new(compositor, PollFlags::IN),
            PollFd::from_borrowed_fd(inbox.fd(), PollFlags::IN),
        ];
        let clients = self.socket.fds();
        fds.extend(clients.map(|(fd, flags)| PollFd::from_borrowed_fd(fd, flags)));
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) => Ok(fds[0].revents().is_empty()),
            Err(Errno::INTR) => Ok(true),
            Err(error) => Err(format!("poll: {error}")),
        }
    }

    fn go_on(&mut self, inbox: &Inbox<Message>) {
        self.notifications
            .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
        for message in inbox.take() {
            match message {
                Message::Sound(take) => self.handle(Event::Sound(take)),
                Message::Recorded(take, recorded, samples) => {
                    // Otherwise it was discarded.
                    if self.recordings.remove(&take).is_some() {
                        self.samples.insert(take, samples);
                    }
                    self.handle(Event::Recorded(take, recorded));
                }
                Message::Loaded(loaded) => {
                    let problem = loaded.model.iter().find_map(|it| it.problem.as_ref());
                    for problem in problem.into_iter().chain(&loaded.error) {
                        eprintln!("ztt: {problem}");
                    }
                    self.handle(Event::Loaded(loaded));
                }
                Message::Previewed(take, text) => {
                    // Otherwise it is over, and perhaps the next one goes on.
                    if let Some(text) = text
                        && self.recordings.contains_key(&take)
                    {
                        let replacements = &self.session.config().replacements;
                        self.orb.say(clean(&text, replacements));
                    }
                    self.handle(Event::Previewed);
                }
                Message::Transcribed(result) => {
                    if let Err(error) = &result
                        && !self.engine.is_cancelled()
                    {
                        eprintln!("ztt: cannot transcribe: {error}");
                    }
                    self.handle(Event::Transcribed(result));
                }
                Message::Typed(result) => {
                    let was_cancelled = self.typist.finish();
                    if let Err(error) = &result
                        && !was_cancelled
                    {
                        eprintln!("ztt: cannot type: {error}");
                    }
                    self.handle(Event::Typed(result));
                }
            }
        }
        self.socket.flush();
        for (client, command) in self.socket.serve() {
            match command {
                Ok(command) => self.command(client, command),
                Err(error) => self.reply(client, Err(error)),
            }
        }
        if self.session.deadline().is_some_and(|it| self.now() >= it) {
            self.handle(Event::Tick);
        }
    }

    fn command(&mut self, client: Client, command: Command) {
        match command {
            Command::Reload => {
                self.handle(Event::Config(client, files::read_config()));
                self.orb.look(self.session.config().look.clone());
            }
            Command::Status { follow: true } => match self.socket.follow(client) {
                Ok(()) => self.handle(Event::Command(client, command)),
                Err(error) => self.reply(client, Err(error)),
            },
            _ => self.handle(Event::Command(client, command)),
        }
    }

    fn handle(&mut self, event: Event) {
        let effects = self.session.handle(event, self.now());
        self.carry_out(effects);
    }

    fn carry_out(&mut self, effects: Vec<Effect>) {
        let mut effects = VecDeque::from(effects);
        while let Some(effect) = effects.pop_front() {
            if let Some(event) = self.act(effect) {
                effects.extend(self.session.handle(event, self.now()));
            }
        }
    }

    /// Returns what came of it, if that is known already.
    fn act(&mut self, effect: Effect) -> Option<Event> {
        match effect {
            Effect::Record(take) => {
                self.orb.say(String::new());
                let microphone = self.session.config().microphone.clone();
                match Recording::start(take, microphone, self.outbox.clone(), self.loudness.clone())
                {
                    Ok(recording) => drop(self.recordings.insert(take, recording)),
                    Err(error) => {
                        eprintln!("ztt: cannot record: {error}");
                        let nothing = Recorded {
                            sound: 0,
                            by_itself: true,
                        };
                        return Some(Event::Recorded(take, nothing));
                    }
                }
            }
            Effect::StopRecording(take) => {
                if let Some(recording) = self.recordings.get_mut(&take) {
                    recording.stop();
                }
            }
            Effect::Discard(take) => {
                self.recordings.remove(&take);
                self.samples.remove(&take);
                self.orb.say(String::new());
            }
            Effect::Load(name, device) => self.engine.load(name, device),
            Effect::Preview(take) => {
                let recording = self.recordings.get(&take);
                let samples = recording.map(|it| it.recent(PREVIEW)).unwrap_or_default();
                if samples.is_empty() {
                    // It has just ended by itself.
                    return Some(Event::Previewed);
                }
                let vocabulary = self.session.config().vocabulary.clone();
                self.engine.preview(take, samples, vocabulary);
            }
            Effect::Transcribe(take) => {
                let samples = self.samples.remove(&take).unwrap_or_default();
                let vocabulary = self.session.config().vocabulary.clone();
                self.engine.transcribe(samples, vocabulary);
            }
            Effect::CancelTranscription => self.engine.cancel(),
            Effect::Type(keys) => {
                if let Err(error) = self.typist.press(keys) {
                    eprintln!("ztt: cannot type: {error}");
                    return Some(Event::Typed(Err(error)));
                }
            }
            Effect::CancelTyping => self.typist.cancel(),
            Effect::Reply(client, result) => self.reply(client, result),
            Effect::Status(status) => {
                let is_wanted = self.session.config().orb;
                self.orb
                    .show(if is_wanted { status.state } else { State::Idle });
                if let Some(line) = line(Ok(Answer::Status(status))) {
                    self.socket.publish(&line);
                }
            }
            Effect::Notify(notice) => match programs::notify(notice.message()) {
                Ok(child) => self.notifications.push(child),
                Err(error) => eprintln!("ztt: notify-send: {error}. {}", notice.message()),
            },
            Effect::Abort => {
                eprintln!("ztt: the engine does not react, so ztt ends");
                std::process::abort();
            }
        }
        None
    }

    fn reply(&mut self, client: Client, result: Result<Answer, String>) {
        if let Some(line) = line(result) {
            self.socket.reply(client, &line);
        }
    }
}

fn line(result: Result<Answer, String>) -> Option<String> {
    let reply = Reply {
        version: env!("CARGO_PKG_VERSION").into(),
        result,
    };
    to_line(&reply).ok()
}
