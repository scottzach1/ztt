//! A window above all others at the bottom of the screen, which gets no keys and no clicks. It
//! only knows pixels, and not what they mean. While it is there, the screen does not go idle.

use std::fs::File;
use std::io::ErrorKind;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::Instant;

use rustix::event::{PollFd, PollFlags};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_registry::WlRegistry};
use wayland_client::protocol::{wl_region::WlRegion, wl_shm_pool::WlShmPool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, ZwlrLayerSurfaceV1,
};
use ztt_core::orb::Size;

use crate::files;
use crate::wake;

const FROM_THE_BOTTOM: i32 = 24;

/// A connection to the compositor, with a window or without.
pub struct Screen {
    globals: Globals,
    queue: EventQueue<State>,
    state: State,
}

struct Globals {
    compositor: WlCompositor,
    shm: WlShm,
    shell: ZwlrLayerShellV1,
    /// Not every compositor has it.
    awake: Option<ZwpIdleInhibitManagerV1>,
}

/// What the compositor's events change.
#[derive(Default)]
struct State {
    window: Option<Window>,
    /// Of the monitor on which it was shown last.
    scale: Option<u32>,
}

struct Window {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    awake: Option<ZwpIdleInhibitorV1>,
    size: Size,
    buffers: Option<Buffers>,
    is_configured: bool,
}

/// Two, so that one can be drawn while the other is shown.
struct Buffers {
    size: Size,
    scale: u32,
    /// The pixels of both, one after the other.
    file: File,
    /// Of one of them.
    bytes: u64,
    both: [Buffer; 2],
}

struct Buffer {
    proxy: WlBuffer,
    /// The compositor still reads it.
    is_busy: bool,
}

impl Screen {
    pub fn connect() -> Result<Self, String> {
        #[allow(clippy::disallowed_methods, reason = "only the orb waits")]
        let stream = UnixStream::connect(files::compositor()?).map_err(|it| it.to_string())?;
        let connection = Connection::from_socket(stream).map_err(|it| it.to_string())?;
        let (globals, queue) =
            registry_queue_init::<State>(&connection).map_err(|it| it.to_string())?;
        let handle = queue.handle();
        let missing = |error| format!("the compositor lacks something: {error}");
        let globals = Globals {
            compositor: globals.bind(&handle, 4..=6, ()).map_err(missing)?,
            shm: globals.bind(&handle, 1..=1, ()).map_err(missing)?,
            shell: globals.bind(&handle, 1..=4, ()).map_err(missing)?,
            awake: globals.bind(&handle, 1..=1, ()).ok(),
        };
        Ok(Self {
            globals,
            queue,
            state: State::default(),
        })
    }

    /// Does nothing if there is a window.
    pub fn open(&mut self, size: Size) {
        if self.state.window.is_some() {
            return;
        }
        let handle = &self.queue.handle();
        let surface = self.globals.compositor.create_surface(handle, ());
        // Clicks go to what is below.
        let nothing = self.globals.compositor.create_region(handle, ());
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        // On the monitor that has the focus.
        let namespace = "ztt".to_owned();
        let shell = &self.globals.shell;
        let layer = shell.get_layer_surface(&surface, None, Layer::Overlay, namespace, handle, ());
        layer.set_size(size.width, size.height);
        layer.set_anchor(Anchor::Bottom);
        layer.set_margin(0, 0, FROM_THE_BOTTOM, 0);
        // Otherwise a long dictation without the keyboard would end at the lock screen.
        let awake = self.globals.awake.as_ref();
        let awake = awake.map(|it| it.create_inhibitor(&surface, handle, ()));
        surface.commit();
        self.state.window = Some(Window {
            surface,
            layer,
            awake,
            size,
            buffers: None,
            is_configured: false,
        });
    }

    pub fn close(&mut self) {
        self.state.close();
    }

