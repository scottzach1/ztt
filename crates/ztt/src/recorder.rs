//! Records from the microphone, with one thread and one `parec` for each dictation.

use std::io::{self, ErrorKind, PipeReader, PipeWriter, Read, Write};
use std::process::Child;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use ztt_core::session::{Millis, Recorded, Take};

use crate::daemon::Message;
use crate::orb::Loudness;
use crate::programs;
use crate::wake::Outbox;

/// For the end of the last word.
const TAIL: Duration = Duration::from_millis(150);
const SAMPLES_PER_MILLI: usize = 16;

/// Dropping it ends the recording at once, also if that is because the daemon ends.
pub struct Recording {
    control: PipeWriter,
    samples: Samples,
    thread: JoinHandle<()>,
}

impl Recording {
    pub fn start(
        take: Take,
        microphone: String,
        outbox: Outbox<Message>,
        loudness: Loudness,
    ) -> io::Result<Self> {
        let (stop, control) = io::pipe()?;
        let samples = Samples::default();
        let sound = Sound {
            samples: samples.clone(),
            rest: Vec::new(),
            loudness,
        };
        let thread = std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || record(take, &microphone, stop, &outbox, sound))?;
        Ok(Self {
            control,
            samples,
            thread,
        })
    }

    /// The last samples, while it goes on.
    pub fn recent(&self, count: usize) -> Vec<f32> {
        self.samples.with(|samples| {
            let start = samples.len().saturating_sub(count);
            samples[start..].to_vec()
        })
    }

    /// The samples follow in a message, after a moment.
    pub fn stop(&mut self) {
        // It can only fail if the recording has just ended by itself.
        let _ = self.control.write_all(b".");
    }

    /// Ends it and waits until `parec` is gone, for when the daemon ends. Otherwise a
    /// microphone that hangs would keep it running.
    pub fn end(self) {
        drop(self.control);
        #[allow(clippy::disallowed_methods, reason = "the main loop is over")]
        let _ = self.thread.join();
    }
}

/// Never leaves `parec` running, however the recording ends.
struct Parec(Child);

impl Drop for Parec {
    fn drop(&mut self) {
        let _ = self.0.kill();
        #[allow(clippy::disallowed_methods, reason = "only the recorder waits")]
        let _ = self.0.wait();
    }
}

fn record(
    take: Take,
    microphone: &str,
    stop: PipeReader,
    outbox: &Outbox<Message>,
    mut sound: Sound,
) {
    let failed = |error: io::Error| eprintln!("ztt: cannot record with parec: {error}");
    let mut parec = match programs::parec(microphone) {
        Ok(child) => Some(Parec(child)),
        Err(error) => {
            failed(error);
            None
        }
    };
    let end = match parec.as_mut().and_then(|parec| parec.0.stdout.take()) {
        Some(pipe) => listen(pipe, stop, &mut sound, || {
            outbox.send(Message::Sound(take));
        }),
        None => Ok(End::ByItself),
    };
    let end = end.unwrap_or_else(|error| {
        failed(error);
        End::ByItself
    });
    // The microphone closes before anyone hears that the recording is over.
    drop(parec);
    let (before, by_itself) = match end {
        End::Stopped(before) => (before, false),
        End::ByItself => (sound.samples.with(|it| it.len()), true),
        End::Discarded => return,
    };
    let recorded = Recorded {
        sound: (before / SAMPLES_PER_MILLI) as Millis,
        by_itself,
    };
    outbox.send(Message::Recorded(
        take,
        recorded,
        sound.samples.with(std::mem::take),
    ));
}

enum End {
    /// With the number of samples until then.
    Stopped(usize),
    ByItself,
    Discarded,
}

/// Collects samples until something ends it.
fn listen(
    mut pipe: impl Read + std::os::fd::AsFd,
    mut stop: PipeReader,
    sound: &mut Sound,
    first: impl FnOnce(),
) -> io::Result<End> {
    let mut first = Some(first);
    let mut stopped: Option<(usize, Instant)> = None;
    let mut buffer = [0; 8192];
    loop {
        let timeout = stopped.map(|(_, until)| until.saturating_duration_since(Instant::now()));
        if let Some((before, _)) = stopped
            && timeout == Some(Duration::ZERO)
        {
            return Ok(End::Stopped(before));
        }
        let timeout = timeout.and_then(|timeout| Timespec::try_from(timeout).ok());
        let mut fds = [
            PollFd::new(&pipe, PollFlags::IN),
            PollFd::new(&stop, PollFlags::IN),
        ];
        match poll(&mut fds, timeout.as_ref()) {
            Err(Errno::INTR) => continue,
            result => result?,
        };
        let [has_sound, has_order] = fds.map(|fd| !fd.revents().is_empty());
        if has_order {
            match stop.read(&mut [0]) {
                Ok(0) => return Ok(End::Discarded),
                Ok(_) => stopped = Some((sound.samples.with(|it| it.len()), Instant::now() + TAIL)),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        if has_sound {
            match pipe.read(&mut buffer) {
                Ok(0) => {
                    return Ok(stopped.map_or(End::ByItself, |(before, _)| End::Stopped(before)));
                }
                Ok(count) => {
                    sound.add(&buffer[..count]);
                    if let Some(first) = first.take() {
                        first();
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

/// The recorder adds to them, and the main loop looks at them for a preview.
#[derive(Clone, Default)]
struct Samples(Arc<Mutex<Vec<f32>>>);

impl Samples {
    /// Only for something short, as the other one waits.
    fn with<T>(&self, act: impl FnOnce(&mut Vec<f32>) -> T) -> T {
        act(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[derive(Default)]
struct Sound {
    samples: Samples,
    /// The start of a sample whose end has not arrived.
    rest: Vec<u8>,
    loudness: Loudness,
}

impl Sound {
    fn add(&mut self, bytes: &[u8]) {
        self.rest.extend_from_slice(bytes);
        let (samples, rest) = self.rest.as_chunks();
        self.samples.with(|all| {
            let before = all.len();
            all.extend(samples.iter().copied().map(f32::from_le_bytes));
            self.loudness.set(&all[before..]);
        });
        self.rest = rest.to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_samples_together_that_arrive_in_pieces() {
        let wanted = [0.5f32, -1.0, 0.25];
        let bytes: Vec<u8> = wanted.iter().flat_map(|it| it.to_le_bytes()).collect();
        for size in 1..=bytes.len() {
            let mut sound = Sound::default();
            bytes.chunks(size).for_each(|piece| sound.add(piece));
            assert_eq!(sound.samples.with(|it| it.clone()), wanted, "{size}");
        }
    }
}
