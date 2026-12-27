//! Letters for the orb.

use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use ab_glyph::{Font as _, FontVec, ScaleFont as _, point};

use crate::programs;

/// Of the height of the line.
const SIZE: f32 = 0.45;
/// Also of the height. Where the start of a long text disappears.
const FADE: f32 = 1.0;

pub struct Font(FontVec);

impl Font {
    /// The one that the user has chosen for everything.
    pub fn find() -> Result<Self, String> {
        let child = programs::font().map_err(|error| format!("fc-match: {error}"))?;
        #[allow(clippy::disallowed_methods, reason = "only the orb waits")]
        let output = child.wait_with_output();
        let path = output.map_err(|error| format!("fc-match: {error}"))?.stdout;
        let path = PathBuf::from(std::ffi::OsString::from_vec(path));
        let failed = |error: String| format!("{}: {error}", path.display());
        let bytes = std::fs::read(&path).map_err(|error| failed(error.to_string()))?;
        let font = FontVec::try_from_vec(bytes).map_err(|error| failed(error.to_string()))?;
        Ok(Self(font))
    }

    /// How much one line covers of each pixel. If it is too long, only its end is there.
    pub fn write(&self, text: &str, width: u32, height: u32) -> Vec<u8> {
        let line = height as f32;
        let units = self.0.units_per_em().unwrap_or(1000.0);
        // `ab_glyph` wants the height of the font instead of its size.
        let font = self
            .0
            .as_scaled(line * SIZE * self.0.height_unscaled() / units);
        let baseline = (line + font.ascent() + font.descent()) / 2.0;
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
        let hidden = (end - width as f32).max(0.0);
        let mut pixels = vec![0; (width * height) as usize];
        // One more, for what reaches out of its place.
        for (id, x) in glyphs.into_iter().filter(|it| it.1 > hidden - line) {
            let glyph = id.with_scale_and_position(font.scale(), point(x - hidden, baseline));
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            outline.draw(|x, y, covered| {
                let (x, y) = (bounds.min.x + x as f32, bounds.min.y + y as f32);
                if x < 0.0 || y < 0.0 || x >= width as f32 || y >= line {
                    return;
                }
                let fade = if hidden > 0.0 {
                    (x / (line * FADE)).min(1.0)
                } else {
                    1.0
                };
                let pixel = &mut pixels[(y as u32 * width + x as u32) as usize];
                *pixel = (covered * fade * 255.0).max(f32::from(*pixel)) as u8;
            });
        }
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_whatever_the_model_says() {
        // CI may have none.
        let Ok(font) = Font::find() else { return };
        let long = "word ".repeat(10_000);
        let odd = "\u{202e}\u{5d0}\u{1f600}e\u{301}\0\u{10ffff}\u{4e00}";
        for (width, height) in [(1, 1), (3, 500), (488, 36), (1952, 144)] {
            for text in ["", "a", odd, &long] {
                let pixels = font.write(text, width, height);
                assert_eq!(pixels.len(), (width * height) as usize);
            }
        }
        // The end of a long text is there, and its start fades out.
        let light = |pixels: &[u8], columns: std::ops::Range<usize>| -> u32 {
            let rows = pixels.chunks(488);
            rows.flat_map(|row| &row[columns.clone()])
                .map(|it| u32::from(*it))
                .sum()
        };
        let long = font.write(&"m".repeat(200), 488, 36);
        assert!(light(&long, 0..10) < light(&long, 470..480) / 2);
        let short = font.write("m", 488, 36);
        assert!(light(&short, 0..20) > 0 && light(&short, 40..488) == 0);
    }
}
