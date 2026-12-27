//! Whole dictations, as the daemon would see them.
#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "it is a test"
)]

use ztt_core::config::{Config, Device};
use ztt_core::keys::keys;
use ztt_core::message::{Answer, Command, State};
use ztt_core::session::{Effect, Event, Loaded, Model, Notice, Recorded, Session, Transcript};

struct Test {
    session: Session,
    now: u64,
}

/// Without replies that say nothing and changes of the status.
fn important(effects: Vec<Effect>) -> Vec<Effect> {
    let is_boring = |effect: &Effect| {
        matches!(
            effect,
            Effect::Status(_) | Effect::Reply(_, Ok(Answer::Done))
        )
    };
    effects
        .into_iter()
        .filter(|effect| !is_boring(effect))
        .collect()
}

fn model(name: &str) -> Loaded {
    let model = Model {
        name: name.into(),
        device: "GPU".into(),
        vocabulary: true,
        on_gpu: false,
        problem: None,
    };
    Loaded {
        model: Some(model),
        error: None,
    }
}

fn typed(text: &str) -> Effect {
    Effect::Type(keys(text).unwrap())
}

fn complete(text: &str) -> Transcript {
    Transcript {
        text: text.into(),
        is_complete: true,
    }
}

const ENOUGH: Recorded = Recorded {
    sound: 1000,
    by_itself: false,
};

impl Test {
    fn loading(config: &str) -> Self {
        let (session, effects) = Session::new(Config::parse(config).unwrap());
        assert!(matches!(important(effects)[..], [Effect::Load(..)]));
        Self {
            session,
            now: 10_000,
        }
    }

    fn with(config: &str) -> Self {
        let mut test = Self::loading(config);
        assert_eq!(test.event(Event::Loaded(model("m"))), []);
        test
    }

    fn new() -> Self {
        Self::with("")
    }

    fn event(&mut self, event: Event) -> Vec<Effect> {
        important(self.session.handle(event, self.now))
    }

    fn does(&mut self, command: Command) -> Vec<Effect> {
        self.event(Event::Command(1, command))
    }

    fn after(&mut self, wait: u64, command: Command) -> Vec<Effect> {
        self.now += wait;
        self.does(command)
    }

    /// Waits until the session wants to do something by itself.
    fn tick(&mut self) -> Vec<Effect> {
        self.now = self.session.deadline().expect("nothing would happen");
        self.event(Event::Tick)
    }

    fn state(&self) -> State {
        self.session.status().state
    }

    /// Up to the point where it is being transcribed.
    fn dictate(&mut self, take: u64) {
        assert_eq!(self.after(1000, Command::Start), [Effect::Record(take)]);
        assert_eq!(self.event(Event::Sound(take)), []);
        assert_eq!(
            self.after(1000, Command::Stop),
            [Effect::StopRecording(take)]
        );
        assert_eq!(
            self.event(Event::Recorded(take, ENOUGH)),
            [Effect::Transcribe(take)]
        );
    }

    fn hears(&mut self, text: &str) -> Vec<Effect> {
        self.event(Event::Transcribed(Ok(complete(text))))
    }

