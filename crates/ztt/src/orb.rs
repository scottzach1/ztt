//! Shows at the bottom of the screen that the microphone is open. It gets no keys and no
//! clicks, and has no window unless there is something to show. Also what was said so far.

use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, memfd_create};
use rustix::io::Errno;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_registry::WlRegistry};
use wayland_client::protocol::{wl_region::WlRegion, wl_shm_pool::WlShmPool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, ZwlrLayerSurfaceV1,
};
use ztt_core::look::{Look, Palette, Theme};
use ztt_core::message::State;
use ztt_core::orb::{CAPTION, Caption, Levels, PADDING, draw, is_shown, size};

use crate::appearance::Appearance;
use crate::files;
use crate::font::Font;
use crate::wake::{Inbox, Outbox, channel};

/// 30 a second.
const FRAME: Duration = Duration::from_millis(33);
const FROM_THE_BOTTOM: i32 = 24;

/// How loud the last samples were, from the recorder.
#[derive(Clone, Default)]
pub struct Loudness(Arc<AtomicU32>);

impl Loudness {
    pub fn set(&self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let sum: f32 = samples.iter().map(|it| it * it).sum();
        let loudness = (sum / samples.len() as f32).sqrt();
        self.0.store(loudness.to_bits(), Ordering::Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

enum Order {
    Show(State),
    Say(String),
    Look(Look),
}

pub struct Orb(Outbox<Order>);

impl Orb {
    /// Without one, everything else still works.
    pub fn start(loudness: Loudness, look: Look) -> Result<Self, String> {
        let (outbox, inbox) = channel()?;
        std::thread::Builder::new()
            .name("orb".into())
            .spawn(move || {
                if let Err(error) = run(&inbox, &loudness, look) {
                    eprintln!("ztt: cannot show the orb: {error}");
                }
            })
            .map_err(|error| format!("cannot start the orb: {error}"))?;
        Ok(Self(outbox))
    }

    /// Never waits.
    pub fn show(&self, state: State) {
        self.0.send(Order::Show(state));
    }

    /// What was said so far, or nothing.
    pub fn say(&self, text: String) {
        self.0.send(Order::Say(text));
    }

    /// From the next time that it is shown.
    pub fn look(&self, look: Look) {
        self.0.send(Order::Look(look));
    }
}

struct Globals {
    compositor: WlCompositor,
    shm: WlShm,
    shell: ZwlrLayerShellV1,
}

struct Buffer {
    proxy: WlBuffer,
    /// The compositor still reads it.
    is_busy: bool,
}

/// With a file for the pixels, and the size and scale that it was made for.
type Buffers = (((u32, u32), u32), std::fs::File, [Buffer; 2]);

struct Window {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    /// Without the scale.
    size: (u32, u32),
    buffers: Option<Buffers>,
    is_configured: bool,
}

#[derive(Default)]
struct Screen {
    window: Option<Window>,
    /// Of the monitor on which it was shown last.
    scale: Option<u32>,
}

fn run(inbox: &Inbox<Order>, loudness: &Loudness, mut look: Look) -> Result<(), String> {
    let stream = UnixStream::connect(files::compositor()?).map_err(|it| it.to_string())?;
    let connection = Connection::from_socket(stream).map_err(|it| it.to_string())?;
    let (globals, mut queue) =
        registry_queue_init::<Screen>(&connection).map_err(|it| it.to_string())?;
    let handle = queue.handle();
    let missing = |error| format!("the compositor lacks something: {error}");
    let globals = Globals {
        compositor: globals.bind(&handle, 4..=6, ()).map_err(missing)?,
        shm: globals.bind(&handle, 1..=1, ()).map_err(missing)?,
        shell: globals.bind(&handle, 1..=4, ()).map_err(missing)?,
    };
    let mut screen = Screen::default();
    let mut state = State::Idle;
    let mut levels = Levels::default();
    // Since it is shown, as a long time would lose its fractions.
    let mut since = Instant::now();
    let mut text = Text::default();
    let mut appearance = Appearance::default();
    let mut next = since;
    let mut was_shown = false;
    loop {
        for order in inbox.take() {
            match order {
                Order::Show(new) => state = new,
                Order::Say(new) => text.set(new, &look.font),
                Order::Look(new) => {
                    if new.font != look.font {
                        text.font = None;
                    }
                    look = new;
                }
            }
        }
        let is_shown = is_shown(state);
        if !is_shown {
            screen.close();
            since = Instant::now();
            text.set(String::new(), &look.font);
            appearance.give_up();
        } else if !was_shown && look.theme == Theme::Auto {
            // As day and night can change it. Not for each window, as the compositor can close
            // them all.
            appearance.ask();
        }
        was_shown = is_shown;
        // Before that, the loudness is still that of the last recording.
        let is_listening = state == State::Listening;
        if !is_listening {
            levels = Levels::default();
        }
        let now = Instant::now();
        if is_shown && now >= next {
            next = now + FRAME;
            // Not more often either, as it closes at once if there is no monitor.
            if screen.window.is_none() {
                screen.open(&globals, &handle, text.size());
            }
            if is_listening {
                levels.add(loudness.get());
            }
            let palette = Palette::new(&look, appearance.answer());
            let time = since.elapsed().as_secs_f32();
            screen.draw(&globals, &handle, text.size(), |scale| {
                let caption = text.caption(scale, &palette);
                draw(state, &levels, time, scale, caption, &palette)
            })?;
        }
        let timeout = is_shown.then(|| next.saturating_duration_since(Instant::now()));
        wait(&mut queue, &mut screen, inbox, timeout)?;
    }
}

#[derive(Default)]
struct Text {
    text: String,
    /// Looked for once there is something to write. None inside if there is none.
    font: Option<Option<Font>>,
    /// Of `text`, for this scale and these colours.
    caption: Option<((u32, Palette), Caption)>,
}

impl Text {
    fn set(&mut self, text: String, font: &str) {
        if !text.is_empty() && self.font.is_none() {
            let font = Font::find(font);
            self.font = Some(
                font.inspect_err(|error| eprintln!("ztt: cannot show the text: {error}"))
                    .ok(),
            );
        }
        if text != self.text {
            self.text = text;
            self.caption = None;
        }
    }

    fn font(&self) -> Option<&Font> {
        let font = self.font.as_ref()?.as_ref();
        font.filter(|_| !self.text.is_empty())
    }

    fn size(&self) -> (u32, u32) {
        size(self.font().is_some())
    }

    fn caption(&mut self, scale: u32, palette: &Palette) -> Option<&Caption> {
        let font = self.font()?;
        if self
            .caption
            .as_ref()
            .is_none_or(|it| it.0 != (scale, *palette))
        {
            let [width, height, margin] = [CAPTION.0, CAPTION.1, PADDING].map(|it| it * scale);
            let (letters, ends) = font.write(&self.text, width, height, margin);
            let caption = Caption::new(&letters, ends, scale, palette);
            self.caption = Some(((scale, *palette), caption));
        }
        self.caption.as_ref().map(|it| &it.1)
    }
}

/// For the compositor, a new state, or the next frame.
fn wait(
    queue: &mut EventQueue<Screen>,
    screen: &mut Screen,
    inbox: &Inbox<Order>,
    timeout: Option<Duration>,
) -> Result<(), String> {
    queue
        .dispatch_pending(screen)
        .map_err(|it| it.to_string())?;
    // If it is full, the rest goes out the next time.
    let _ = queue.flush();
    let Some(reading) = queue.prepare_read() else {
        return Ok(());
    };
    let timeout = timeout.and_then(|timeout| Timespec::try_from(timeout).ok());
    let compositor = reading.connection_fd();
    let mut fds = [
        PollFd::new(&compositor, PollFlags::IN),
        PollFd::from_borrowed_fd(inbox.fd(), PollFlags::IN),
    ];
    match poll(&mut fds, timeout.as_ref()) {
        Ok(_) | Err(Errno::INTR) => {}
        Err(error) => return Err(format!("poll: {error}")),
    }
    if fds[0].revents().is_empty() {
        return Ok(());
    }
    match reading.read() {
        Err(wayland_client::backend::WaylandError::Io(error))
            if error.kind() == std::io::ErrorKind::WouldBlock => {}
        result => drop(result.map_err(|error| error.to_string())?),
    }
    queue
        .dispatch_pending(screen)
        .map(drop)
        .map_err(|error| error.to_string())
}

impl Screen {
    fn open(&mut self, globals: &Globals, handle: &QueueHandle<Self>, size: (u32, u32)) {
        let surface = globals.compositor.create_surface(handle, ());
        // Clicks go to what is below.
        let nothing = globals.compositor.create_region(handle, ());
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        // On the monitor that has the focus.
        let namespace = "ztt".to_owned();
        let shell = &globals.shell;
        let layer = shell.get_layer_surface(&surface, None, Layer::Overlay, namespace, handle, ());
        layer.set_size(size.0, size.1);
        layer.set_anchor(Anchor::Bottom);
        layer.set_margin(0, 0, FROM_THE_BOTTOM, 0);
        surface.commit();
        self.window = Some(Window {
            surface,
            layer,
            size,
            buffers: None,
            is_configured: false,
        });
    }

    fn close(&mut self) {
        if let Some(window) = self.window.take() {
            for buffer in window.buffers.into_iter().flat_map(|(_, _, it)| it) {
                buffer.proxy.destroy();
            }
            window.layer.destroy();
            window.surface.destroy();
        }
    }

    fn draw(
        &mut self,
        globals: &Globals,
        handle: &QueueHandle<Self>,
        size: (u32, u32),
        pixels: impl FnOnce(u32) -> Vec<u8>,
    ) -> Result<(), String> {
        let scale = self.scale.unwrap_or(1);
        let Some(window) = self.window.as_mut().filter(|it| it.is_configured) else {
            return Ok(());
        };
        // It grows upwards, as it is anchored at the bottom.
        if window.size != size {
            window.size = size;
            window.layer.set_size(size.0, size.1);
        }
        let bytes = size.0 * size.1 * scale * scale * 4;
        if window
            .buffers
            .as_ref()
            .is_none_or(|it| it.0 != (size, scale))
        {
            for buffer in window.buffers.take().into_iter().flat_map(|it| it.2) {
                buffer.proxy.destroy();
            }
            window.buffers = Some(buffers(&globals.shm, handle, (size, scale), bytes)?);
        }
        let Some((_, file, buffers)) = &mut window.buffers else {
            return Ok(());
        };
        // The compositor holds both if the screen is off or slow.
        let Some(index) = buffers.iter().position(|it| !it.is_busy) else {
            return Ok(());
        };
        // Written and not mapped, which would need `unsafe`.
        file.write_all_at(&pixels(scale), index as u64 * u64::from(bytes))
            .map_err(|error| format!("memfd: {error}"))?;
        buffers[index].is_busy = true;
        let surface = &window.surface;
        surface.set_buffer_scale(scale as i32);
        surface.attach(Some(&buffers[index].proxy), 0, 0);
        surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        surface.commit();
        Ok(())
    }
}

/// Two, so that one can be drawn while the other is shown.
fn buffers(
    shm: &WlShm,
    handle: &QueueHandle<Screen>,
    (size, scale): ((u32, u32), u32),
    bytes: u32,
) -> Result<Buffers, String> {
    let failed = |error: std::io::Error| format!("memfd: {error}");
    let file = memfd_create("ztt-orb", MemfdFlags::CLOEXEC).map_err(|it| failed(it.into()))?;
    let file = std::fs::File::from(file);
    file.set_len(u64::from(bytes) * 2).map_err(failed)?;
    let pool = shm.create_pool(file.as_fd(), bytes as i32 * 2, handle, ());
    let made_for = (size, scale);
    let (width, height) = ((size.0 * scale) as i32, (size.1 * scale) as i32);
    let buffers = [0, bytes as i32].map(|start| Buffer {
        proxy: pool.create_buffer(
            start,
            width,
            height,
            width * 4,
            Format::Argb8888,
            handle,
            (),
        ),
        is_busy: false,
    });
    pool.destroy();
    Ok((made_for, file, buffers))
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Screen {
    fn event(
        screen: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_layer_surface_v1::Event;
        // An event can still come for one that was closed.
        let Some(window) = screen.window.as_mut().filter(|it| it.layer == *layer) else {
            return;
        };
        match event {
            Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                window.is_configured = true;
            }
            // Its monitor is gone. The next frame opens it on another one.
            Event::Closed => screen.close(),
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, ()> for Screen {
    fn event(
        screen: &mut Self,
        _: &WlSurface,
        event: wl_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            screen.scale = u32::try_from(factor).ok().map(|it| it.clamp(1, 4));
        }
    }
}

impl Dispatch<WlBuffer, ()> for Screen {
    fn event(
        screen: &mut Self,
        proxy: &WlBuffer,
        event: wl_buffer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let buffers = screen.window.as_mut().and_then(|it| it.buffers.as_mut());
        if let (wl_buffer::Event::Release, Some((_, _, buffers))) = (event, buffers) {
            for buffer in buffers.iter_mut().filter(|it| it.proxy == *proxy) {
                buffer.is_busy = false;
            }
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Screen {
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
delegate_noop!(Screen: WlCompositor);
delegate_noop!(Screen: WlRegion);
delegate_noop!(Screen: WlShmPool);
delegate_noop!(Screen: ignore WlShm);
delegate_noop!(Screen: ZwlrLayerShellV1);
