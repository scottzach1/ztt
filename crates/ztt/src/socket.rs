//! Where the commands reach the daemon. Nothing here waits for a client.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::event::PollFlags;
use ztt_core::event::Client;
use ztt_core::message::{Command, from_line};

use crate::files::check_private;

const MAX_REQUEST: usize = 8192;
const MAX_CLIENTS: usize = 32;
/// To send a request, and to read the reply.
const PATIENCE: Duration = Duration::from_secs(2);
/// Apart from the clients, so that a bar never keeps a command waiting.
const MAX_FOLLOWERS: usize = 8;
/// How much may wait for one that does not read.
const MAX_UNSENT: usize = 1 << 16;

enum Stage {
    Asking(Vec<u8>, Instant),
    /// The daemon is working on it. That can take as long as loading a model.
    Waiting,
    Reading(Instant),
    /// Gets every status until it leaves.
    Following,
}

struct Connection {
    client: Client,
    stream: UnixStream,
    stage: Stage,
    unsent: Vec<u8>,
}

pub struct Socket {
    listener: UnixListener,
    connections: Vec<Connection>,
    last_client: Client,
    /// Held until the process ends, however it does.
    _lock: File,
}

/// Makes the folder if systemd has not. Others must not be able to use it, nor to put
/// another one in its place.
fn check_folder(folder: &Path) -> Result<(), String> {
    check_private(folder.parent().ok_or("the socket has no folder")?)?;
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
            Err(format!("{}: {error}", folder.display()))
        }
        _ => check_private(folder),
    }
}

impl Socket {
    pub fn bind(path: &Path) -> Result<Self, String> {
        let failed = |error: std::io::Error| format!("{}: {error}", path.display());
        check_folder(path.parent().ok_or("the socket has no folder")?)?;
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false).mode(0o600);
        let lock = options.open(path.with_extension("lock")).map_err(failed)?;
        lock.try_lock()
            .map_err(|_| "the daemon is already running")?;
        // Left by a daemon that is gone, as its lock is free.
        if fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_socket()) {
            fs::remove_file(path).map_err(failed)?;
        }
        let listener = UnixListener::bind(path).map_err(failed)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        Ok(Self {
            listener,
            connections: Vec::new(),
            last_client: 0,
            _lock: lock,
        })
    }

    pub fn fds(&self) -> impl Iterator<Item = (BorrowedFd<'_>, PollFlags)> {
        // Others wait in the kernel's queue until there is room.
        let listener = self.has_room().then(|| self.listener.as_fd());
        let connections = self.connections.iter().map(|connection| {
            let mut flags = PollFlags::empty();
            flags.set(PollFlags::IN, matches!(connection.stage, Stage::Asking(..)));
            flags.set(PollFlags::OUT, !connection.unsent.is_empty());
            // It is always reported when they hang up.
            (connection.stream.as_fd(), flags)
        });
        listener
            .map(|fd| (fd, PollFlags::IN))
            .into_iter()
            .chain(connections)
    }

    /// One that has not said what it wants can make room.
    fn has_room(&self) -> bool {
        self.commands() < MAX_CLIENTS || self.slowest().is_some()
    }

    fn slowest(&self) -> Option<usize> {
        let is_asking = |it: &Connection| matches!(it.stage, Stage::Asking(..));
        self.connections.iter().position(is_asking)
    }

    fn commands(&self) -> usize {
        self.connections.len() - self.followers()
    }

    fn followers(&self) -> usize {
        let follows = |it: &&Connection| matches!(it.stage, Stage::Following);
        self.connections.iter().filter(follows).count()
    }

    /// When the first client runs out of time.
    pub fn deadline(&self) -> Option<Instant> {
        let deadline = |connection: &Connection| match connection.stage {
            Stage::Asking(_, deadline) | Stage::Reading(deadline) => Some(deadline),
            Stage::Waiting | Stage::Following => None,
        };
        self.connections.iter().filter_map(deadline).min()
    }

    /// Returns the requests that are complete. Each needs a `reply`.
    pub fn serve(&mut self) -> Vec<(Client, Result<Command, String>)> {
        let mut requests = Vec::new();
        // First, so that nobody has to make room who has just asked.
        self.connections.retain_mut(|connection| {
            let request = connection.read();
            requests.extend(request.map(|request| (connection.client, request)));
            connection.is_alive()
        });
        // Not for ever, if somebody connects without end.
        for _ in 0..MAX_CLIENTS {
            if !self.has_room() {
                break;
            }
            let Ok((stream, _)) = self.listener.accept() else {
                break;
            };
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            if self.commands() >= MAX_CLIENTS
                && let Some(slowest) = self.slowest()
            {
                self.connections.remove(slowest);
            }
            self.last_client += 1;
            let mut connection = Connection {
                client: self.last_client,
                stream,
                stage: Stage::Asking(Vec::new(), Instant::now() + PATIENCE),
                unsent: Vec::new(),
            };
            // At once, so that it does not have to make room for the next one.
            let request = connection.read();
            requests.extend(request.map(|request| (connection.client, request)));
            self.connections.push(connection);
        }
        requests
    }

    /// Does nothing if the client is gone.
    pub fn reply(&mut self, client: Client, line: &str) {
        if let Some(connection) = self.connections.iter_mut().find(|it| it.client == client) {
            connection.unsent.extend_from_slice(line.as_bytes());
            if matches!(connection.stage, Stage::Waiting) {
                connection.stage = Stage::Reading(Instant::now() + PATIENCE);
            }
        }
        self.connections.retain_mut(Connection::send);
    }

    /// Goes on sending what did not fit.
    pub fn flush(&mut self) {
        self.connections.retain_mut(Connection::send);
    }

    /// Sends the client every status from now on.
    pub fn follow(&mut self, client: Client) -> Result<(), String> {
        if self.followers() >= MAX_FOLLOWERS {
            return Err(format!("{MAX_FOLLOWERS} others follow the status already"));
        }
        if let Some(connection) = self.connections.iter_mut().find(|it| it.client == client) {
            connection.stage = Stage::Following;
        }
        Ok(())
    }

    pub fn publish(&mut self, line: &str) {
        for connection in &mut self.connections {
            if matches!(connection.stage, Stage::Following) {
                connection.unsent.extend_from_slice(line.as_bytes());
            }
        }
        self.flush();
    }
}

