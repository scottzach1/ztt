//! Whole dictations, as the daemon would see them.
#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "it is a test"
)]

mod harness;
mod random;

use ztt_core::config::{Config, Device};
use ztt_core::event::{Effect, Event, Loaded, Notice, Recorded, Transcript};
use ztt_core::message::{Answer, Command, State};

use harness::{ENOUGH, Test, model, typed};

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
    assert_eq!(test.after(5000, Command::Start), [Effect::StopRecording(1)]);
    let mut test = Test::new();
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
        failed: None,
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
fn nothing_goes_on_after_the_computer_slept() {
    let slept = Effect::Notify(Notice::Slept);
    // While it records.
    let mut test = Test::new();
    test.does(Command::Start);
    test.event(Event::Sound(1));
    assert_eq!(test.event(Event::Slept), [Effect::StopRecording(1)]);
    assert_eq!(test.event(Event::Slept), []);
    test.event(Event::Recorded(1, ENOUGH));
    assert_eq!(test.hears("one"), [Effect::Notify(Notice::Slept)]);

    // While it transcribes, with another one that waits.
    test.dictate(2);
    test.after(1000, Command::Start);
    test.event(Event::Sound(3));
    test.after(1000, Command::Stop);
    assert_eq!(test.event(Event::Slept), []);
    test.event(Event::Recorded(3, ENOUGH));
    assert_eq!(
        test.hears("two"),
        [Effect::Notify(Notice::Slept), Effect::Transcribe(3)]
    );
    assert_eq!(test.event(Event::Slept), []);
    assert_eq!(test.hears("three"), [Effect::Notify(Notice::Slept)]);

    // While it types.
    test.dictate(4);
    assert_eq!(test.hears("four"), [typed("four ")]);
    assert_eq!(test.event(Event::Slept), [Effect::CancelTyping, slept]);
    assert_eq!(test.event(Event::Typed(Err("hung up".into()))), []);
    assert_eq!(test.texts(), ["four", "three", "two", "one"]);

    // Before the microphone gives any sound.
    test.after(1000, Command::Start);
    let discarded = [Effect::Discard(5), Effect::Notify(Notice::Slept)];
    assert_eq!(test.event(Event::Slept), discarded);

    // While nothing goes on.
    assert_eq!(test.event(Event::Slept), []);
    test.dictate(6);
    assert_eq!(test.hears("five"), [typed("five ")]);
}

#[test]
fn finish_keeps_what_was_said_and_types_nothing() {
    let finished = Effect::Notify(Notice::Finished);
    // While it records, without the key.
    let mut test = Test::new();
    test.does(Command::Toggle);
    test.event(Event::Sound(1));
    assert_eq!(
        test.after(70_000, Command::Finish),
        [Effect::StopRecording(1)]
    );
    assert_eq!(test.does(Command::Finish), []);
    test.event(Event::Recorded(1, ENOUGH));
    // The computer can sleep right after it was locked.
    assert_eq!(test.event(Event::Slept), []);
    assert_eq!(test.hears("one"), [Effect::Notify(Notice::Finished)]);

    // While it transcribes.
    test.dictate(2);
    assert_eq!(test.does(Command::Finish), []);
    assert_eq!(test.hears("two"), [Effect::Notify(Notice::Finished)]);

    // While it types.
    test.dictate(3);
    assert_eq!(test.hears("three"), [typed("three ")]);
    assert_eq!(test.does(Command::Finish), [Effect::CancelTyping, finished]);
    assert_eq!(test.event(Event::Typed(Err("hung up".into()))), []);
    assert_eq!(test.texts(), ["three", "two", "one"]);

    // Before the microphone gives any sound, and while nothing goes on.
    test.after(1000, Command::Start);
    assert_eq!(test.does(Command::Finish), [Effect::Discard(4)]);
    // Its key is still held.
    assert_eq!(test.after(400, Command::Start), []);
    assert_eq!(test.after(5, Command::Stop), []);
    assert_eq!(test.does(Command::Finish), []);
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
        failed: Some(Notice::NoMicrophone),
    };
    assert_eq!(
        test.event(Event::Recorded(1, nothing)),
        [Effect::Discard(1), Effect::Notify(Notice::NoMicrophone)]
    );
    assert_eq!(test.after(25, Command::Start), []);

    assert_eq!(test.after(500, Command::Start), [Effect::Record(2)]);
    let some = Recorded {
        sound: 900,
        failed: Some(Notice::NoMicrophone),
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
