//! What `parec --verbose` says about the microphone while it records.

use crate::event::Notice;

/// What the sound server calls the default microphone.
const DEFAULT: &str = "@DEFAULT_SOURCE@";
/// Longer lines make no sense.
const LONGEST: usize = 1024;

/// Finds out why there is no microphone.
#[derive(Debug, Default)]
pub struct Report {
    is_default: bool,
    /// The start of a line whose end has not arrived.
    rest: Vec<u8>,
    trouble: Option<Notice>,
    last: String,
}

impl Report {
    /// With the name from the config, which is empty for the default microphone.
    pub fn new(microphone: &str) -> Self {
        Self {
            is_default: microphone.is_empty() || microphone == DEFAULT,
            ..Self::default()
        }
    }

    pub fn add(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' || byte == b'\r' {
                let line = std::mem::take(&mut self.rest);
                self.line(&String::from_utf8_lossy(&line));
            } else if self.rest.len() < LONGEST {
                self.rest.push(byte);
            }
        }
    }

    /// Why the recording has to end, or why it did.
    pub fn trouble(&self) -> Option<Notice> {
        self.trouble
    }

    /// The last line that says something, for the log.
    pub fn last(&self) -> &str {
        &self.last
    }

    fn line(&mut self, line: &str) {
        // The rest only clears the line of a terminal.
        let line = line.split('\x1b').next().unwrap_or_default().trim();
        // It says that many times a second.
        if line.is_empty() || line.starts_with("Time: ") {
            return;
        }
        self.last = line.chars().filter(|it| !it.is_control()).collect();
        let missing = if self.is_default {
            Notice::NoMicrophone
        } else {
            Notice::MicrophoneMissing
        };
        // Without a microphone, PulseAudio records what the speakers play. Only somebody who
        // has put that into the config wants it.
        let is_missing = if let Some(device) = line.strip_prefix("Connected to device ") {
            self.is_default && is_monitor(device)
        } else if let Some(device) = line.strip_prefix("Stream moved to device ") {
            is_monitor(device)
        } else {
            line == "Stream error: No such entity"
        };
        if is_missing {
            self.trouble = Some(missing);
        } else if line.starts_with("Connection failure: ") {
            self.trouble = Some(Notice::NoSoundServer);
        }
    }
}

/// Whether this is what an output plays. After the name come details in brackets.
fn is_monitor(device: &str) -> bool {
    let name = device.split(" (").next().unwrap_or_default();
    name.ends_with(".monitor")
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "Opening a recording stream with sample specification 'float32le 1ch \
        16000Hz' and channel map 'mono'.\nConnection established.\x1b[K\n";

    fn trouble(microphone: &str, printed: &str) -> Option<Notice> {
        let mut report = Report::new(microphone);
        report.add(START.as_bytes());
        // However it arrives.
        for piece in printed.as_bytes().chunks(7) {
            report.add(piece);
        }
        report.trouble()
    }

    #[test]
    fn a_microphone_is_no_trouble() {
        let printed = "Connected to device mic (index: 1, suspended: no).\n\
            Time: 0.020 sec; Latency: 0 usec.  \x1b[K\r\
            Stream moved to device other (2, not suspended).\x1b[K\n";
        for microphone in ["", DEFAULT, "mic"] {
            assert_eq!(trouble(microphone, printed), None);
        }
    }

    #[test]
    fn what_the_speakers_play_is_no_microphone() {
        let printed = "Connected to device speakers.monitor (index: 0, suspended: no).\n";
        assert_eq!(trouble("", printed), Some(Notice::NoMicrophone));
        assert_eq!(trouble(DEFAULT, printed), Some(Notice::NoMicrophone));
        // Unless somebody asks for it.
        assert_eq!(trouble("speakers.monitor", printed), None);
        assert_eq!(trouble("0", printed), None);
    }

    #[test]
    fn notices_that_the_microphone_was_unplugged() {
        let printed = "Connected to device mic (index: 1, suspended: no).\n\
            Stream moved to device speakers.monitor (0, not suspended).\x1b[K\n";
        assert_eq!(trouble("", printed), Some(Notice::NoMicrophone));
        assert_eq!(trouble("mic", printed), Some(Notice::MicrophoneMissing));
    }

    #[test]
    fn tells_a_missing_microphone_from_a_missing_server() {
        let missing = "Stream error: No such entity\n";
        assert_eq!(trouble("", missing), Some(Notice::NoMicrophone));
        assert_eq!(trouble("mic", missing), Some(Notice::MicrophoneMissing));
        let refused = "Connection failure: Connection refused\n\
            pa_context_connect() failed: Connection refused\n";
        assert_eq!(trouble("mic", refused), Some(Notice::NoSoundServer));
        assert_eq!(trouble("mic", "Stream error: Access denied\n"), None);
    }

    #[test]
    fn remembers_the_last_line_for_the_log() {
        let mut report = Report::new("");
        report.add(b"Stream error: \x07Access denied\x1b[K\nTime: 0.1 sec\r\n");
        assert_eq!(report.last(), "Stream error: Access denied");
        report.add(&[b'a'; 5000]);
        report.add(b"\n");
        assert_eq!(report.last().len(), LONGEST);
    }
}
