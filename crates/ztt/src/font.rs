//! Letters for the orb.

use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use ab_glyph::{Font as _, FontVec, ScaleFont as _, point};
use ztt_core::orb::Letters;

use crate::programs;

/// Of the height of the line.
const SIZE: f32 = 0.5;
/// Also of the height. Where the start of a long text disappears.
const FADE: f32 = 1.0;

pub struct Font(FontVec);

impl Font {
    /// The one that fits this name best, for fontconfig.
    pub fn find(name: &str) -> Result<Self, String> {
        let child = programs::font(name).map_err(|error| format!("fc-match: {error}"))?;
        #[allow(clippy::disallowed_methods, reason = "only the orb waits")]
        let output = child.wait_with_output();
        let path = output.map_err(|error| format!("fc-match: {error}"))?.stdout;
        Self::read(&PathBuf::from(std::ffi::OsString::from_vec(path)))
    }

    fn read(path: &Path) -> Result<Self, String> {
        let failed = |error: String| format!("{}: {error}", path.display());
        let bytes = std::fs::read(path).map_err(|error| failed(error.to_string()))?;
        let font = FontVec::try_from_vec(bytes).map_err(|error| failed(error.to_string()))?;
        Ok(Self(font))
    }

    /// One line in the middle. If it is too long, only its end is there. `margin` stays free at both ends.
    pub fn write(&self, text: &str, width: u32, height: u32, margin: u32) -> Letters {
        let line = height as f32;
        let units = self.0.units_per_em().unwrap_or(1000.0);
        // `ab_glyph` wants the height of the font instead of its size.
        let font = self
            .0
            .as_scaled(line * SIZE * self.0.height_unscaled() / units);
        // Capitals have as much space above as below, whatever the font says about its height.
        let capital = font.outline_glyph(font.scaled_glyph('H'));
        let capital = capital.map_or(line * SIZE * 0.7, |it| it.px_bounds().height());
        let baseline = ((line + capital) / 2.0).round();
        let mut end = 0.0;
        let mut last = None;
        let mut glyphs = Vec::new();
        for letter in text.chars() {
            let id = font.glyph_id(letter);
            end += last.map_or(0.0, |last| font.kern(last, id));
            glyphs.push((id, end));
            end += font.h_advance(id);
            last = Some(id);
        }
        let margin = margin as f32;
        let is_long = end > width as f32 - 2.0 * margin;
        let start = if is_long {
            width as f32 - margin - end
        } else {
            (width as f32 - end) / 2.0
        };
        let mut pixels = vec![0; (width * height) as usize];
        // One more, for what reaches out of its place.
        for (id, x) in glyphs.into_iter().filter(|it| start + it.1 > -line) {
            let glyph = id.with_scale_and_position(font.scale(), point(start + x, baseline));
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            outline.draw(|x, y, covered| {
                let (x, y) = (bounds.min.x + x as f32, bounds.min.y + y as f32);
                if x < 0.0 || y < 0.0 || x >= width as f32 || y >= line {
                    return;
                }
                let fade = if is_long {
                    ((x - margin) / (line * FADE)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let pixel = &mut pixels[(y as u32 * width + x as u32) as usize];
                *pixel = (covered * fade * 255.0).max(f32::from(*pixel)) as u8;
            });
        }
        Letters {
            cover: pixels,
            start: start.max(margin),
            end: start + end,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_whatever_the_model_says() {
        // Arch and Ubuntu. Others may have none. Not `find`, because a program that starts
        // holds the locks of the other tests for a moment.
        let places = ["TTF", "truetype/dejavu"].map(|it| format!("/usr/share/fonts/{it}"));
        let mut paths = places.iter().map(|it| Path::new(it).join("DejaVuSans.ttf"));
        let Some(path) = paths.find(|it| it.exists()) else {
            return;
        };
        let font = Font::read(&path).unwrap();
        let long = "word ".repeat(10_000);
        let odd = "\u{202e}\u{5d0}\u{1f600}e\u{301}\0\u{10ffff}\u{4e00}";
        for (width, height) in [(1, 1), (3, 500), (488, 36), (1952, 144)] {
            for text in ["", "a", odd, &long] {
                let letters = font.write(text, width, height, 14);
                assert_eq!(letters.cover.len(), (width * height) as usize);
            }
        }
        // The end of a long text is there, and its start fades out.
        let light = |letters: &Letters, columns: std::ops::Range<usize>| -> u32 {
            let rows = letters.cover.chunks(488);
            rows.flat_map(|row| &row[columns.clone()])
                .map(|it| u32::from(*it))
                .sum()
        };
        let long = font.write(&"m".repeat(200), 488, 36, 14);
        assert_eq!((long.start, long.end), (14.0, 474.0));
        assert!(light(&long, 0..30) < light(&long, 440..470) / 2);
        let short = font.write("m", 488, 36, 14);
        let (start, end) = (short.start, short.end);
        assert!(start > 230.0 && end < 258.0 && start + end == 488.0);
        assert!(light(&short, 230..258) > 0);
        assert!(light(&short, 0..230) + light(&short, 258..488) == 0);
    }
}
