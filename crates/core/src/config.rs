//! What the user can set in `config.toml`.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::look::Look;

pub const DEFAULT_MODEL: &str = "parakeet-unified-en-0.6b";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    /// Falls back to the CPU.
    #[default]
    Gpu,
    Cpu,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub model: String,
    pub device: Device,
    /// The name of a PulseAudio source, or empty for the default one.
    pub microphone: String,
    pub max_seconds: u32,
    /// Of what the computer plays, in percent of what it was.
    pub volume_while_recording: u32,
    pub trailing_space: bool,
    /// Show on the screen that the microphone is open.
    pub orb: bool,
    /// And what it hears, if the model is on the GPU.
    pub live_text: bool,
    /// Its colours and font.
    pub look: Look,
    /// How many dictations to remember.
    pub history: usize,
    /// The menu and its arguments. It gets one line for each entry.
    pub menu: Vec<String>,
    pub vocabulary: Vec<String>,
    pub replacements: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.into(),
            device: Device::Gpu,
            microphone: String::new(),
            max_seconds: 120,
            volume_while_recording: 100,
            trailing_space: true,
            orb: true,
            live_text: true,
            look: Look::default(),
            history: 50,
            menu: ["fuzzel", "--dmenu", "--prompt", "ztt "]
                .map(String::from)
                .into(),
            vocabulary: Vec::new(),
            replacements: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<(), String> {
        check_model_name(&self.model)?;
        if !(1..=600).contains(&self.max_seconds) {
            return Err("max_seconds must be from 1 to 600".into());
        }
        if self.volume_while_recording > 100 {
            return Err("volume_while_recording must be from 0 to 100".into());
        }
        if self.history > 500 {
            return Err("history can be at most 500".into());
        }
        if self.menu.first().is_none_or(String::is_empty) {
            return Err("menu must name a program".into());
        }
        // They become an argument of parec and strings for C.
        if self.microphone.contains(char::is_control) {
            return Err("microphone has a control character".into());
        }
        self.look.check()?;
        if self
            .vocabulary
            .iter()
            .any(|term| term.trim().is_empty() || term.contains(char::is_control))
        {
            return Err("vocabulary has an empty term or a control character".into());
        }
        if self.replacements.keys().any(|from| from.trim().is_empty()) {
            return Err("replacements cannot replace nothing".into());
        }
        if self
            .replacements
            .iter()
            .any(|(from, to)| format!("{from}{to}").contains(char::is_control))
        {
            return Err("replacements have a line break or another control character".into());
        }
        Ok(())
    }
}

/// A name is part of a path, so it must not lead anywhere else.
pub fn check_model_name(name: &str) -> Result<(), String> {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if name.is_empty() || name.len() > 100 || name.starts_with('.') || !name.chars().all(is_fine) {
        return Err(
            "a model name has only letters, digits, '.', '_' and '-', and no '.' in front".into(),
        );
    }
    Ok(())
}

/// The text of a config with another model, and everything else as the user wrote it.
pub fn with_model(text: &str, name: &str) -> Result<String, String> {
    let mut wanted = Config::parse(text)?;
    wanted.model = name.into();
    wanted.check()?;

    let new_line = format!("model = \"{name}\"");
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let top = lines
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .unwrap_or(lines.len());
    let is_model = |line: &String| {
        line.split_once('=')
            .is_some_and(|(key, _)| key.trim() == "model")
    };
    match lines[..top].iter().position(is_model) {
        Some(index) => {
            // A model name has no '#', so the first one starts a comment.
            let comment = lines[index]
                .find('#')
                .map(|start| lines[index][start..].to_owned());
            lines[index] =
                comment.map_or(new_line.clone(), |comment| format!("{new_line}  {comment}"));
        }
        None => lines.insert(0, new_line),
    }
    let changed = lines.join("\n") + "\n";
    // An unusual way to write it, such as a string over several lines, could fool the above.
    if Config::parse(&changed).as_ref() == Ok(&wanted) {
        Ok(changed)
    } else {
        Err(format!(
            "could not change the config, set model = \"{name}\" in it yourself"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_optional() {
        assert_eq!(Config::parse(""), Ok(Config::default()));
    }

    #[test]
    fn reads_the_example_in_the_docs() {
        let usage = include_str!("../../../docs/usage.md");
        let example = usage
            .split("```toml\n")
            .nth(1)
            .unwrap()
            .split("```")
            .next()
            .unwrap();
        let config = Config::parse(example).unwrap();
        assert_eq!(config.replacements["vet our"], "vetaur");
        let rest = Config {
            vocabulary: vec![],
            replacements: BTreeMap::new(),
            ..config
        };
        assert_eq!(rest, Config::default(), "the example shows the defaults");
    }

    #[test]
    fn refuses_mistakes() {
        for text in [
            "modell = \"x\"",
            "model = \"../x\"",
            "model = \"\"",
            "model = \".x\"",
            "device = \"tpu\"",
            "max_seconds = 0",
            "max_seconds = 601",
            "max_seconds = -1",
            "volume_while_recording = 101",
            "volume_while_recording = -1",
            "history = 501",
            "menu = []",
            "microphone = \"a\\nb\"",
            "vocabulary = [\" \"]",
            "vocabulary = [\"a\\u0000b\"]",
            "[replacements]\n\" \" = \"x\"",
            "[replacements]\n\"new line\" = \"\\n\"",
            "[other]",
            "[look]\ntheme = \"blue\"",
            "[look]\nfont = \"\"",
            "[look]\nlight = { text = \"red\" }",
            "[look]\ndark = { colour = \"#000000\" }",
            // Each of these is as light or dark as what is behind it.
            "[look]\nlight = { accent = \"#f0f0f0\" }",
            "[look]\ndark = { text = \"#202020\" }",
            "[look]\ndark = { background = \"#ffffff\" }",
        ] {
            assert!(Config::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn changes_only_the_model() {
        for (before, after) in [
            ("", "model = \"new\"\n"),
            ("model = \"old\"", "model = \"new\"\n"),
            (
                "# mine\nmodel=\"old\" # why\nhistory = 3\n",
                "# mine\nmodel = \"new\"  # why\nhistory = 3\n",
            ),
            ("history = 3\n", "model = \"new\"\nhistory = 3\n"),
            (
                "[replacements]\nmodel = \"x\"\n",
                "model = \"new\"\n[replacements]\nmodel = \"x\"\n",
            ),
            (
                "menu = [\n  \"rofi\",\n]\nmodel = \"old\"\n",
                "menu = [\n  \"rofi\",\n]\nmodel = \"new\"\n",
            ),
        ] {
            assert_eq!(with_model(before, "new").as_deref(), Ok(after), "{before}");
        }
    }

    #[test]
    fn leaves_a_config_alone_that_it_cannot_change() {
        assert!(with_model("model = \"\"\"\nold\"\"\"\n", "new").is_err());
        assert!(with_model("\"model\" = \"old\"", "new").is_err());
        assert!(with_model("", "../new").is_err());
    }
}
