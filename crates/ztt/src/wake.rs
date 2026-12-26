//! How the other threads tell the main loop something while it waits in `poll`.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::{Arc, mpsc};

use rustix::event::{EventfdFlags, eventfd};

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
    /// Does nothing once the main loop is gone.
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
