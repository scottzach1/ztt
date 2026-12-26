//! Holds a hotkey for a while on a keyboard of its own, for dev/headless.sh. The codes are
//! those of a real keyboard, unlike with `wtype`, whose `d` is Escape for programs under XWayland.
//! Super stays down until standard input ends.
//! Usage: hold super+d|super+e MILLISECONDS
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "it is only for tests"
)]

use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};

const KEYMAP: &str = r#"xkb_keymap {
xkb_keycodes { include "evdev+aliases(qwerty)" };
xkb_types { include "complete" };
xkb_compat { include "complete" };
xkb_symbols { include "pc+us+inet(evdev)" };
};"#;
// From linux/input-event-codes.h, and the bit of super in a keymap.
const LEFT_META: u32 = 125;
const SUPER: u32 = 1 << 6;

struct State;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardV1);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let key = match args[1].as_str() {
        "super+d" => 32,
        "super+e" => 18,
        other => panic!("{other}?"),
    };
    let hold = args[2].parse().unwrap();
    let connection = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init::<State>(&connection).unwrap();
    let handle = queue.handle();
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).unwrap();
    let manager: ZwpVirtualKeyboardManagerV1 = globals.bind(&handle, 1..=1, ()).unwrap();
    let keyboard = manager.create_virtual_keyboard(&seat, &handle, ());
    let keymap = rustix::fs::memfd_create("keymap", rustix::fs::MemfdFlags::CLOEXEC);
    let mut keymap = std::fs::File::from(keymap.unwrap());
    keymap.write_all(KEYMAP.as_bytes()).unwrap();
    keymap.write_all(&[0]).unwrap();
    keyboard.keymap(1, keymap.as_fd(), KEYMAP.len() as u32 + 1);

    // Without another keyboard, programs only notice now that there is one.
    queue.roundtrip(&mut State).unwrap();
    std::thread::sleep(Duration::from_millis(300));

    let since = Instant::now();
    let mut step = |key, pressed, modifiers, wait| {
        let time = since.elapsed().as_millis() as u32;
        keyboard.key(time, key, pressed);
        keyboard.modifiers(modifiers, 0, 0, 0);
        queue.roundtrip(&mut State).unwrap();
        std::thread::sleep(Duration::from_millis(wait));
    };
    step(LEFT_META, 1, SUPER, 100);
    step(key, 1, SUPER, hold);
    step(key, 0, SUPER, 0);
    // ztt types meanwhile.
    std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
    step(LEFT_META, 0, 0, 0);
}
