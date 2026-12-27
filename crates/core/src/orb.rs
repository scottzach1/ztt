//! What the orb looks like: a pill with bars that move with the voice, and above it what was said
//! so far.

use crate::look::Palette;
use crate::message::State;

/// Without the scale of the monitor, as everything here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

const WIDTH: u32 = 110;
const HEIGHT: u32 = 36;
/// The line of text above the pill.
pub const CAPTION: Size = Size {
    width: 680,
    height: 32,
};
/// What stays free between the text and each end of its box.
pub const PADDING: u32 = 14;
const GAP: u32 = 8;
const BARS: usize = 13;
/// Between the middles of two bars.
const STEP: f32 = 7.0;
const BAR: f32 = 3.0;
const LONGEST: f32 = 20.0;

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

/// Written text, in pixels.
pub struct Letters {
    /// How much they cover of each pixel, row by row.
    pub cover: Vec<u8>,
    /// Between which columns they are.
    pub start: f32,
    pub end: f32,
}

/// What was said so far, in a box of its own, ready to be shown.
pub struct Caption(Vec<u8>);

impl Caption {
    /// The letters are in `CAPTION`, with the scale.
    pub fn new(letters: &Letters, scale: u32, palette: &Palette) -> Self {
        let columns = (CAPTION.width * scale) as usize;
        let radius = CAPTION.height as f32 / 2.0;
        // The box ends with half circles around these.
        let inset = radius - PADDING as f32;
        let start = letters.start / scale as f32 + inset;
        let end = letters.end / scale as f32 - inset;
        // A single narrow letter gets a circle.
        let ends = [
            start.min(f32::midpoint(start, end)),
            end.max(f32::midpoint(start, end)),
        ];
        let pixel = |(index, letter): (usize, &u8)| {
            let x = ((index % columns) as f32 + 0.5) / scale as f32;
            let y = ((index / columns) as f32 + 0.5) / scale as f32;
            let distance = capsule(x, y - radius, ends, radius);
            let letter = f32::from(*letter) / 255.0;
            let below = cover(distance, scale) * 0.92 * (1.0 - letter);
            let background = palette
                .caption_edge
                .mix(palette.background, cover(distance + 1.0, scale));
            let (text, background) = (palette.text.0, background.0);
            let [red, green, blue] = [0, 1, 2].map(|it| text[it] * letter + background[it] * below);
            [blue, green, red, letter + below].map(|it| (it * 255.0).round() as u8)
        };
        Self(letters.cover.iter().enumerate().flat_map(pixel).collect())
    }
}

/// Of everything. The pill stays in the middle of the last rows.
pub fn size(has_caption: bool) -> Size {
    if has_caption {
        Size {
            height: CAPTION.height + GAP + HEIGHT,
            ..CAPTION
        }
    } else {
        Size {
            width: WIDTH,
            height: HEIGHT,
        }
    }
}

/// The pixels, in the format `Argb8888` of Wayland. `time` is in seconds.
pub fn draw(
    state: State,
    levels: &Levels,
    time: f32,
    scale: u32,
    caption: Option<&Caption>,
    palette: &Palette,
) -> Vec<u8> {
    let Size { width, height } = size(caption.is_some());
    let (columns, rows) = (width * scale, height * scale);
    let mut pixels = Vec::with_capacity((columns * rows * 4) as usize);
    if let Some(caption) = caption {
        pixels.extend(&caption.0);
        pixels.resize((columns * (height - HEIGHT) * scale * 4) as usize, 0);
    }
    let bars = bars(state, levels, time);
    let left = (width - WIDTH) / 2 * scale;
    for row in 0..HEIGHT * scale {
        for column in 0..columns {
            pixels.extend(match column.checked_sub(left) {
                Some(column) if column < WIDTH * scale => pill(column, row, scale, &bars, palette),
                _ => [0; 4],
            });
        }
    }
    pixels
}