    /// Shows what `pixels` returns for the scale, in the format `Argb8888`. It is not asked if
    /// the compositor is not ready for more.
    pub fn draw(&mut self, size: Size, pixels: impl FnOnce(u32) -> Vec<u8>) -> Result<(), String> {
        let scale = self.state.scale.unwrap_or(1);
        let Some(window) = self.state.window.as_mut().filter(|it| it.is_configured) else {
            return Ok(());
        };
        // It grows upwards, as it is anchored at the bottom.
        if window.size != size {
            window.size = size;
            window.layer.set_size(size.width, size.height);
        }
        let fits = |it: &Buffers| (it.size, it.scale) == (size, scale);
        if !window.buffers.as_ref().is_some_and(fits) {
            window.forget_buffers();
            let new = Buffers::new(&self.globals.shm, &self.queue.handle(), size, scale)?;
            window.buffers = Some(new);
        }
        let Some(buffers) = &mut window.buffers else {
            return Ok(());
        };
        // The compositor holds both if the screen is off or slow.
        let Some(index) = buffers.both.iter().position(|it| !it.is_busy) else {
            return Ok(());
        };
        // Written and not mapped, which would need `unsafe`.
        let start = index as u64 * buffers.bytes;
        let written = buffers.file.write_all_at(&pixels(scale), start);
        written.map_err(memfd)?;
        let buffer = &mut buffers.both[index];
        buffer.is_busy = true;
        let surface = &window.surface;
        surface.set_buffer_scale(scale as i32);
        surface.attach(Some(&buffer.proxy), 0, 0);
        surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        surface.commit();
        Ok(())
    }

    /// Until the compositor says something, `other` has something to read, or the deadline.
    pub fn wait(&mut self, other: BorrowedFd, until: Option<Instant>) -> Result<(), String> {
        self.dispatch()?;
        // If it is full, the rest goes out the next time.
        let _ = self.queue.flush();
        let Some(reading) = self.queue.prepare_read() else {
            return Ok(());
        };
        let compositor = reading.connection_fd();
        let mut fds = [
            PollFd::new(&compositor, PollFlags::IN),
            PollFd::from_borrowed_fd(other, PollFlags::IN),
        ];
        wake::wait(&mut fds, until).map_err(|error| format!("poll: {error}"))?;
        if fds[0].revents().is_empty() {
            return Ok(());
        }
        match reading.read() {
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            result => drop(result.map_err(|error| error.to_string())?),
        }
        self.dispatch()
    }

    fn dispatch(&mut self) -> Result<(), String> {
        let result = self.queue.dispatch_pending(&mut self.state);
        result.map(drop).map_err(|error| error.to_string())
    }
}

impl State {
    fn close(&mut self) {
        if let Some(mut window) = self.window.take() {
            window.forget_buffers();
            if let Some(awake) = window.awake {
                awake.destroy();
            }
            window.layer.destroy();
            window.surface.destroy();
        }
    }
}

impl Window {
    fn forget_buffers(&mut self) {
        for buffer in self.buffers.take().into_iter().flat_map(|it| it.both) {
            buffer.proxy.destroy();
        }
    }
}

impl Buffers {
    fn new(
        shm: &WlShm,
        handle: &QueueHandle<State>,
        size: Size,
        scale: u32,
    ) -> Result<Self, String> {
        let [width, height] = [size.width, size.height].map(|it| (it * scale) as i32);
        let bytes = width * height * 4;
        let file = memfd_create("ztt-orb", MemfdFlags::CLOEXEC).map_err(|it| memfd(it.into()))?;
        let file = File::from(file);
        file.set_len(bytes as u64 * 2).map_err(memfd)?;
        let pool = shm.create_pool(file.as_fd(), bytes * 2, handle, ());
        let format = Format::Argb8888;
        let both = [0, bytes].map(|start| Buffer {
            proxy: pool.create_buffer(start, width, height, width * 4, format, handle, ()),
            is_busy: false,
        });
        pool.destroy();
        Ok(Self {
            size,
            scale,
            file,
            bytes: bytes as u64,
            both,
        })
    }
}

fn memfd(error: std::io::Error) -> String {
    format!("memfd: {error}")
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_layer_surface_v1::Event;
        // An event can still come for one that was closed.
        let Some(window) = state.window.as_mut().filter(|it| it.layer == *layer) else {
            return;
        };
        match event {
            Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                window.is_configured = true;
            }
            // Its monitor is gone. The next frame opens it on another one.
            Event::Closed => state.close(),
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlSurface,
        event: wl_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            state.scale = u32::try_from(factor).ok().map(|it| it.clamp(1, 4));
        }
    }
}

impl Dispatch<WlBuffer, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &WlBuffer,
        event: wl_buffer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let buffers = state.window.as_mut().and_then(|it| it.buffers.as_mut());
        if let (wl_buffer::Event::Release, Some(buffers)) = (event, buffers) {
            for buffer in buffers.both.iter_mut().filter(|it| it.proxy == *proxy) {
                buffer.is_busy = false;
            }
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlRegion);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ZwlrLayerShellV1);
delegate_noop!(State: ZwpIdleInhibitManagerV1);
delegate_noop!(State: ZwpIdleInhibitorV1);
