//! What the orb looks like: a dark pill with bars that move with the voice.

use crate::message::State;

pub const WIDTH: u32 = 132;
pub const HEIGHT: u32 = 36;
/// With text, and how much of that is for the text.
pub const WIDE: u32 = 640;
pub const TEXT: u32 = WIDE - WIDTH - 20;
const BARS: usize = 13;
/// Between the middles of two bars.
const STEP: f32 = 7.0;
const BAR: f32 = 3.0;
const LONGEST: f32 = 20.0;

type Colour = [f32; 3];
const BACKGROUND: Colour = [0.07, 0.07, 0.09];
const EDGE: Colour = [0.32, 0.32, 0.38];
const WHITE: Colour = [0.96, 0.96, 0.98];
const RED: Colour = [1.0, 0.27, 0.27];

/// The last levels of the voice, from 0 to 1. The newest is in the middle.
#[derive(Clone, Copy, Debug, Default)]
pub struct Levels([f32; BARS / 2 + 1]);

impl Levels {
    /// `loudness` is the root mean square of some samples.
    pub fn add(&mut self, loudness: f32) {
        // From a quiet room to somebody close, in decibels, which is how loud it seems.
        let decibels = 20.0 * loudness.max(1e-6).log10();
        let level = ((decibels + 55.0) / 40.0).clamp(0.0, 1.0);
        self.0.rotate_right(1);
        // It falls slower than it rises, which is calmer.
        self.0[0] = level.max(self.0[1] * 0.7);
    }
}

/// Whether there is something to show.
pub fn is_shown(state: State) -> bool {
    matches!(state, State::Opening | State::Listening | State::Working)
}

pub fn width(has_text: bool) -> u32 {
    if has_text { WIDE } else { WIDTH }
}

/// The pixels, in the format `Argb8888` of Wayland. `time` is in seconds. `text` says how
/// much the letters cover of each pixel, `TEXT` wide and `HEIGHT` high.
pub fn draw(state: State, levels: &Levels, time: f32, scale: u32, text: Option<&[u8]>) -> Vec<u8> {
    let columns = width(text.is_some()) * scale;
    let mut pixels = Vec::with_capacity((columns * HEIGHT * scale * 4) as usize);
    let (width, height) = ((columns / scale) as f32, HEIGHT as f32);
    let bars = bars(state, levels, time);
    let is_open = state == State::Listening;
    let dot = if is_open {
        // It breathes, so that it is seen when nobody speaks.
        0.8 + 0.2 * (time * 4.0).cos()
    } else {
        0.0
    };
    for row in 0..HEIGHT * scale {
        for column in 0..columns {
            let x = (column as f32 + 0.5) / scale as f32;
            let y = (row as f32 + 0.5) / scale as f32;
            let cover = |distance: f32| (0.5 - distance * scale as f32).clamp(0.0, 1.0);
            let pill = |inset: f32| {
                let radius = height / 2.0 - inset;
                capsule(x, y, [height / 2.0, width - height / 2.0], radius)
            };
            let mut colour = mix(EDGE, BACKGROUND, cover(pill(1.5)));
            let distance = (x - 17.0).hypot(y - height / 2.0) - 4.0;
            colour = mix(colour, RED, cover(distance) * dot);
            // Only text is further to the right.
            let bars = if column < WIDTH * scale {
                &bars[..]
            } else {
                &[]
            };
            for (middle, length, strength) in bars {
                let half = (length - BAR) / 2.0;
                let ends = [height / 2.0 - half, height / 2.0 + half];
                let distance = capsule(y, x - middle + height / 2.0, ends, BAR / 2.0);
                colour = mix(colour, WHITE, cover(distance) * strength);
            }
            if let (Some(text), Some(x)) = (text, column.checked_sub(WIDTH * scale))
                && x < TEXT * scale
            {
                let covered = text.get((row * TEXT * scale + x) as usize);
                colour = mix(colour, WHITE, f32::from(*covered.unwrap_or(&0)) / 255.0);
            }
            let alpha = cover(pill(0.5)) * 0.94;
            let byte = |value: f32| (value * alpha * 255.0).round() as u8;
            let [red, green, blue] = colour.map(byte);
            pixels.extend([blue, green, red, (alpha * 255.0).round() as u8]);
        }
    }
    pixels
}

