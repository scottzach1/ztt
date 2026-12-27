//! Presses keys on a virtual keyboard. It can press nothing but what `core` makes.

use std::io::Write;
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rustix::fs::{MemfdFlags, memfd_create};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, socket_with};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_keyboard::{KeyState, KeymapFormat};
use wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use ztt_core::keys::Key;

use crate::daemon::Message;
use crate::files;
use crate::wake::{NAP, Outbox, slept};

/// An ordinary US keyboard, which the compositor builds from its own files.
const KEYMAP: &str = r#"xkb_keymap {
xkb_keycodes { include "evdev+aliases(qwerty)" };
xkb_types { include "complete" };
xkb_compat { include "complete" };
xkb_symbols { include "pc+us+inet(evdev)" };
};"#;
/// Until every program has taken over the keymap. Chrome on XWayland is the slowest.
const PAUSE: Duration = Duration::from_millis(150);
const BETWEEN_KEYS: Duration = Duration::from_millis(1);
/// The bit of shift in every keymap.
const SHIFT: u32 = 1;

type Work = (Vec<Key>, UnixStream);

/// Answers each text with one message.
pub struct Typist {
    work: mpsc::Sender<Work>,
    /// To the compositor, for the text that is being typed. Each has its own, so that a late
    /// `cancel` cannot hit the next one.
    connection: Option<UnixStream>,
    is_cancelled: bool,
}

impl Typist {
    pub fn start(outbox: Outbox<Message>) -> Result<Self, String> {
        let (work, orders) = mpsc::channel::<Work>();
        std::thread::Builder::new()
            .name("typist".into())
            .spawn(move || {
                for (keys, stream) in orders {
                    outbox.send(Message::Typed(press(&keys, stream)));
                }
            })
            .map_err(|error| format!("cannot start the typist: {error}"))?;
        Ok(Self {
            work,
            connection: None,
            is_cancelled: false,
        })
    }

    pub fn press(&mut self, keys: Vec<Key>) -> Result<(), String> {
        let stream = connect(&files::compositor()?).map_err(|it| it.to_string())?;
        self.connection = Some(stream.try_clone().map_err(|it| it.to_string())?);
        self.is_cancelled = false;
        // The thread only ends with the daemon.
        let _ = self.work.send((keys, stream));
        Ok(())
    }

    /// Hangs up. The compositor then lets go of everything, and the thread stops waiting for
    /// it, even if it never answers.
    pub fn cancel(&mut self) {
        self.is_cancelled = true;
        let _ = self
            .connection
            .as_ref()
            .map(|it| it.shutdown(Shutdown::Both));
    }

    /// Once there is an answer. Returns whether the text was cancelled.
    pub fn finish(&mut self) -> bool {
        self.connection = None;
        self.is_cancelled
    }
}

/// Fails if the compositor has not taken those before it, instead of waiting for that as
/// `UnixStream` does.
fn connect(path: &Path) -> std::io::Result<UnixStream> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let socket = socket_with(AddressFamily::UNIX, SocketType::STREAM, flags, None)?;
    rustix::net::connect(&socket, &SocketAddrUnix::new(path)?)?;
    let stream = UnixStream::from(socket);
    stream.set_nonblocking(false)?;
    Ok(stream)
}

struct Globals;

impl Dispatch<WlRegistry, GlobalListContents> for Globals {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Globals: ignore WlSeat);
delegate_noop!(Globals: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Globals: ZwpVirtualKeyboardV1);

fn press(keys: &[Key], stream: UnixStream) -> Result<(), String> {
    let slept_before = slept();
    let connection = Connection::from_socket(stream).map_err(|it| it.to_string())?;
    let (globals, mut queue) =
        registry_queue_init::<Globals>(&connection).map_err(|it| it.to_string())?;
    let handle = queue.handle();
    let seat: WlSeat = globals
        .bind(&handle, 1..=1, ())
        .map_err(|error| format!("no seat: {error}"))?;
    let manager: ZwpVirtualKeyboardManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|error| format!("no virtual keyboards: {error}"))?;

    let keyboard = manager.create_virtual_keyboard(&seat, &handle, ());
    let keymap = memfd_create("ztt-keymap", MemfdFlags::CLOEXEC);
    let mut keymap = std::fs::File::from(keymap.map_err(|error| format!("memfd: {error}"))?);
    let size = KEYMAP.len() + 1;
    keymap
        .write_all(KEYMAP.as_bytes())
        .and_then(|()| keymap.write_all(&[0]))
        .map_err(|error| format!("memfd: {error}"))?;
    keyboard.keymap(KeymapFormat::XkbV1.into(), keymap.as_fd(), size as u32);

    let modifiers = |pressed| keyboard.modifiers(pressed, 0, 0, 0);
    // The compositor only passes on the keymap when there is something to say.
    modifiers(SHIFT);
    modifiers(0);
    let mut sync = move || {
        let result = queue.roundtrip(&mut Globals);
        result.map(drop).map_err(|error| error.to_string())
    };
    sync()?;
    wait(PAUSE);

    let since = Instant::now();
    for key in keys {
        // The main loop may not have noticed yet, and this could be the lock screen.
        if slept() > slept_before + NAP {
            return Err("the computer slept".into());
        }
        let time = since.elapsed().as_millis() as u32;
        modifiers(if key.shift() { SHIFT } else { 0 });
        keyboard.key(time, key.code(), KeyState::Pressed.into());
        keyboard.key(time, key.code(), KeyState::Released.into());
        sync()?;
        wait(BETWEEN_KEYS);
    }
    modifiers(0);
    keyboard.destroy();
    sync()
}

fn wait(time: Duration) {
    #[allow(clippy::disallowed_methods, reason = "only the typist waits")]
    std::thread::sleep(time);
}
