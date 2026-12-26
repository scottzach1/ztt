//! The main loop. It tells the session what happens, and carries out what that decides.

use std::collections::{HashMap, VecDeque};
use std::os::unix::net::UnixStream;
use std::process::Child;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};
use ztt_core::message::{Answer, Command, Reply, to_line};
use ztt_core::session::{Client, Effect, Event, Loaded, Millis, Model, Recorded, Session, Take};

use crate::cli::Failure;
use crate::recorder::Recording;
use crate::socket::Socket;
use crate::wake::{Inbox, Outbox, channel};
use crate::{files, programs};

/// What the other threads tell the main loop.
pub enum Message {
    Sound(Take),
    Recorded(Take, Recorded, Vec<f32>),
}

struct Daemon {
    session: Session,
    socket: Socket,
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
    protect_memory()?;
    let config = files::read_config().map_err(Failure::usage)?;
    let socket = Socket::bind(&files::socket()?)?;
    let compositor = files::compositor()?;
    let compositor = UnixStream::connect(&compositor)
        .map_err(|error| format!("{}: {error}", compositor.display()))?;
    let (outbox, inbox) = channel()?;
    let (session, effects) = Session::new(config);
    let mut daemon = Daemon {
        session,
        socket,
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
            Command::Reload => self.handle(Event::Config(client, files::read_config())),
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
                let microphone = self.session.config().microphone.clone();
                match Recording::start(take, microphone, self.outbox.clone()) {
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
            }
            // #7 replaces these with the engine.
            Effect::Load(name, _) => {
                let model = Model {
                    name,
                    device: "none".into(),
                    vocabulary: false,
                    problem: Some("this version cannot transcribe yet".into()),
                };
                return Some(Event::Loaded(Loaded {
                    model: Some(model),
                    error: None,
                }));
            }
            Effect::Transcribe(take) => {
                self.samples.remove(&take);
                return Some(Event::Transcribed(Err("cannot transcribe yet".into())));
            }
            // And #8 this with the typist.
            Effect::Type(_) => return Some(Event::Typed(Err("cannot type yet".into()))),
            Effect::CancelTranscription | Effect::CancelTyping => {}
            Effect::Reply(client, result) => self.reply(client, result),
            Effect::Status(status) => {
                if let Some(line) = line(Ok(Answer::Status(status))) {
                    self.socket.publish(&line);
                }
            }
            Effect::Notify(notice) => match programs::notify(notice.message()) {
                Ok(child) => self.notifications.push(child),
                Err(error) => eprintln!("ztt: notify-send: {error}. {}", notice.message()),
            },
            Effect::Abort => {
                eprintln!("ztt: a transcription cannot be stopped, so ztt ends");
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
