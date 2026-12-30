//! A daemon in a folder of its own, with stand-ins for all that it talks to.

use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Somebody speaks for 6 seconds, which all arrive at once, and then is silent.
pub const WORKING: &str = "cat \"$TEST/speech\"
while head -c 3200 /dev/zero; do sleep 0.05; done";
/// `exec`, so that there is only one process.
pub const SILENT: &str = "exec sleep 60";
pub const MISSING: &str = "echo 'Stream error: No such entity' >&2; exit 1";
/// PulseAudio gives this one to those who want a microphone if there is none.
pub const SPEAKERS: &str =
    "echo 'Connected to device speakers.monitor (index: 0, suspended: no).' >&2
while head -c 3200 /dev/zero; do sleep 0.05; done";
/// Another one takes its place once the file exists.
pub const UNPLUGGED: &str = "echo 'Connected to device mic (index: 1, suspended: no).' >&2
cat \"$TEST/speech\"
while head -c 3200 /dev/zero; do
	[ ! -e \"$TEST/unplugged\" ] ||
		echo 'Stream moved to device speakers.monitor (0, not suspended).' >&2
	sleep 0.05
done";

/// One output with two channels, and 16 steps from silent to 100 %.
pub const LOUD: &str = "61440 32768\n";
const PACTL: &str = r#"echo >"$TEST/asked"
[ ! -e "$TEST/unplugged" ] || exit 1
case "$1 $2" in
"get-default-sink ") echo speakers ;;
"get-sink-volume speakers")
	read -r left right <"$TEST/volume"
	echo "Volume: front-left: $left /  50% / -1.00 dB,   front-right: $right / 25% / -9.00 dB" ;;
"set-sink-volume speakers")
	echo "$(($3 / 4096 * 4096)) $(($4 / 4096 * 4096))" >"$TEST/volume" ;;
*) exit 1 ;;
esac"#;

pub const CONFIG: &str = "model = \"small\"\ndevice = \"cpu\"\n";

pub struct Session {
    pub folder: PathBuf,
    connections: Arc<Mutex<Vec<UnixStream>>>,
    /// The compositor does not answer, rather than hang up.
    pub is_hanging: Arc<AtomicBool>,
    pub daemon: Child,
}