/// The middle, length and strength of each bar.
fn bars(state: State, levels: &Levels, time: f32) -> [(f32, f32, f32); BARS] {
    std::array::from_fn(|index| {
        let from_middle = index.abs_diff(BARS / 2);
        let middle = 74.0 + (index as f32 - (BARS / 2) as f32) * STEP;
        let wave = 0.5 + 0.5 * (time * 6.0 - index as f32 * 0.6).sin();
        match state {
            State::Listening => {
                let shape = 1.0 - from_middle as f32 * 0.09;
                let level = levels.0[from_middle] * shape;
                (middle, BAR + level * (LONGEST - BAR), 1.0)
            }
            State::Working => (middle, BAR + wave * 4.0, 0.35 + 0.65 * wave),
            _ => (middle, BAR, 0.3),
        }
    })
}

/// How far a point is from a line between two places on the x axis with round ends, in
/// the middle of the height.
fn capsule(x: f32, y: f32, ends: [f32; 2], radius: f32) -> f32 {
    let nearest = x.clamp(ends[0], ends[1]);
    (x - nearest).hypot(y - HEIGHT as f32 / 2.0) - radius
}

fn mix(from: Colour, to: Colour, share: f32) -> Colour {
    std::array::from_fn(|index| from[index] + (to[index] - from[index]) * share)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(pixels: &[u8], x: u32, y: u32, scale: u32) -> &[u8] {
        let start = ((y * WIDTH * scale + x) * 4) as usize;
        &pixels[start..start + 4]
    }

    /// How much of it is bright.
    fn light(state: State, loudness: f32) -> usize {
        let mut levels = Levels::default();
        (0..10).for_each(|_| levels.add(loudness));
        let pixels = draw(state, &levels, 0.0, 1, None);
        pixels.chunks(4).filter(|it| it[1] > 180).count()
    }

    #[test]
    fn is_a_pill_of_the_right_size() {
        for scale in 1..=3 {
            let pixels = draw(State::Listening, &Levels::default(), 0.0, scale, None);
            assert_eq!(pixels.len() as u32, WIDTH * HEIGHT * scale * scale * 4);
            assert_eq!(pixel(&pixels, 0, 0, scale), [0; 4]);
            assert_eq!(pixel(&pixels, 40 * scale, 5 * scale, scale)[3], 240);
            // No colour is brighter than its alpha, as Wayland wants.
            assert!(
                pixels
                    .chunks(4)
                    .all(|it| it[..3].iter().all(|c| *c <= it[3]))
            );
        }
    }

    #[test]
    fn is_wider_with_text() {
        for scale in 1..=2 {
            let mut text = vec![0; (TEXT * HEIGHT * scale * scale) as usize];
            // The last column in the middle row.
            let middle = HEIGHT * scale / 2;
            text[((middle + 1) * TEXT * scale - 1) as usize] = 255;
            let pixels = draw(
                State::Listening,
                &Levels::default(),
                0.0,
                scale,
                Some(&text),
            );
            assert_eq!(pixels.len() as u32, WIDE * HEIGHT * scale * scale * 4);
            let green = |x| pixels[((middle * WIDE * scale + x) * 4 + 1) as usize];
            let last = (WIDTH + TEXT) * scale - 1;
            assert!(green(last) > 200 && green(last - 1) < 50 && green(last + 1) < 50);
        }
    }

    #[test]
    fn moves_with_the_voice() {
        let [silence, quiet, loud] = [0.0, 0.01, 0.1].map(|it| light(State::Listening, it));
        assert!(silence < quiet && quiet < loud, "{silence} {quiet} {loud}");
        assert_eq!(light(State::Working, 0.1), light(State::Working, 0.0));
    }

    #[test]
    fn is_red_only_while_the_microphone_hears() {
        let is_red = |state| {
            let pixels = draw(state, &Levels::default(), 0.0, 1, None);
            let middle = pixel(&pixels, 17, HEIGHT / 2, 1);
            middle[2] > 200 && middle[1] < 100
        };
        assert!(is_red(State::Listening));
        assert!(!is_red(State::Opening) && !is_red(State::Working));
    }
}
