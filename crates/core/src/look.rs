//! The colours and the font of the orb, from the config and from the desktop.

use serde::Deserialize;

/// Red, green and blue, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Colour(pub [f32; 3]);

impl Eq for Colour {}

impl TryFrom<String> for Colour {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let digits = text.strip_prefix('#').unwrap_or_default();
        let is_hex = digits.len() == 6 && digits.chars().all(|it| it.is_ascii_hexdigit());
        let number = u32::from_str_radix(digits, 16).ok().filter(|_| is_hex);
        let number =
            number.ok_or_else(|| format!("{text:?} is not a colour such as \"#8839ef\""))?;
        let [_, rest @ ..] = number.to_be_bytes();
        Ok(Self(rest.map(|it| f32::from(it) / 255.0)))
    }
}

impl Colour {
    pub fn mix(self, to: Self, share: f32) -> Self {
        Self([0, 1, 2].map(|it| self.0[it] + (to.0[it] - self.0[it]) * share))
    }

    /// From 1 for the same to 21 for black on white, as WCAG defines it.
    fn contrast(self, other: Self) -> f32 {
        let [one, two] = [self, other].map(|it| {
            let [red, green, blue] = it.0.map(|part| {
                if part <= 0.04045 {
                    part / 12.92
                } else {
                    ((part + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
        });
        one.max(two) / one.min(two)
    }
}

/// With less contrast, nobody would see that the microphone is open.
const VISIBLE: f32 = 2.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// As the desktop says.
    #[default]
    Auto,
    Light,
    Dark,
}

/// Those that are not set have a default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colours {
    pub background: Option<Colour>,
    pub text: Option<Colour>,
    /// Of the bars and the edge.
    pub accent: Option<Colour>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    pub theme: Theme,
    /// A name for fontconfig.
    pub font: String,
    pub light: Colours,
    pub dark: Colours,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            font: "sans-serif".into(),
            light: Colours::default(),
            dark: Colours::default(),
        }
    }
}

impl Look {
    pub fn check(&self) -> Result<(), String> {
        if self.font.trim().is_empty() || self.font.contains(char::is_control) {
            return Err("the font needs a name without control characters".into());
        }
        for (theme, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
            let look = Self {
                theme,
                ..self.clone()
            };
            let palette = Palette::new(&look, Desktop::default());
            for (colour, what) in [(palette.text, "text"), (palette.bars, "accent")] {
                if colour.contrast(palette.background) < VISIBLE {
                    return Err(format!(
                        "the {what} of the {name} look is too close to its background"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// What the desktop says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Desktop {
    is_light: bool,
    accent: Option<Colour>,
}

impl Desktop {
    /// From what `busctl --json` prints for `org.freedesktop.appearance`.
    pub fn parse(json: &[u8]) -> Option<Self> {
        let json: serde_json::Value = serde_json::from_slice(json).ok()?;
        let settings = &json["data"][0]["org.freedesktop.appearance"];
        let accent = settings["accent-color"]["data"].as_array();
        let accent = accent.and_then(|all| {
            // Outside of this it means that there is none.
            let part = |it: &serde_json::Value| it.as_f64().filter(|it| (0.0..=1.0).contains(it));
            let parts: Option<Vec<f32>> = all.iter().map(|it| Some(part(it)? as f32)).collect();
            parts?.try_into().ok().map(Colour)
        });
        settings.is_object().then_some(Self {
            is_light: settings["color-scheme"]["data"] == 2,
            accent,
        })
    }
}

/// What the orb is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: Colour,
    pub text: Colour,
    pub bars: Colour,
    pub edge: Colour,
    /// Of the text, which is on windows that can have the same background.
    pub caption_edge: Colour,
}

impl Palette {
    pub fn new(look: &Look, desktop: Desktop) -> Self {
        let (is_light, accent) = match look.theme {
            Theme::Auto => (desktop.is_light, desktop.accent),
            Theme::Light => (true, None),
            Theme::Dark => (false, None),
        };
        let light = Colour([0.97, 0.97, 0.98]);
        let dark = Colour([0.07, 0.07, 0.09]);
        let (own, background, text) = if is_light {
            (look.light, light, dark)
        } else {
            (look.dark, dark, light)
        };
        let background = own.background.unwrap_or(background);
        let text = own.text.unwrap_or(text);
        // Nobody has chosen that of the desktop for this background.
        let accent = accent.filter(|it| it.contrast(background) >= VISIBLE);
        let accent = own.accent.or(accent);
        Self {
            background,
            text,
            bars: accent.unwrap_or(text),
            edge: background.mix(
                accent.unwrap_or(text),
                if accent.is_some() { 0.6 } else { 0.28 },
            ),
            caption_edge: background.mix(text, 0.18),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colour(text: &str) -> Colour {
        Colour::try_from(text.to_owned()).unwrap()
    }

    fn portal(settings: &str) -> Option<Desktop> {
        let json = format!(
            r#"{{"type":"a{{sa{{sv}}}}","data":[{{"org.freedesktop.appearance":{{{settings}}}}}]}}"#
        );
        Desktop::parse(json.as_bytes())
    }

    #[test]
    fn reads_colours() {
        assert_eq!(colour("#ff0080").0, [1.0, 0.0, 128.0 / 255.0]);
        for wrong in [
            "", "#", "ff0080", "#ff008", "#ff00800", "#gg0080", "#+f0080", "#é0080",
        ] {
            assert!(Colour::try_from(wrong.to_owned()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn follows_the_desktop() {
        let look = Look::default();
        let scheme = |number| portal(&format!(r#""color-scheme":{{"type":"u","data":{number}}}"#));
        let is_light = |desktop| {
            let palette = Palette::new(&look, desktop);
            palette.background.0[0] > palette.text.0[0]
        };
        assert!(is_light(scheme(2).unwrap()));
        // Dark, or no wish.
        assert!(!is_light(scheme(1).unwrap()) && !is_light(scheme(0).unwrap()));
        assert!(!is_light(Desktop::default()));
        // What the config says wins.
        let dark = Look {
            theme: Theme::Dark,
            ..Look::default()
        };
        assert_eq!(
            Palette::new(&dark, scheme(2).unwrap()),
            Palette::new(&look, Desktop::default())
        );
    }

    #[test]
    fn uses_an_accent() {
        let accent = r#""accent-color":{"type":"(ddd)","data":[0.5,0.25,1.0]}"#;
        let desktop = portal(accent).unwrap();
        let mut look = Look::default();
        assert_eq!(Palette::new(&look, desktop).bars.0, [0.5, 0.25, 1.0]);
        look.dark.accent = Some(colour("#cba6f7"));
        assert_eq!(Palette::new(&look, desktop).bars, colour("#cba6f7"));
        let none = r#""accent-color":{"type":"(ddd)","data":[-1.0,0.0,0.0]}"#;
        assert_eq!(portal(none), Some(Desktop::default()));
        let odd = r#""accent-color":{"type":"(ddd)","data":[0.1,"x",0.2,0.3]}"#;
        assert_eq!(portal(odd), Some(Desktop::default()));
    }

    #[test]
    fn everything_can_be_seen() {
        let contrast = |one, two| colour(one).contrast(colour(two));
        assert!((contrast("#000000", "#ffffff") - 21.0).abs() < 0.01);
        assert!((contrast("#8839ef", "#8839ef") - 1.0).abs() < 0.01);
        // Nearly white, on the light background and on the dark one.
        let pale = r#""accent-color":{"type":"(ddd)","data":[0.96,0.96,0.96]}"#;
        let light = portal(&format!(r#""color-scheme":{{"data":2}},{pale}"#)).unwrap();
        let palette = Palette::new(&Look::default(), light);
        assert_eq!(palette.bars, palette.text);
        let palette = Palette::new(&Look::default(), portal(pale).unwrap());
        assert_eq!(palette.bars, Colour([0.96; 3]));
    }

    #[test]
    fn ignores_what_is_no_answer() {
        for text in [
            "",
            "null",
            "{}",
            "[1]",
            r#"{"data":[]}"#,
            r#"{"data":[{}]}"#,
        ] {
            assert_eq!(Desktop::parse(text.as_bytes()), None, "{text}");
        }
        assert_eq!(portal(r#""color-scheme":7"#), Some(Desktop::default()));
    }
}
