//! A session with a clock that the tests set.

use ztt_core::config::Config;
use ztt_core::event::{Effect, Event, Loaded, Model, Recorded, Transcript};
use ztt_core::keys::keys;
use ztt_core::message::{Answer, Command, State};
use ztt_core::session::Session;

pub struct Test {
    pub session: Session,
    pub now: u64,
}

/// Without replies that say nothing and changes of the status.
pub fn important(effects: Vec<Effect>) -> Vec<Effect> {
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

pub fn model(name: &str) -> Loaded {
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

pub fn typed(text: &str) -> Effect {
    Effect::Type(keys(text).unwrap())
}

pub fn complete(text: &str) -> Transcript {
    Transcript {
        text: text.into(),
        is_complete: true,
    }
}

pub const ENOUGH: Recorded = Recorded {
    sound: 1000,
    by_itself: false,
};

impl Test {
    pub fn loading(config: &str) -> Self {
        let (session, effects) = Session::new(Config::parse(config).unwrap());
        assert!(matches!(important(effects)[..], [Effect::Load(..)]));
        Self {
            session,
            now: 10_000,
        }
    }

    pub fn with(config: &str) -> Self {
        let mut test = Self::loading(config);
        assert_eq!(test.event(Event::Loaded(model("m"))), []);
        test
    }

    pub fn new() -> Self {
        Self::with("")
    }

    pub fn event(&mut self, event: Event) -> Vec<Effect> {
        important(self.session.handle(event, self.now))
    }

    pub fn does(&mut self, command: Command) -> Vec<Effect> {
        self.event(Event::Command(1, command))
    }

    pub fn after(&mut self, wait: u64, command: Command) -> Vec<Effect> {
        self.now += wait;
        self.does(command)
    }

    /// Waits until the session wants to do something by itself.
    pub fn tick(&mut self) -> Vec<Effect> {
        self.now = self.session.deadline().expect("nothing would happen");
        self.event(Event::Tick)
    }

    pub fn state(&self) -> State {
        self.session.status().state
    }

    /// Up to the point where it is being transcribed.
    pub fn dictate(&mut self, take: u64) {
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

    pub fn hears(&mut self, text: &str) -> Vec<Effect> {
        self.event(Event::Transcribed(Ok(complete(text))))
    }

    pub fn texts(&mut self) -> Vec<String> {
        match &self.does(Command::History)[..] {
            [Effect::Reply(_, Ok(Answer::History(entries)))] => {
                entries.iter().map(|it| it.text.clone()).collect()
            }
            other => panic!("{other:?}"),
        }
    }
}