impl Connection {
    fn read(&mut self) -> Option<Result<Command, String>> {
        let Stage::Asking(request, _) = &mut self.stage else {
            return None;
        };
        let mut buffer = [0; 1024];
        let is_open = loop {
            match self.stream.read(&mut buffer) {
                Ok(0) => break false,
                Ok(count) => request.extend_from_slice(&buffer[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => break error.kind() == ErrorKind::WouldBlock,
            }
            if request.len() > MAX_REQUEST {
                break false;
            }
        };
        if request.len() <= MAX_REQUEST && request.last() == Some(&b'\n') {
            let command = str::from_utf8(request)
                .map_err(|_| "the request is not UTF-8".into())
                .and_then(from_line);
            self.stage = Stage::Waiting;
            return Some(command);
        }
        if !is_open {
            // Nothing more can come of it.
            self.stage = Stage::Reading(Instant::now());
        }
        None
    }

    fn is_alive(&self) -> bool {
        match self.stage {
            Stage::Asking(_, deadline) | Stage::Reading(deadline) => Instant::now() < deadline,
            Stage::Waiting | Stage::Following => !self.has_left(),
        }
    }

    fn has_left(&self) -> bool {
        use rustix::event::{PollFd, Timespec, poll};
        let mut fds = [PollFd::new(&self.stream, PollFlags::empty())];
        poll(&mut fds, Some(&Timespec::default())).is_ok() && !fds[0].revents().is_empty()
    }

    /// Returns false when there is nothing more to do for this client.
    fn send(&mut self) -> bool {
        while !self.unsent.is_empty() {
            match self.stream.write(&self.unsent) {
                Ok(count) if count > 0 => drop(self.unsent.drain(..count)),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    return self.unsent.len() <= MAX_UNSENT
                        || !matches!(self.stage, Stage::Following);
                }
                _ => return false,
            }
        }
        !matches!(self.stage, Stage::Reading(_))
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "it is a test")]
mod tests {
    use super::*;

    /// One client that has asked for the status.
    fn with_client(name: &str) -> (Socket, UnixStream) {
        let folder = std::env::temp_dir().join(format!("ztt-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let path = folder.join("ztt/test.sock");
        let mut socket = Socket::bind(&path).unwrap();
        let mut stream = UnixStream::connect(&path).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        stream
            .write_all(b"{\"status\":{\"follow\":true}}\n")
            .unwrap();
        assert!(matches!(socket.serve()[..], [(1, Ok(_))]));
        (socket, stream)
    }

    #[test]
    fn lets_go_of_a_follower_that_does_not_read() {
        let (mut socket, _stream) = with_client("deaf");
        socket.follow(1).unwrap();
        let line = "x".repeat(1000);
        let sent = (0..10_000).take_while(|_| {
            socket.publish(&line);
            socket.followers() == 1
        });
        // What the kernel keeps for it comes on top.
        assert!((65..1000).contains(&sent.count()));
    }

    #[test]
    fn lets_go_of_a_client_that_does_not_read() {
        let (mut socket, _stream) = with_client("slow");
        socket.reply(1, &"x".repeat(1 << 22));
        socket.serve();
        assert_eq!(socket.connections.len(), 1);
        std::thread::sleep(PATIENCE);
        socket.serve();
        assert_eq!(socket.connections.len(), 0);
    }

    #[test]
    fn lets_go_of_those_who_leave() {
        for follows in [false, true] {
            let (mut socket, stream) = with_client(&format!("gone-{follows}"));
            if follows {
                socket.follow(1).unwrap();
            }
            socket.serve();
            assert_eq!(socket.connections.len(), 1);
            drop(stream);
            socket.serve();
            assert_eq!(socket.connections.len(), 0);
        }
    }
}