fn pill(column: u32, row: u32, scale: u32, bars: &[Bar], palette: &Palette) -> [u8; 4] {
    let (width, height) = (WIDTH as f32, HEIGHT as f32);
    let x = (column as f32 + 0.5) / scale as f32;
    let y = (row as f32 + 0.5) / scale as f32;
    let inside = |inset: f32| {
        let radius = height / 2.0 - inset;
        let ends = [height / 2.0, width - height / 2.0];
        cover(capsule(x, y - height / 2.0, ends, radius), scale)
    };
    let mut colour = palette.edge.mix(palette.background, inside(1.5));
    for (middle, length, strength) in bars {
        let half = (length - BAR) / 2.0;
        let ends = [height / 2.0 - half, height / 2.0 + half];
        let distance = capsule(y, x - middle, ends, BAR / 2.0);
        colour = colour.mix(palette.bars, cover(distance, scale) * strength);
    }
    let alpha = inside(0.5) * 0.94;
    let byte = |value: f32| (value * alpha * 255.0).round() as u8;
    let [red, green, blue] = colour.0.map(byte);
    [blue, green, red, (alpha * 255.0).round() as u8]
}

/// The middle, length and strength.
type Bar = (f32, f32, f32);

fn bars(state: State, levels: &Levels, time: f32) -> [Bar; BARS] {
    std::array::from_fn(|index| {
        let from_middle = index.abs_diff(BARS / 2);
        let middle = WIDTH as f32 / 2.0 + (index as f32 - (BARS / 2) as f32) * STEP;
        let wave = 0.5 + 0.5 * (time * 6.0 - index as f32 * 0.6).sin();
        match state {
            State::Listening => {
                let shape = 1.0 - from_middle as f32 * 0.09;
                // It never stands still, so that it is seen when nobody speaks. It breathes from
                // the middle, unlike what comes afterwards.
                let breath = 0.5 + 0.5 * (time * 4.0 - from_middle as f32 * 0.5).sin();
                let level = (levels.0[from_middle] * shape).max(breath * shape * 0.2);
                (middle, BAR + level * (LONGEST - BAR), 1.0)
            }
            // Dots with a light that runs over them.
            State::Working => (middle, BAR, 0.15 + 0.4 * wave),
            _ => (middle, BAR, 0.3),
        }
    })
}

/// How much of a pixel something covers whose edge is this far from its middle, inside if it is
/// less than nothing. So edges are smooth.
fn cover(distance: f32, scale: u32) -> f32 {
    (0.5 - distance * scale as f32).clamp(0.0, 1.0)
}