    fn texts(&mut self) -> Vec<String> {
        match &self.does(Command::History)[..] {
            [Effect::Reply(_, Ok(Answer::History(entries)))] => {
                entries.iter().map(|it| it.text.clone()).collect()
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn hold_to_talk() {
    let mut test = Test::new();
    assert_eq!(test.state(), State::Idle);
    assert_eq!(test.does(Command::Start), [Effect::Record(1)]);
    assert_eq!(test.state(), State::Opening);
    test.event(Event::Sound(1));
    assert_eq!(test.state(), State::Listening);
    // The key repeats.
    for _ in 0..100 {
        assert_eq!(test.after(25, Command::Start), []);
    }
    assert_eq!(test.after(5, Command::Stop), [Effect::StopRecording(1)]);
    assert_eq!(test.state(), State::Working);
    // Late repeats, during and after the end of the last word.
    assert_eq!(test.after(5, Command::Start), []);
    assert_eq!(
        test.event(Event::Recorded(1, ENOUGH)),
        [Effect::Transcribe(1)]
    );
    assert_eq!(test.after(100, Command::Start), []);
    assert_eq!(test.hears(" Hello\nthere. "), [typed("Hello there. ")]);
    assert_eq!(test.event(Event::Typed(Ok(()))), []);
    assert_eq!(test.state(), State::Idle);
    assert_eq!(test.texts(), ["Hello there."]);
    assert_eq!(test.session.deadline(), None);
    assert_eq!(test.after(300, Command::Start), [Effect::Record(2)]);
}

#[test]
fn two_taps_record_until_the_next_press() {
    let mut test = Test::new();
    assert_eq!(test.does(Command::Start), [Effect::Record(1)]);
    // The microphone stays open in between, so nothing is lost.
    assert_eq!(test.after(80, Command::Stop), []);
    assert_eq!(test.after(150, Command::Start), []);
    test.event(Event::Sound(1));
    assert_eq!(test.after(299, Command::Stop), []);
    assert_eq!(test.state(), State::Listening);
    test.now += 60_000;
    assert_eq!(test.does(Command::Start), [Effect::StopRecording(1)]);
    assert_eq!(
        test.event(Event::Recorded(1, ENOUGH)),
        [Effect::Transcribe(1)]
    );
    // That key is still held too, and must not start another one.
    for _ in 0..20 {
        assert_eq!(test.after(25, Command::Start), []);
    }
    assert_eq!(test.after(25, Command::Stop), []);
    assert_eq!(test.hears("long"), [typed("long ")]);
    test.event(Event::Typed(Ok(())));
    test.dictate(2);
}

#[test]
fn one_tap_is_an_accident() {
    let mut test = Test::new();
    assert_eq!(test.does(Command::Start), [Effect::Record(1)]);
    assert_eq!(test.after(299, Command::Stop), []);
    let tap = test.now;
    assert_eq!(test.tick(), [Effect::Discard(1)]);
    assert_eq!(test.now, tap + 300);
    assert_eq!(test.state(), State::Idle);
    // A second tap that is too late is a first one, also if the `Tick` is late too.
    assert_eq!(test.after(1, Command::Start), [Effect::Record(2)]);
    test.after(80, Command::Stop);
    assert_eq!(
        test.after(300, Command::Start),
        [Effect::Discard(2), Effect::Record(3)]
    );
    assert_eq!(test.after(300, Command::Stop), [Effect::StopRecording(3)]);
}

#[test]
fn two_taps_with_commands_in_the_wrong_order() {
    let mut test = Test::new();
    test.does(Command::Start);
    test.after(80, Command::Stop);
    assert_eq!(test.after(100, Command::Stop), []);
    assert_eq!(test.after(2, Command::Start), []);
    // The one that ends it, first in the right order.
    let mut other = Test::new();
    std::mem::swap(&mut test, &mut other);
    assert_eq!(
        other.after(5000, Command::Start),
        [Effect::StopRecording(1)]
    );
    test.does(Command::Start);
    test.after(80, Command::Stop);
    test.after(100, Command::Start);
    test.after(80, Command::Stop);
    assert_eq!(test.after(5000, Command::Stop), []);
    assert_eq!(test.after(2, Command::Start), [Effect::StopRecording(1)]);
}

#[test]
fn a_key_that_is_pressed_again_at_once_is_not_tapped() {
    let mut test = Test::new();
    test.does(Command::Start);
    test.event(Event::Sound(1));
    assert_eq!(test.after(2000, Command::Stop), [Effect::StopRecording(1)]);
    test.event(Event::Recorded(1, ENOUGH));
    // Too soon after the `stop`, so only a repeat of the key starts the recording.
    assert_eq!(test.after(100, Command::Start), []);
    assert_eq!(test.after(400, Command::Start), [Effect::Record(2)]);
    assert_eq!(test.after(150, Command::Stop), [Effect::StopRecording(2)]);
    assert_eq!(test.after(5, Command::Start), []);
    assert_eq!(test.state(), State::Working);

    // A late repeat does not spoil the taps after it.
    let mut test = Test::new();
    test.does(Command::Start);
    test.after(2000, Command::Stop);
    test.event(Event::Recorded(1, ENOUGH));
    assert_eq!(test.after(5, Command::Start), []);
    assert_eq!(test.after(500, Command::Start), [Effect::Record(2)]);
    assert_eq!(test.after(80, Command::Stop), []);

    // Nor does one that was let go again.
    let mut test = Test::new();
    test.does(Command::Start);
    test.after(2000, Command::Stop);
    test.event(Event::Recorded(1, ENOUGH));
    assert_eq!(test.after(5, Command::Start), []);
    assert_eq!(test.after(95, Command::Stop), []);
    assert_eq!(test.after(300, Command::Start), [Effect::Record(2)]);
    assert_eq!(test.after(80, Command::Stop), []);

    // The same if the recording takes long to end.
    let mut test = Test::new();
    test.does(Command::Start);
    test.after(2000, Command::Stop);
    assert_eq!(test.after(350, Command::Start), []);
    test.event(Event::Recorded(1, ENOUGH));
    assert_eq!(test.after(400, Command::Start), [Effect::Record(2)]);
    assert_eq!(test.after(200, Command::Stop), [Effect::StopRecording(2)]);
}

#[test]
fn a_stop_ends_what_toggle_started() {
    let mut test = Test::new();
    assert_eq!(test.does(Command::Toggle), [Effect::Record(1)]);
    assert_eq!(test.after(100, Command::Stop), [Effect::StopRecording(1)]);
}

#[test]
fn a_second_press_of_300_ms_is_held() {
    let mut test = Test::new();
    test.does(Command::Start);
    test.after(80, Command::Stop);
    test.after(150, Command::Start);
    assert_eq!(test.after(300, Command::Stop), [Effect::StopRecording(1)]);
}

#[test]
fn a_tap_before_holding_changes_nothing() {
    let mut test = Test::new();
    assert_eq!(test.does(Command::Start), [Effect::Record(1)]);
    assert_eq!(test.after(80, Command::Stop), []);
    assert_eq!(test.after(120, Command::Start), []);
    test.event(Event::Sound(1));
    test.now += 375;
    for _ in 0..100 {
        assert_eq!(test.after(25, Command::Start), []);
    }
    assert_eq!(test.after(5, Command::Stop), [Effect::StopRecording(1)]);
    // A repeat that the `stop` overtook.
    assert_eq!(test.after(5, Command::Start), []);
    assert_eq!(test.state(), State::Working);
    assert_eq!(
        test.event(Event::Recorded(1, ENOUGH)),
        [Effect::Transcribe(1)]
    );
}

#[test]
fn two_taps_end_like_any_other_recording() {
    let taps = || {
        let mut test = Test::with("max_seconds = 10");
        test.does(Command::Start);
        test.after(80, Command::Stop);
        test.after(80, Command::Start);
        test.event(Event::Sound(1));
        test.after(80, Command::Stop);
        test
    };
    assert_eq!(taps().does(Command::Cancel), [Effect::Discard(1)]);
    assert_eq!(taps().does(Command::Toggle), [Effect::StopRecording(1)]);
    let mut test = Test::new();
    test.does(Command::Start);
    test.after(80, Command::Stop);
    assert_eq!(test.does(Command::Toggle), [Effect::StopRecording(1)]);
    assert_eq!(test.session.deadline(), None, "it is not thrown away");
    let mut test = taps();
    assert_eq!(test.tick(), [Effect::StopRecording(1)]);
    test.event(Event::Recorded(1, ENOUGH));
    assert_eq!(test.hears("long"), [Effect::Notify(Notice::TooLong)]);
}

#[test]
fn tap_to_talk() {
    let mut test = Test::with("trailing_space = false");
    assert_eq!(test.does(Command::Toggle), [Effect::Record(1)]);
    assert_eq!(test.after(100, Command::Toggle), []);
    assert_eq!(test.after(300, Command::Toggle), [Effect::StopRecording(1)]);
    test.event(Event::Recorded(1, ENOUGH));
    assert_eq!(test.hears("Hi"), [typed("Hi")]);
    assert_eq!(test.after(300, Command::Toggle), [Effect::Record(2)]);
}

#[test]
fn a_stop_that_comes_first_does_not_leave_the_microphone_on() {
    let mut test = Test::new();
    assert_eq!(test.does(Command::Stop), []);
    assert_eq!(test.after(40, Command::Start), []);
    assert_eq!(test.state(), State::Idle);
    assert_eq!(test.after(260, Command::Start), [Effect::Record(1)]);
}

#[test]
fn an_accident_is_thrown_away() {
    let mut test = Test::new();
    test.does(Command::Start);
    test.after(80, Command::Stop);
    let short = Recorded {
        sound: 199,
        by_itself: false,
    };
    assert_eq!(test.event(Event::Recorded(1, short)), [Effect::Discard(1)]);
    assert_eq!(test.state(), State::Idle);
}

#[test]
fn silence_types_nothing() {
    let mut test = Test::new();
    test.dictate(1);
    assert_eq!(test.hears(" \n"), []);
    assert_eq!(test.texts(), [""; 0]);
    assert_eq!(test.state(), State::Idle);
}

#[test]
fn a_dictation_without_end_is_kept_but_not_typed() {
    let mut test = Test::with("max_seconds = 60");
    test.does(Command::Start);
    test.event(Event::Sound(1));
    let start = test.now;
    assert_eq!(test.tick(), [Effect::StopRecording(1)]);
    assert_eq!(test.now, start + 60_000);
    // The key is still held, and must not start another one.
    for _ in 0..100 {
        assert_eq!(test.after(25, Command::Start), []);
    }
    assert_eq!(
        test.event(Event::Recorded(1, ENOUGH)),
        [Effect::Transcribe(1)]
    );
    assert_eq!(test.after(25, Command::Start), []);
    assert_eq!(test.hears("secret"), [Effect::Notify(Notice::TooLong)]);
    assert_eq!(test.texts(), ["secret"]);
}

#[test]
fn a_silent_microphone_is_reported_once() {
    let mut test = Test::new();
    test.does(Command::Start);
    assert_eq!(
        test.tick(),
        [Effect::Discard(1), Effect::Notify(Notice::NoSound)]
    );
    assert_eq!(test.now, 13_000);
    for _ in 0..100 {
        assert_eq!(test.after(25, Command::Start), []);
    }
    assert_eq!(test.event(Event::Recorded(1, ENOUGH)), []);
    assert_eq!(test.after(500, Command::Start), [Effect::Record(2)]);
}

#[test]
fn a_microphone_that_goes_away() {
    let mut test = Test::new();
    test.does(Command::Start);
    let nothing = Recorded {
        sound: 0,
        by_itself: true,
    };
    assert_eq!(
        test.event(Event::Recorded(1, nothing)),
        [Effect::Discard(1), Effect::Notify(Notice::NoSound)]
    );
    assert_eq!(test.after(25, Command::Start), []);

    assert_eq!(test.after(500, Command::Start), [Effect::Record(2)]);
    let some = Recorded {
        sound: 900,
        by_itself: true,
    };
    assert_eq!(
        test.event(Event::Recorded(2, some)),
        [Effect::Transcribe(2)]
    );
    assert_eq!(
        test.hears("half a"),
        [Effect::Notify(Notice::MicrophoneLost)]
    );
    assert_eq!(test.texts(), ["half a"]);
}

#[test]
fn cancel_stops_whatever_goes_on() {
    let mut test = Test::new();
    test.does(Command::Start);
    assert_eq!(test.after(500, Command::Cancel), [Effect::Discard(1)]);
    // Its key is still held.
    for _ in 0..100 {
        assert_eq!(test.after(25, Command::Start), []);
    }
    assert_eq!(test.after(5, Command::Stop), []);
    assert_eq!(test.event(Event::Recorded(1, ENOUGH)), []);

    test.dictate(2);
    assert_eq!(test.does(Command::Cancel), [Effect::CancelTranscription]);
    assert_eq!(test.does(Command::Cancel), []);
    assert_eq!(test.hears("too late"), []);
    assert_eq!(test.texts(), [""; 0]);

    test.dictate(3);
    assert_eq!(test.hears("hello"), [typed("hello ")]);
    assert_eq!(test.does(Command::Cancel), [Effect::CancelTyping]);
    assert_eq!(test.event(Event::Typed(Err("cancelled".into()))), []);
    assert_eq!(test.state(), State::Idle);
}

#[test]
fn work_starts_only_after_what_was_cancelled_has_ended() {
    let mut test = Test::new();
    test.dictate(1);
    test.does(Command::Cancel);
    test.after(1000, Command::Start);
    test.event(Event::Sound(2));
    test.after(500, Command::Stop);
    assert_eq!(test.event(Event::Recorded(2, ENOUGH)), []);
    assert_eq!(
        test.event(Event::Transcribed(Err("cancelled".into()))),
        [Effect::Transcribe(2)]
    );
    assert_eq!(test.hears("second"), [typed("second ")]);
}

#[test]
fn one_can_wait_but_not_two() {
    let mut test = Test::new();
    test.dictate(1);
    test.after(1000, Command::Start);
    test.after(1000, Command::Stop);
    assert_eq!(test.event(Event::Recorded(2, ENOUGH)), []);
    let refused = test.after(1000, Command::Start);
    assert!(
        matches!(
            refused[..],
            [Effect::Notify(Notice::Busy), Effect::Reply(1, Err(_))]
        ),
        "{refused:?}"
    );
    assert_eq!(test.after(25, Command::Start), []);
    assert_eq!(test.hears("one"), [typed("one ")]);
    assert_eq!(test.event(Event::Typed(Ok(()))), [Effect::Transcribe(2)]);
}

#[test]
fn a_transcription_that_hangs() {
    let mut test = Test::new();
    test.dictate(1);
    let start = test.now;
    assert_eq!(
        test.tick(),
        [
            Effect::CancelTranscription,
            Effect::Notify(Notice::TookTooLong)
        ]
    );
    assert_eq!(test.now, start + 31_000, "it was a second long");
    assert_eq!(test.tick(), [Effect::Abort]);
    assert_eq!(test.now, start + 41_000);

    // Some models cannot stop at once, which is no reason to end the process sooner.
    let mut test = Test::new();
    test.dictate(1);
    let start = test.now;
    assert_eq!(
        test.after(100, Command::Cancel),
        [Effect::CancelTranscription]
    );
    assert_eq!(test.tick(), [Effect::Abort]);
    assert_eq!(test.now, start + 41_000);
}

#[test]
fn a_model_that_hangs_while_it_loads() {
    let mut test = Test::loading("");
    assert_eq!(test.tick(), [Effect::Abort]);
    assert_eq!(test.now, 300_000);

    let mut test = Test::new();
    let start = test.now;
    test.does(Command::Use("n".into()));
    assert_eq!(test.tick(), [Effect::Abort]);
    assert_eq!(test.now, start + 300_000);
}

#[test]
fn a_compositor_that_hangs() {
    let mut test = Test::new();
    test.dictate(1);
    test.hears("hello");
    let start = test.now;
    assert_eq!(
        test.tick(),
        [Effect::CancelTyping, Effect::Notify(Notice::TypingFailed)]
    );
    assert_eq!(test.now, start + 10_300, "it has six keys");
    assert_eq!(test.session.deadline(), None);
    assert_eq!(test.event(Event::Typed(Err("hung up".into()))), []);
    assert_eq!(test.state(), State::Idle);
}

#[test]
fn what_is_incomplete_is_kept_but_not_typed() {
    let mut test = Test::new();
    test.dictate(1);
    let transcript = Transcript {
        text: "do not".into(),
        is_complete: false,
    };
    assert_eq!(
        test.event(Event::Transcribed(Ok(transcript))),
        [Effect::Notify(Notice::Incomplete)]
    );
    assert_eq!(test.texts(), ["do not"]);
}

#[test]
fn what_cannot_be_typed_is_kept() {
    let mut test = Test::new();
    test.dictate(1);
    assert_eq!(
        test.hears("caf\u{e9}"),
        [Effect::Notify(Notice::CannotType)]
    );
    assert_eq!(test.texts(), ["caf\u{e9}"]);
    assert!(matches!(
        test.does(Command::Type(None))[..],
        [Effect::Reply(1, Err(_))]
    ));
}

#[test]
fn types_and_copies_earlier_ones() {
    let mut test = Test::with("[replacements]\n\"vet our\" = \"vetaur\"");
    for (take, text) in [(1, "vet our"), (2, "two")] {
        test.dictate(take);
        test.hears(text);
        assert!(
            matches!(
                test.does(Command::Type(None))[..],
                [Effect::Reply(1, Err(_))]
            ),
            "busy"
        );
        test.event(Event::Typed(Ok(())));
    }
    assert_eq!(test.does(Command::Type(Some(1))), [typed("vetaur ")]);
    test.event(Event::Typed(Ok(())));
    assert_eq!(
        test.does(Command::Text(None)),
        [Effect::Reply(1, Ok(Answer::Text("two".into())))]
    );
    test.does(Command::Clear);
    assert!(matches!(
        test.does(Command::Text(Some(1)))[..],
        [Effect::Reply(1, Err(_))]
    ));
}

#[test]
fn dictating_while_the_model_loads() {
    let mut test = Test::loading("");
    assert_eq!(test.state(), State::Loading);
    test.does(Command::Start);
    test.event(Event::Sound(1));
    test.after(1000, Command::Stop);
    assert_eq!(test.event(Event::Recorded(1, ENOUGH)), []);
    assert_eq!(
        test.event(Event::Loaded(model("m"))),
        [Effect::Transcribe(1)]
    );
}

#[test]
fn a_recording_ends_if_the_model_does_not_load() {
    let failed = || {
        Event::Loaded(Loaded {
            model: None,
            error: Some("no file".into()),
        })
    };
    let lost = |take| [Effect::Discard(take), Effect::Notify(Notice::NoModel)];
    let mut test = Test::loading("");
    test.does(Command::Start);
    assert_eq!(test.event(failed()), lost(1));
    assert_eq!(test.state(), State::NoModel);
    test.does(Command::Use("other".into()));
    test.event(failed());
    assert_eq!(test.session.status().model, "other");
    assert_eq!(test.after(400, Command::Start), [], "the key is held");
    assert!(matches!(
        test.after(1000, Command::Use("n".into()))[..],
        [Effect::Load(..)]
    ));

    // In the 150 ms after `stop`, and when it only waits.
    test.does(Command::Start);
    test.does(Command::Stop);
    assert_eq!(test.event(failed())[1..], lost(2), "after the reply");
    test.does(Command::Use("n".into()));
    test.after(1000, Command::Start);
    test.after(1000, Command::Stop);
    assert_eq!(test.event(Event::Recorded(3, ENOUGH)), []);
    assert_eq!(test.event(failed())[1..], lost(3), "after the reply");
}

#[test]
fn without_a_model() {
    let mut test = Test::loading("");
    test.does(Command::Start);
    test.after(1000, Command::Stop);
    test.event(Event::Recorded(1, ENOUGH));
    let failed = Loaded {
        model: None,
        error: Some("no file".into()),
    };
    assert_eq!(
        test.event(Event::Loaded(failed)),
        [Effect::Discard(1), Effect::Notify(Notice::NoModel)]
    );
    let status = test.session.status();
    assert_eq!(
        (status.state, status.problem.as_deref()),
        (State::NoModel, Some("no file"))
    );
    assert!(matches!(
        test.after(1000, Command::Start)[..],
        [Effect::Notify(_), Effect::Reply(1, Err(_))]
    ));
    assert_eq!(test.after(25, Command::Start), []);
}

#[test]
fn another_model() {
    let mut test = Test::new();
    test.does(Command::Start);
    assert!(
        matches!(
            test.does(Command::Use("n".into()))[..],
            [Effect::Reply(1, Err(_))]
        ),
        "busy"
    );
    test.does(Command::Cancel);

    let effects = test
        .session
        .handle(Event::Command(7, Command::Use("n".into())), test.now);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Reply(..))),
        "it only answers when done"
    );
    assert_eq!(test.state(), State::Loading);
    let effects = test.session.handle(Event::Loaded(model("n")), test.now);
    assert!(effects.contains(&Effect::Reply(7, Ok(Answer::Done))));
    assert_eq!(test.session.config().model, "n");

    test.does(Command::Use("broken".into()));
    let back = Loaded {
        error: Some("broken".into()),
        ..model("n")
    };
    assert_eq!(
        test.event(Event::Loaded(back)),
        [Effect::Reply(1, Err("broken".into()))]
    );
    assert_eq!(
        (test.state(), test.session.config().model.as_str()),
        (State::Idle, "n")
    );
    assert_eq!(test.session.status().problem, None, "n has none");

    // The config still has the old model, so going back to that on the CPU has to load it.
    let config = |text| Event::Config(1, Config::parse(text));
    test.event(config("model = \"broken\"\ndevice = \"cpu\""));
    test.event(Event::Loaded(Loaded {
        error: Some("broken".into()),
        ..model("n")
    }));
    assert_eq!(test.session.config().model, "n");
    assert_eq!(
        test.event(config("model = \"n\"\ndevice = \"cpu\"")),
        [Effect::Load("n".into(), Device::Cpu)]
    );
    test.event(Event::Loaded(model("n")));
    assert!(matches!(
        test.does(Command::Use("../n".into()))[..],
        [Effect::Reply(1, Err(_))]
    ));
}

#[test]
fn reading_the_config_again() {
    let mut test = Test::with("model = \"m\"");
    let same = Config::parse("model = \"m\"\ntrailing_space = false").unwrap();
    assert_eq!(test.event(Event::Config(1, Ok(same))), []);
    test.dictate(1);
    assert_eq!(test.hears("a"), [typed("a")]);
    test.event(Event::Typed(Ok(())));
    let cpu = Config::parse("model = \"m\"\ndevice = \"cpu\"").unwrap();
    assert!(matches!(
        test.event(Event::Config(1, Ok(cpu)))[..],
        [Effect::Load(..)]
    ));
    let wrong = test.event(Event::Config(2, Err("line 3".into())));
    assert_eq!(wrong, [Effect::Reply(2, Err("line 3".into()))]);
}

#[test]
fn shows_what_was_said_so_far() {
    let on_gpu = |config| {
        let mut test = Test::loading(config);
        let mut loaded = model("m");
        loaded.model.as_mut().unwrap().on_gpu = true;
        test.event(Event::Loaded(loaded));
        test.does(Command::Start);
        test.event(Event::Sound(1));
        test
    };
    let mut test = on_gpu("");
    assert_eq!(test.tick(), [Effect::Preview(1)]);
    // One at a time, and what comes next is that it takes too long.
    let start = 10_400;
    assert_eq!(test.session.deadline(), Some(start + 40_000));
    test.now += 100;
    assert_eq!(test.event(Event::Previewed), []);
    assert_eq!(test.tick(), [Effect::Preview(1)]);
    assert_eq!(test.now, start + 500);
    // The end does not wait for it, and the whole recording is transcribed.
    assert_eq!(test.after(10, Command::Stop), [Effect::StopRecording(1)]);
    let recorded = test.event(Event::Recorded(1, ENOUGH));
    assert_eq!(recorded, [Effect::Transcribe(1)]);
    assert_eq!(test.event(Event::Previewed), []);
    assert_eq!(test.hears("all"), [typed("all ")]);

    // If it hangs, the engine does not work any more, also when nobody needs the preview.
    let mut test = on_gpu("");
    assert_eq!(test.tick(), [Effect::Preview(1)]);
    assert_eq!(test.does(Command::Cancel), [Effect::Discard(1)]);
    assert_eq!(test.tick(), [Effect::Abort]);

    for config in ["orb = false", "live_text = false"] {
        // All that comes is `max_seconds`.
        assert_eq!(on_gpu(config).session.deadline(), Some(130_000));
    }
}

/// Any order of events keeps the promises of docs/architecture.md.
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
    /// Who waits for the model.
    asked: Option<u64>,
}

impl World {
    /// Returns false if the daemon would end.
    fn carry_out(&mut self, effects: Vec<Effect>) -> bool {
        for effect in effects {
            match effect {
                Effect::Record(take) => {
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
                by_itself: pick(4) == 0,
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
                4 => command(Command::Toggle),
                5 if pick(3) == 0 => command(Command::Cancel),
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
            let effects = test.session.handle(event, test.now);
            world.check_replies(asker, was_loaded, &effects);
            if !world.carry_out(effects) {
                continue 'daemon;
            }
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
