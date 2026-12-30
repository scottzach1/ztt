//! Any order of events keeps the promises of docs/architecture.md.

use ztt_core::config::Config;
use ztt_core::event::{Effect, Event, Loaded, Notice, Recorded, Transcript};
use ztt_core::message::{Command, State};

use crate::harness::{Test, complete, model};

/// What the daemon would have going on.
#[derive(Default)]
struct World {
    /// Recordings that have not ended, and those of them that nobody has stopped.
    open: Vec<u64>,
    unstopped: Vec<u64>,
    samples: Vec<u64>,
    transcribing: bool,
    previewing: bool,
    typing: bool,
    loading: bool,
    /// After `finish` or a sleep, until somebody asks for more.
    is_quiet: bool,
    /// Who waits for the model.
    asked: Option<u64>,
}

impl World {
    /// Returns false if the daemon would end.
    fn carry_out(&mut self, effects: Vec<Effect>) -> bool {
        for effect in effects {
            match effect {
                Effect::Record(take) => {
                    self.is_quiet = false;
                    self.open.push(take);
                    self.unstopped.push(take);
                    self.samples.push(take);
                }
                Effect::StopRecording(take) => {
                    assert!(self.open.contains(&take));
                    self.unstopped.retain(|other| *other != take);
                }
                Effect::Discard(take) => {
                    for list in [&mut self.open, &mut self.unstopped, &mut self.samples] {
                        list.retain(|other| *other != take);
                    }
                }
                Effect::Transcribe(take) => {
                    assert!(!self.transcribing && !self.typing && !self.loading);
                    assert!(!self.open.contains(&take));
                    assert!(self.samples.contains(&take), "the samples are gone");
                    self.samples.retain(|other| *other != take);
                    self.transcribing = true;
                }
                Effect::Preview(take) => {
                    assert!(!self.transcribing && !self.previewing && !self.loading);
                    assert!(self.unstopped.contains(&take));
                    self.previewing = true;
                }
                Effect::Type(_) => {
                    assert!(!self.is_quiet, "it types into the lock screen");
                    assert!(!self.transcribing && !self.typing);
                    self.typing = true;
                }
                Effect::Load(..) => {
                    assert!(!self.transcribing && !self.typing && !self.loading);
                    assert!(self.open.is_empty());
                    self.loading = true;
                }
                Effect::CancelTranscription => assert!(self.transcribing),
                Effect::CancelTyping => assert!(self.typing),
                Effect::Abort => {
                    assert!(self.transcribing || self.loading || self.previewing);
                    return false;
                }
                Effect::Reply(..) | Effect::Status(_) | Effect::Notify(_) => {}
            }
        }
        assert!(self.open.len() <= 1, "two microphones are open");
        assert!(self.samples.len() <= 2, "samples are never forgotten");
        true
    }

    /// Something that the daemon is waiting for.
    fn answer(&mut self, mut pick: impl FnMut(u64) -> u64) -> Option<Event> {
        if self.previewing && pick(2) == 0 {
            self.previewing = false;
            Some(Event::Previewed)
        } else if !self.open.is_empty() {
            let take = self.open.remove(0);
            self.unstopped.clear();
            let recorded = Recorded {
                sound: pick(400),
                failed: (pick(4) == 0).then_some(Notice::NoMicrophone),
            };
            Some(Event::Recorded(take, recorded))
        } else if std::mem::take(&mut self.transcribing) {
            Some(Event::Transcribed(match pick(5) {
                0 => Err("no".into()),
                1 => Ok(complete("")),
                2 => Ok(Transcript {
                    is_complete: false,
                    ..complete("te")
                }),
                _ => Ok(complete("text")),
            }))
        } else if std::mem::take(&mut self.typing) {
            Some(Event::Typed(Ok(())))
        } else if std::mem::take(&mut self.loading) {
            let mut loaded = model("n");
            loaded.model.as_mut().unwrap().on_gpu = pick(2) == 0;
            Some(Event::Loaded(match pick(4) {
                0 => Loaded {
                    model: None,
                    error: Some("no".into()),
                },
                1 => Loaded {
                    error: Some("no".into()),
                    ..loaded
                },
                _ => loaded,
            }))
        } else {
            None
        }
    }

