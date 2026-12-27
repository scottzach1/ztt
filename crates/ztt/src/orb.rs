//! Shows at the bottom of the screen that the microphone is open. It gets no keys and no
//! clicks, and has no window unless there is something to show. Also what was said so far.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use ztt_core::look::{Look, Palette, Theme};
use ztt_core::message::State;
use ztt_core::orb::{CAPTION, Caption, Levels, PADDING, Size, draw, is_shown, size};

use crate::appearance::Appearance;
use crate::font::Font;
use crate::wake::{Inbox, Outbox, channel};
use crate::window::Screen;

/// 30 a second.
const FRAME: Duration = Duration::from_millis(33);

/// How loud the last samples were, from the recorder.
#[derive(Clone, Default)]
pub struct Loudness(Arc<AtomicU32>);

impl Loudness {
    pub fn set(&self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let sum: f32 = samples.iter().map(|it| it * it).sum();
        let loudness = (sum / samples.len() as f32).sqrt();
        self.0.store(loudness.to_bits(), Ordering::Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

enum Order {
    Show(State),
    Say(String),
    Look(Look),
}

pub struct Orb(Outbox<Order>);

impl Orb {
    /// Without one, everything else still works.
    pub fn start(loudness: Loudness, look: Look) -> Result<Self, String> {
        let (outbox, inbox) = channel()?;
        std::thread::Builder::new()
            .name("orb".into())
            .spawn(move || {
                if let Err(error) = run(&inbox, &loudness, look) {
                    eprintln!("ztt: cannot show the orb: {error}");
                }
            })
            .map_err(|error| format!("cannot start the orb: {error}"))?;
        Ok(Self(outbox))
    }

    /// Never waits.
    pub fn show(&self, state: State) {
        self.0.send(Order::Show(state));
    }

    /// What was said so far, or nothing.
    pub fn say(&self, text: String) {
        self.0.send(Order::Say(text));
    }

    /// From the next time that it is shown.
    pub fn look(&self, look: Look) {
        self.0.send(Order::Look(look));
    }
}

fn run(inbox: &Inbox<Order>, loudness: &Loudness, mut look: Look) -> Result<(), String> {
    let mut screen = Screen::connect()?;
    let mut state = State::Idle;
    let mut levels = Levels::default();
    // Since it is shown, as a long time would lose its fractions.
    let mut since = Instant::now();
    let mut text = Text::default();
    let mut appearance = Appearance::default();
    let mut next = since;
    let mut was_shown = false;
    loop {
        for order in inbox.take() {
            match order {
                Order::Show(new) => state = new,
                Order::Say(new) => text.set(new, &look.font),
                Order::Look(new) => {
                    if new.font != look.font {
                        text.font = None;
                    }
                    look = new;
                }
            }
        }
        let is_shown = is_shown(state);
        if !is_shown {
            screen.close();
            since = Instant::now();
            text.set(String::new(), &look.font);
            appearance.give_up();
        } else if !was_shown && look.theme == Theme::Auto {
            // As day and night can change it. Not for each window, as the compositor can close
            // them all.
            appearance.ask();
        }
        was_shown = is_shown;
        // Before that, the loudness is still that of the last recording.
        let is_listening = state == State::Listening;
        if !is_listening {
            levels = Levels::default();
        }
        let now = Instant::now();
        if is_shown && now >= next {
            next = now + FRAME;
            // Not more often either, as it closes at once if there is no monitor.
            screen.open(text.size());
            if is_listening {
                levels.add(loudness.get());
            }
            let palette = Palette::new(&look, appearance.answer());
            let time = since.elapsed().as_secs_f32();
            screen.draw(text.size(), |scale| {
                let caption = text.caption(scale, &palette);
                draw(state, &levels, time, scale, caption, &palette)
            })?;
        }
        screen.wait(inbox.fd(), is_shown.then_some(next))?;
    }
}

#[derive(Default)]
struct Text {
    text: String,
    /// Looked for once there is something to write. None inside if there is none.
    font: Option<Option<Font>>,
    /// Of `text`, for this scale and these colours.
    caption: Option<((u32, Palette), Caption)>,
}

impl Text {
    fn set(&mut self, text: String, font: &str) {
        if !text.is_empty() && self.font.is_none() {
            let font = Font::find(font);
            self.font = Some(
                font.inspect_err(|error| eprintln!("ztt: cannot show the text: {error}"))
                    .ok(),
            );
        }
        if text != self.text {
            self.text = text;
            self.caption = None;
        }
    }

    fn font(&self) -> Option<&Font> {
        let font = self.font.as_ref()?.as_ref();
        font.filter(|_| !self.text.is_empty())
    }

    fn size(&self) -> Size {
        size(self.font().is_some())
    }

    fn caption(&mut self, scale: u32, palette: &Palette) -> Option<&Caption> {
        let font = self.font()?;
        if self
            .caption
            .as_ref()
            .is_none_or(|it| it.0 != (scale, *palette))
        {
            let [width, height, margin] =
                [CAPTION.width, CAPTION.height, PADDING].map(|it| it * scale);
            let letters = font.write(&self.text, width, height, margin);
            let caption = Caption::new(&letters, scale, palette);
            self.caption = Some(((scale, *palette), caption));
        }
        self.caption.as_ref().map(|it| &it.1)
    }
}