/// How far a point is from a line between two places on the x axis with round ends.
fn capsule(x: f32, y: f32, ends: [f32; 2], radius: f32) -> f32 {
    let nearest = x.clamp(ends[0], ends[1]);
    (x - nearest).hypot(y) - radius
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{Desktop, Look, Theme};

    fn dark() -> Palette {
        Palette::new(&Look::default(), Desktop::default())
    }

    fn pixel(pixels: &[u8], x: u32, y: u32, scale: u32) -> &[u8] {
        let start = ((y * WIDTH * scale + x) * 4) as usize;
        &pixels[start..start + 4]
    }

    /// How much of it is bright.
    fn light(state: State, loudness: f32) -> usize {
        let mut levels = Levels::default();
        (0..10).for_each(|_| levels.add(loudness));
        let pixels = draw(state, &levels, 0.0, 1, None, &dark());
        pixels.chunks(4).filter(|it| it[1] > 180).count()
    }

    #[test]
    fn is_a_pill_of_the_right_size() {
        for scale in 1..=3 {
            let pixels = draw(
                State::Listening,
                &Levels::default(),
                0.0,
                scale,
                None,
                &dark(),
            );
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
    fn the_caption_is_above_the_pill() {
        for scale in 1..=3 {
            let (width, height) = (CAPTION.width * scale, CAPTION.height * scale);
            let mut cover = vec![0; (width * height) as usize];
            let (start, end) = (300 * scale, 380 * scale);
            let middle = height / 2 * width;
            cover[(middle + start) as usize] = 255;
            let letters = Letters {
                cover,
                start: start as f32,
                end: end as f32,
            };
            let caption = Caption::new(&letters, scale, &dark());
            let draw = |caption| {
                draw(
                    State::Opening,
                    &Levels::default(),
                    0.0,
                    scale,
                    caption,
                    &dark(),
                )
            };
            let pixels = draw(Some(&caption));
            let whole = size(true).height;
            assert_eq!(pixels.len() as u32, width * whole * scale * 4);
            let at = |index: u32| &pixels[index as usize * 4..][..4];
            assert_eq!(at(middle + start), [250, 247, 247, 255]);
            // The box has the same padding at both ends.
            let padding = PADDING * scale;
            for (inside, outside) in [
                (start - padding, start - padding - 1),
                (end + padding - 1, end + padding),
            ] {
                assert!(at(middle + inside)[3] > 100, "{scale}");
                assert!(at(middle + outside)[3] < 20, "{scale}");
            }
            assert!(
                pixels
                    .chunks(4)
                    .all(|it| it[..3].iter().all(|c| *c <= it[3]))
            );
            // The pill is the same as without.
            let first = (whole - HEIGHT) * scale * width + (width - WIDTH * scale) / 2;
            let row = (WIDTH * scale * 4) as usize;
            for (index, line) in draw(None).chunks(row).enumerate() {
                let start = (first as usize + index * width as usize) * 4;
                assert_eq!(&pixels[start..][..row], line);
            }
        }
    }

    #[test]
    fn the_shortest_caption_is_a_circle() {
        for (start, end) in [(340.0, 340.0), (339.0, 341.0)] {
            let letters = Letters {
                cover: vec![0; (CAPTION.width * CAPTION.height) as usize],
                start,
                end,
            };
            let Caption(pixels) = Caption::new(&letters, 1, &dark());
            let row = pixels.chunks(CAPTION.width as usize * 4).nth(16).unwrap();
            let covered = row.chunks(4).filter(|it| it[3] > 100).count() as u32;
            assert_eq!(covered, CAPTION.height);
        }
    }

    #[test]
    fn moves_with_the_voice() {
        let [silence, quiet, loud] = [0.0, 0.01, 0.1].map(|it| light(State::Listening, it));
        assert!(silence < quiet && quiet < loud, "{silence} {quiet} {loud}");
        assert_eq!(light(State::Working, 0.1), light(State::Working, 0.0));
    }

    #[test]
    fn is_only_bright_while_the_microphone_hears() {
        let is_bright = |state| {
            (0..20).all(|it| {
                let pixels = draw(
                    state,
                    &Levels::default(),
                    it as f32 / 10.0,
                    1,
                    None,
                    &dark(),
                );
                pixel(&pixels, WIDTH / 2, HEIGHT / 2, 1)[1] > 200
            })
        };
        assert!(is_bright(State::Listening));
        assert!(!is_bright(State::Opening) && !is_bright(State::Working));
    }

    #[test]
    fn each_state_can_be_told_apart_in_each_theme() {
        for theme in [Theme::Light, Theme::Dark] {
            let look = Look {
                theme,
                ..Look::default()
            };
            let palette = Palette::new(&look, Desktop::default());
            // How far the dot in the middle is from the background, at its strongest.
            let strength = |state| {
                let at = |time: u8| {
                    let time = f32::from(time) / 10.0;
                    let pixels = draw(state, &Levels::default(), time, 1, None, &palette);
                    let [dot, beside] =
                        [0, 4].map(|it| pixel(&pixels, WIDTH / 2 + it, HEIGHT / 2, 1)[1]);
                    dot.abs_diff(beside)
                };
                (0..20).map(at).max()
            };
            let [opening, working, listening] =
                [State::Opening, State::Working, State::Listening].map(strength);
            assert!(Some(40) < opening && opening < working && working < listening);
        }
    }

    #[test]
    fn moves_in_silence() {
        let at = |time| draw(State::Listening, &Levels::default(), time, 1, None, &dark());
        assert_ne!(at(0.0), at(0.3));
    }
}
