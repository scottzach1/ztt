//! Turns down what the computer plays while the microphone is open. A thread of its own does it,
//! so that a sound server that hangs keeps nobody waiting.

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::Child;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags};
use ztt_core::volume::{Dimmed, Levels, is_output, read, write};

use crate::wake::wait;
use crate::{files, programs};

const PATIENCE: Duration = Duration::from_secs(2);

pub struct Volume {
    /// None once it ends.
    orders: Option<mpsc::Sender<Option<u32>>>,
    thread: Option<JoinHandle<()>>,
    last: Option<u32>,
}

impl Volume {
    /// Also puts back what a daemon left behind that crashed.
    pub fn start() -> Result<Self, String> {
        let mut outputs = Outputs::left_behind(files::volume()?);
        let (sender, orders) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("volume".into())
            .spawn(move || {
                outputs.restore();
                while let Ok(order) = orders.recv() {
                    // Only the last one counts.
                    let order = orders.try_iter().last().unwrap_or(order);
                    outputs.restore();
                    if let Some(percent) = order {
                        outputs.dim(percent);
                    }
                }
                outputs.restore();
            })
            .map_err(|error| format!("cannot start the volume: {error}"))?;
        Ok(Self {
            orders: Some(sender),
            thread: Some(thread),
            last: None,
        })
    }

    /// To this many percent of what it was, or back. Never waits.
    pub fn set(&mut self, percent: Option<u32>) {
        if percent != self.last {
            self.last = percent;
            if let Some(orders) = &self.orders {
                let _ = orders.send(percent);
            }
        }
    }
}

/// Waits until the volume is back.
impl Drop for Volume {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            #[allow(clippy::disallowed_methods, reason = "the main loop is over")]
            let _ = thread.join();
        }
    }
}

/// Those that are turned down. More than one if one was unplugged meanwhile.
struct Outputs {
    dimmed: Vec<Dimmed>,
    /// The same, for the next daemon.
    file: PathBuf,
}

impl Outputs {
    fn left_behind(file: PathBuf) -> Self {
        let lines = files::read(&file).unwrap_or_default();
        let dimmed = lines.lines().filter_map(Dimmed::from_line).collect();
        Self { dimmed, file }
    }

    fn dim(&mut self, percent: u32) {
        let result = default_output().and_then(|output| {
            // Its real volume is the one from before that.
            if self.dimmed.iter().any(|it| it.output == output) {
                return Ok(());
            }
            let Some(mut dimmed) = Dimmed::new(&output, levels(&output)?, percent) else {
                return Ok(());
            };
            self.dimmed.push(dimmed.clone());
            // First, as it could crash in between.
            self.remember()?;
            set(&output, &dimmed.during)?;
            dimmed.settle(levels(&output)?);
            self.dimmed.pop();
            self.dimmed.push(dimmed);
            self.remember()
        });
        if let Err(error) = result {
            eprintln!("ztt: cannot turn down the volume: {error}");
        }
    }

    fn restore(&mut self) {
        if self.dimmed.is_empty() {
            return;
        }
        // One that is unplugged is tried again before and after each recording.
        self.dimmed.retain(|dimmed| match levels(&dimmed.output) {
            Ok(now) if dimmed.is_ours(&now) => set(&dimmed.output, &dimmed.before)
                .inspect_err(|error| eprintln!("ztt: cannot turn the volume up again: {error}"))
                .is_err(),
            Ok(_) => false,
            Err(_) => true,
        });
        if let Err(error) = self.remember() {
            eprintln!("ztt: {error}");
        }
    }

    fn remember(&self) -> Result<(), String> {
        let lines: String = self.dimmed.iter().map(Dimmed::to_line).collect();
        fs::write(&self.file, lines).map_err(|error| format!("{}: {error}", self.file.display()))
    }
}

fn default_output() -> Result<String, String> {
    let name = pactl(&["get-default-sink"])?;
    let name = name.trim();
    is_output(name)
        .then(|| name.into())
        .ok_or_else(|| "there is no output".into())
}

fn levels(output: &str) -> Result<Levels, String> {
    read(&pactl(&["get-sink-volume", output])?).ok_or_else(|| "pactl makes no sense".into())
}

fn set(output: &str, levels: &[u32]) -> Result<(), String> {
    let levels = write(levels);
    let mut args = vec!["set-sink-volume", output];
    args.extend(levels.iter().map(String::as_str));
    pactl(&args).map(drop)
}

fn pactl(args: &[&str]) -> Result<String, String> {
    let mut child = programs::pactl(args).map_err(|error| format!("pactl: {error}"))?;
    let printed = read_until(&mut child, Instant::now() + PATIENCE);
    if printed.is_err() {
        let _ = child.kill();
    }
    #[allow(clippy::disallowed_methods, reason = "only this thread waits")]
    let status = child.wait();
    match (printed, status) {
        (Ok(printed), Ok(status)) if status.success() => Ok(printed),
        (Err(error), _) | (_, Err(error)) => Err(format!("pactl: {error}")),
        _ => Err(format!("pactl {} failed", args[0])),
    }
}

fn read_until(child: &mut Child, deadline: Instant) -> io::Result<String> {
    let mut printed = Vec::new();
    let Some(pipe) = &mut child.stdout else {
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    loop {
        let mut fds = [PollFd::new(pipe, PollFlags::IN)];
        wait(&mut fds, Some(deadline))?;
        let has_something = !fds[0].revents().is_empty();
        if has_something {
            let mut buffer = [0; 1024];
            match pipe.read(&mut buffer)? {
                0 => return Ok(String::from_utf8_lossy(&printed).into_owned()),
                count => printed.extend_from_slice(&buffer[..count]),
            }
        }
        // Also if it never stops writing.
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
    }
}