    /// Everyone gets one reply, and those who asked for a model only once it is loaded.
    fn check_replies(&mut self, asker: Option<u64>, was_loaded: bool, effects: &[Effect]) {
        let replied = effects.iter().filter_map(|effect| match effect {
            Effect::Reply(client, _) => Some(*client),
            _ => None,
        });
        let replied: Vec<u64> = replied.collect();
        if was_loaded {
            assert_eq!(replied, Vec::from_iter(self.asked.take()));
        } else if effects.iter().any(|it| matches!(it, Effect::Load(..))) {
            assert!(replied.is_empty());
            self.asked = asker;
        } else {
            assert_eq!(replied, Vec::from_iter(asker));
        }
    }
}

#[test]
fn random_events_keep_the_promises() {
    let mut random = 42_u64;
    let mut pick = move |below: u64| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (random >> 33) % below
    };
    'daemon: for _ in 0..1000 {
        let mut test = Test::loading("max_seconds = 10");
        let mut world = World {
            loading: true,
            ..World::default()
        };
        for client in 0..200 {
            test.now += [0, 5, 25, 120, 400, 2000][pick(6) as usize];
            let is_due = test.session.deadline().is_some_and(|it| it <= test.now);
            let mut asker = Some(client);
            let command = |command| Event::Command(client, command);
            let event = match pick(12) {
                _ if is_due => Event::Tick,
                0..3 => command(Command::Start),
                3 => command(Command::Stop),
                4 if pick(8) == 0 => Event::Slept,
                4 => command(Command::Toggle),
                5 if pick(3) == 0 => command(Command::Cancel),
                5 if pick(8) == 0 => command(Command::Finish),
                6 if pick(3) == 0 => {
                    command(Command::Use(["n", "o", "../n"][pick(3) as usize].into()))
                }
                7 if pick(3) == 0 => {
                    let texts = ["", "device = \"cpu\"", "model = \"n\"", "wrong"];
                    let text = format!("max_seconds = 10\n{}", texts[pick(4) as usize]);
                    Event::Config(client, Config::parse(&text))
                }
                8 if !world.open.is_empty() => Event::Sound(world.open[0]),
                9..12 => world.answer(&mut pick).unwrap_or(Event::Tick),
                _ => command(Command::Type(None)),
            };
            if !matches!(event, Event::Command(..) | Event::Config(..)) {
                asker = None;
            }
            let was_loaded = matches!(event, Event::Loaded(_));
            let has_finished = matches!(event, Event::Slept | Event::Command(_, Command::Finish));
            if has_finished {
                world.is_quiet = true;
            } else if matches!(event, Event::Command(_, Command::Type(_))) {
                world.is_quiet = false;
            }
            let effects = test.session.handle(event, test.now);
            world.check_replies(asker, was_loaded, &effects);
            if !world.carry_out(effects) {
                continue 'daemon;
            }
            assert!(!has_finished || world.unstopped.is_empty());
        }
        // Left alone, it closes the microphone after `max_seconds`.
        let latest = test.now + 10_000;
        let mut ticks = 0;
        while let Some(deadline) = test.session.deadline() {
            test.now = test.now.max(deadline);
            assert!(world.unstopped.is_empty() || test.now <= latest);
            ticks += 1;
            assert!(ticks < 10, "it never gets anywhere");
            if !world.carry_out(test.session.handle(Event::Tick, test.now)) {
                continue 'daemon;
            }
        }
        assert!(world.unstopped.is_empty(), "the microphone stays open");
        // And once everything has ended, it is ready for the next one.
        while let Some(event) = world.answer(&mut pick) {
            let effects = test.session.handle(event, test.now);
            assert!(world.carry_out(effects));
        }
        assert!(world.samples.is_empty());
        assert!(matches!(test.state(), State::Idle | State::NoModel));
        test.now += 10_000;
        let effects = test.does(Command::Use("n".into()));
        assert!(matches!(effects[..], [Effect::Load(..)]), "{effects:?}");
    }
}