pub fn write_program(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

pub fn wait_for(what: &str, mut is_done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_done() {
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn ztt(folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ztt"));
    let path = std::env::var("PATH").unwrap();
    command
        .args(args)
        .env("PATH", format!("{}/bin:{path}", folder.display()))
        .env("TEST", folder)
        .env("XDG_RUNTIME_DIR", folder)
        .env("XDG_CONFIG_HOME", folder)
        .env("XDG_DATA_HOME", folder)
        .env("WAYLAND_DISPLAY", "wayland-test")
        .stdin(Stdio::null());
    command
}

/// The same as in `engine.rs`.
fn speech() -> Vec<u8> {
    let samples = include_bytes!("../../src/speech.s16").chunks_exact(2);
    samples
        .flat_map(|it| (f32::from(i16::from_le_bytes([it[0], it[1]])) / 32768.0).to_le_bytes())
        .collect()
}

impl Session {
    /// With a small model on the CPU.
    pub fn new(microphone: &str) -> Self {
        // Each uses all of the CPU while it loads.
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock();
        let session = Self::with_config(microphone, CONFIG);
        session.wait_for_state("idle");
        session
    }

    pub fn with_config(microphone: &str, config: &str) -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("ztt-test-{}-{number}", std::process::id()));
        fs::create_dir_all(folder.join("bin")).unwrap();
        fs::create_dir_all(folder.join("ztt")).unwrap();
        for private in [folder.clone(), folder.join("ztt")] {
            fs::set_permissions(private, fs::Permissions::from_mode(0o700)).unwrap();
        }
        write_program(
            &folder.join("bin/parec"),
            &format!("echo $$ >>\"$TEST/parec\"\necho \"$*\" >\"$TEST/arguments\"\n{microphone}"),
        );
        write_program(
            &folder.join("bin/notify-send"),
            "echo \"$*\" >>\"$TEST/notifications\"",
        );
        write_program(&folder.join("bin/pactl"), PACTL);
        fs::write(folder.join("volume"), LOUD).unwrap();
        fs::write(folder.join("speech"), speech()).unwrap();
        fs::write(folder.join("ztt/config.toml"), config).unwrap();
        fs::create_dir(folder.join("ztt/models")).unwrap();
        let model = std::env::var_os("ZTT_TEST_MODEL")
            .expect("run dev/check.sh, or set ZTT_TEST_MODEL to what dev/model.sh prints");
        symlink(model, folder.join("ztt/models/small.gguf")).unwrap();
        let compositor = UnixListener::bind(folder.join("wayland-test")).unwrap();
        let daemon = ztt(&folder, &["daemon"]).spawn().unwrap();
        // It hangs up as soon as it is asked for something, so nothing can be typed.
        // dev/headless.sh tests that.
        let connections = Arc::new(Mutex::new(Vec::new()));
        let all = Arc::clone(&connections);
        let is_hanging = Arc::new(AtomicBool::new(false));
        let hangs = Arc::clone(&is_hanging);
        std::thread::spawn(move || {
            for stream in compositor.incoming().map(Result::unwrap) {
                let mut other = stream.try_clone().unwrap();
                all.lock().unwrap().push(stream);
                let hangs = Arc::clone(&hangs);
                std::thread::spawn(move || {
                    let _ = other.read(&mut [0]);
                    if !hangs.load(Ordering::Relaxed) {
                        let _ = other.shutdown(Shutdown::Both);
                    }
                });
            }
        });
        let session = Self {
            folder,
            connections,
            is_hanging,
            daemon,
        };
        session.wait_until_ready();
        session
    }

    pub fn end_compositor(&self) {
        for connection in self.connections.lock().unwrap().iter() {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }

    pub fn wait_until_ready(&self) {
        wait_for("daemon", || self.ztt(&["status"]).status.success());
    }

    pub fn ztt(&self, args: &[&str]) -> Output {
        ztt(&self.folder, args).output().unwrap()
    }

    pub fn prints(&self, args: &[&str]) -> String {
        String::from_utf8(self.ztt(args).stdout).unwrap()
    }

    /// Without `reload`.
    pub fn configure(&self, config: &str) {
        fs::write(self.folder.join("ztt/config.toml"), config).unwrap();
    }

    pub fn run(&self, command: &str) {
        let output = self.ztt(&[command]);
        assert!(output.status.success(), "{command}: {output:?}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }

    /// Longer than a tap.
    pub fn start(&self) {
        self.run("start");
        self.wait_for_state("listening");
        std::thread::sleep(Duration::from_millis(350));
    }

    pub fn state(&self) -> String {
        let output = self.ztt(&["status"]);
        assert!(output.status.success(), "{output:?}");
        let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        status["state"].as_str().unwrap().into()
    }

    pub fn wait_for_state(&self, state: &str) {
        wait_for(state, || self.state() == state);
    }

    pub fn read(&self, file: &str) -> String {
        fs::read_to_string(self.folder.join(file)).unwrap_or_default()
    }

    /// How many microphones were opened, and how many of them are still open.
    pub fn microphones(&self) -> (usize, usize) {
        let all = self.read("parec");
        let is_open = |pid: &&str| Path::new("/proc").join(pid).exists();
        (all.lines().count(), all.lines().filter(is_open).count())
    }

    pub fn socket(&self) -> PathBuf {
        self.folder.join("ztt/wayland-test.sock")
    }

    pub fn connect(&self) -> UnixStream {
        let stream = UnixStream::connect(self.socket()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
    }

    /// What comes back for a request, until the daemon hangs up.
    pub fn send(&self, request: &[u8]) -> String {
        let mut stream = self.connect();
        // It may hang up before it has everything.
        let _ = stream.write_all(request);
        let mut reply = Vec::new();
        let _ = stream.read_to_end(&mut reply);
        String::from_utf8(reply).unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}
