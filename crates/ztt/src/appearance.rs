//! Whether the desktop is light or dark, and its accent colour. Nothing waits for the answer.

use std::io::{ErrorKind, Read};
use std::process::Child;
use std::time::{Duration, Instant};

use rustix::fs::{OFlags, fcntl_setfl};
use ztt_core::look::Desktop;

use crate::programs;

const PATIENCE: Duration = Duration::from_secs(2);
/// A real answer has less than 300 bytes.
const LONGEST: usize = 10_000;

#[derive(Default)]
pub struct Appearance {
    last: Desktop,
    question: Option<Question>,
}

struct Question {
    child: Child,
    json: Vec<u8>,
    until: Instant,
}

impl Appearance {
    /// Without the program, or if it fails, the last answer stays.
    pub fn ask(&mut self) {
        self.question = programs::appearance().ok().and_then(Question::new);
    }

    pub fn give_up(&mut self) {
        self.question = None;
    }

    /// The last one that came.
    pub fn answer(&mut self) -> Desktop {
        if self.question.as_mut().is_some_and(Question::is_over)
            && let Some(question) = self.question.take()
            && let Some(desktop) = Desktop::parse(&question.json)
        {
            self.last = desktop;
        }
        self.last
    }
}

impl Question {
    fn new(child: Child) -> Option<Self> {
        let question = Self {
            child,
            json: Vec::new(),
            until: Instant::now() + PATIENCE,
        };
        let pipe = question.child.stdout.as_ref()?;
        fcntl_setfl(pipe, OFlags::NONBLOCK).ok()?;
        Some(question)
    }

    fn is_over(&mut self) -> bool {
        let pipe = self.child.stdout.as_mut();
        pipe.is_none_or(|pipe| is_at_the_end(pipe, &mut self.json)) || Instant::now() >= self.until
    }
}

/// Never leaves the program running, nor its remains.
impl Drop for Question {
    fn drop(&mut self) {
        let _ = self.child.kill();
        #[allow(
            clippy::disallowed_methods,
            reason = "it was killed, so it ends at once"
        )]
        let _ = self.child.wait();
    }
}

/// Takes what is there. Something too long is cut off, which makes it no answer.
fn is_at_the_end(pipe: &mut impl Read, json: &mut Vec<u8>) -> bool {
    let mut buffer = [0; 1024];
    while json.len() < LONGEST {
        match pipe.read(&mut buffer) {
            Ok(0) => return true,
            Ok(count) => json.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return error.kind() != ErrorKind::WouldBlock,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_without_waiting() {
        let (mut pipe, mut other) = std::io::pipe().unwrap();
        fcntl_setfl(&pipe, OFlags::NONBLOCK).unwrap();
        let mut json = Vec::new();
        assert!(!is_at_the_end(&mut pipe, &mut json));
        other.write_all(b"{}").unwrap();
        assert!(!is_at_the_end(&mut pipe, &mut json));
        drop(other);
        assert!(is_at_the_end(&mut pipe, &mut json));
        assert_eq!(json, b"{}");
        // It does not go on for ever.
        assert!(is_at_the_end(&mut std::io::repeat(b' '), &mut json));
        assert!(json.len() < LONGEST + 1024);
    }
}
