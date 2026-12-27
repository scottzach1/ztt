//! How threads wait for several things at once, one of which is a message from another.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, PollFd, Timespec, eventfd, poll};
use rustix::io::Errno;
use rustix::time::{ClockId, clock_gettime};

/// What `slept` has to grow by to count, as the clocks are not read at the same time.
pub const NAP: Duration = Duration::from_secs(1);

/// Until one of these has something, or the deadline. A signal can also end it, and then none has.
pub fn wait(fds: &mut [PollFd], until: Option<Instant>) -> io::Result<()> {
    let timeout = until.map(|it| it.saturating_duration_since(Instant::now()));
    let timeout = timeout.and_then(|it| Timespec::try_from(it).ok());
    match poll(fds, timeout.as_ref()) {
        Ok(_) => Ok(()),
        Err(Errno::INTR) => {
            fds.iter_mut().for_each(PollFd::clear_revents);
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

pub struct Inbox<T> {
    messages: mpsc::Receiver<T>,
    bell: Arc<OwnedFd>,
}

pub struct Outbox<T> {
    messages: mpsc::Sender<T>,
    bell: Arc<OwnedFd>,
}

impl<T> Clone for Outbox<T> {
    fn clone(&self) -> Self {
        Self {
            messages: self.messages.clone(),
            bell: Arc::clone(&self.bell),
        }
    }
}

pub fn channel<T>() -> Result<(Outbox<T>, Inbox<T>), String> {
    let bell = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK);
    let bell = Arc::new(bell.map_err(|error| format!("eventfd: {error}"))?);
    let (sender, receiver) = mpsc::channel();
    let outbox = Outbox {
        messages: sender,
        bell: Arc::clone(&bell),
    };
    let inbox = Inbox {
        messages: receiver,
        bell,
    };
    Ok((outbox, inbox))
}

impl<T> Outbox<T> {
    /// Does nothing once the other thread is gone.
    pub fn send(&self, message: T) {
        if self.messages.send(message).is_ok() {
            // It can only fail if it is already ringing.
            let _ = rustix::io::write(&*self.bell, &1u64.to_ne_bytes());
        }
    }
}

impl<T> Inbox<T> {
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.bell.as_fd()
    }

    pub fn take(&self) -> Vec<T> {
        // First, so that a message that comes meanwhile rings again.
        let _ = rustix::io::read(&*self.bell, &mut [0; 8]);
        self.messages.try_iter().collect()
    }
}

/// How long the computer has slept since it started.
pub fn slept() -> Duration {
    let read = |clock| Duration::try_from(clock_gettime(clock)).unwrap_or_default();
    // In this order, so that the time between the two does not count.
    let awake = read(ClockId::Monotonic);
    read(ClockId::Boottime).saturating_sub(awake)
}
