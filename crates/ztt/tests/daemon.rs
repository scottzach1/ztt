//! The real program, with stand-ins for the compositor, `parec` and `notify-send`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "it is a test"
)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Somebody speaks for 6 seconds, which all arrive at once, and then is silent.
const WORKING: &str = "cat \"$TEST/speech\"
while head -c 3200 /dev/zero; do sleep 0.05; done";
/// `exec`, so that there is only one process.
const SILENT: &str = "exec sleep 60";
const MISSING: &str = "echo 'No such device' >&2; exit 1";

const CONFIG: &str = "model = \"small\"\ndevice = \"cpu\"\n";

struct Session {
    folder: PathBuf,
    connections: Arc<Mutex<Vec<UnixStream>>>,
    /// The compositor does not answer, rather than hang up.
    is_hanging: Arc<AtomicBool>,
    daemon: Child,
}

fn write_program(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn wait_for(what: &str, mut is_done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_done() {
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ztt(folder: &Path, args: &[&str]) -> Command {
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
    let samples = include_bytes!("../src/speech.s16").chunks_exact(2);
    samples
        .flat_map(|it| (f32::from(i16::from_le_bytes([it[0], it[1]])) / 32768.0).to_le_bytes())
        .collect()
}

impl Session {
    /// With a small model on the CPU.
    fn new(microphone: &str) -> Self {
        // Each uses all of the CPU while it loads.
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock();
        let session = Self::with_config(microphone, CONFIG);
        session.wait_for_state("idle");
        session
    }

    fn with_config(microphone: &str, config: &str) -> Self {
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

    fn end_compositor(&self) {
        for connection in self.connections.lock().unwrap().iter() {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }

    fn wait_until_ready(&self) {
        wait_for("daemon", || self.ztt(&["status"]).status.success());
    }

    fn ztt(&self, args: &[&str]) -> Output {
        ztt(&self.folder, args).output().unwrap()
    }

    fn run(&self, command: &str) {
        let output = self.ztt(&[command]);
        assert!(output.status.success(), "{command}: {output:?}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }

    fn state(&self) -> String {
        let output = self.ztt(&["status"]);
        assert!(output.status.success(), "{output:?}");
        let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        status["state"].as_str().unwrap().into()
    }

    fn wait_for_state(&self, state: &str) {
        wait_for(state, || self.state() == state);
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.folder.join(file)).unwrap_or_default()
    }

    /// How many microphones were opened, and how many of them are still open.
    fn microphones(&self) -> (usize, usize) {
        let all = self.read("parec");
        let is_open = |pid: &&str| Path::new("/proc").join(pid).exists();
        (all.lines().count(), all.lines().filter(is_open).count())
    }

    fn socket(&self) -> PathBuf {
        self.folder.join("ztt/wayland-test.sock")
    }

    fn connect(&self) -> UnixStream {
        let stream = UnixStream::connect(self.socket()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
    }

    /// What comes back for a request, until the daemon hangs up.
    fn send(&self, request: &[u8]) -> String {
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

#[test]
fn writes_down_what_was_said() {
    let session = Session::new(WORKING);
    let history = || String::from_utf8(session.ztt(&["history"]).stdout).unwrap();
    assert_eq!(history(), "");
    session.run("start");
    session.wait_for_state("listening");
    session.run("stop");
    wait_for("text", || !history().is_empty());
    let text = history();
    assert!(text.starts_with("1  Mr. Quilter is the"), "{text}");
    let status = String::from_utf8(session.ztt(&["status"]).stdout).unwrap();
    assert!(
        status.contains("\"vocabulary\":false"),
        "this model has none"
    );
    assert_eq!(text.lines().count(), 1);
    // The text is not in the notification, which others could keep on disk.
    wait_for("notification", || {
        session.read("notifications")
            == "--app-name=ztt ztt The text could not be typed. It is in the history.\n"
    });
    assert_eq!(session.state(), "idle");
}

#[test]
fn earlier_ones_can_be_typed_and_copied() {
    let session = Session::with_config(
        WORKING,
        &format!("{CONFIG}history = 2\nmenu = [\"menu\", \"-x\"]\n"),
    );
    session.wait_for_state("idle");
    let menu = |body: &str| {
        let body = format!("echo \"$*\" >\"$TEST/menu\"; cat >>\"$TEST/menu\"; {body}");
        write_program(&session.folder.join("bin/menu"), &body);
    };
    let code = |args: &[&str]| session.ztt(args).status.code();
    write_program(
        &session.folder.join("bin/wl-copy"),
        "echo \"$*\" >\"$TEST/copied\"; cat >>\"$TEST/copied\"",
    );
    menu("exit 0");
    for args in [&["pick"][..], &["type"], &["copy"]] {
        assert_eq!(code(args), Some(1), "there is nothing yet");
    }
    assert_eq!(session.read("menu"), "");
    for args in [["type", "x"], ["copy", "-1"]] {
        assert_eq!(code(&args), Some(2));
    }

    let text =
        "Mr. Quilter is the apostle of the middle classes, and we are glad to welcome his gospel.";
    for number in 1..=3 {
        session.run("start");
        session.wait_for_state("listening");
        // Not so soon that it counts as a repeat of the key.
        std::thread::sleep(Duration::from_millis(350));
        session.run("stop");
        let number = format!("{number}  ");
        wait_for("text", || {
            let history = session.ztt(&["history"]).stdout;
            history.starts_with(number.as_bytes())
        });
        session.wait_for_state("idle");
        std::thread::sleep(Duration::from_millis(350));
    }

    // Closed without a choice, which rofi and fuzzel tell in different ways.
    for body in ["exit 0", "exit 1", "exit 2"] {
        menu(body);
        assert_eq!(code(&["pick"]), Some(3), "{body}");
    }
    assert_eq!(session.read("menu"), format!("-x\n3  {text}\n2  {text}\n"));
    menu("echo '2  anything'; exit 10");
    assert_eq!(code(&["pick"]), Some(0));
    let copied = format!("--sensitive --type text/plain;charset=utf-8\n{text}");
    assert_eq!(session.read("copied"), copied);
    menu("echo '1  gone'; exit 10");
    assert_eq!(code(&["pick"]), Some(1));
    menu("exit 127");
    assert_eq!(code(&["pick"]), Some(1));
    for told in ["could not be copied", "menu failed"] {
        wait_for(told, || session.read("notifications").contains(told));
    }

    // The compositor is not real, so typing fails, but it was tried.
    let tries = || session.read("notifications").matches("typed").count();
    wait_for("three failures", || tries() == 3);
    menu("echo '3  x'");
    assert_eq!(code(&["pick"]), Some(0));
    wait_for("a fourth failure", || tries() == 4);
    session.wait_for_state("idle");
    assert_eq!(code(&["type", "2"]), Some(0));
    wait_for("a fifth failure", || tries() == 5);

    session.wait_for_state("idle");
    menu("echo '1  gone'");
    assert_eq!(code(&["pick"]), Some(1));
    wait_for("advice", || session.read("notifications").contains("Alt+1"));

    session.run("clear");
    assert_eq!(code(&["copy"]), Some(1));

    session.end_compositor();
    wait_for("end", || code(&["status"]) == Some(1));
    assert_eq!(code(&["pick"]), Some(1));
    fs::write(session.folder.join("ztt/config.toml"), "micro = 1").unwrap();
    assert_eq!(code(&["pick"]), Some(2));
    for told in ["does not answer", "mistake in the config"] {
        wait_for(told, || session.read("notifications").contains(told));
    }
}

#[test]
fn says_that_there_is_no_model() {
    let session = Session::with_config(WORKING, "model = \"other\"");
    session.wait_for_state("no-model");
    let status = String::from_utf8(session.ztt(&["status"]).stdout).unwrap();
    assert!(status.contains("ztt/models/other.gguf"), "{status}");
    assert_eq!(session.ztt(&["start"]).status.code(), Some(1));
    wait_for("notification", || {
        session.read("notifications").contains("no model")
    });
    assert_eq!(session.microphones(), (0, 0));

    fs::write(session.folder.join("ztt/config.toml"), CONFIG).unwrap();
    session.run("reload");
    assert_eq!(session.state(), "idle");
}

#[test]
fn keeps_its_model_if_the_new_one_is_damaged() {
    let session = Session::new(WORKING);
    let models = session.folder.join("ztt/models");
    let small = fs::read(models.join("small.gguf")).unwrap();
    // The header of the second one is fine.
    for (name, size) in [("header", 100), ("rest", small.len() / 2)] {
        fs::write(models.join(format!("{name}.gguf")), &small[..size]).unwrap();
        let config = format!("model = \"{name}\"\ndevice = \"cpu\"");
        fs::write(session.folder.join("ztt/config.toml"), config).unwrap();
        let output = session.ztt(&["reload"]);
        assert_eq!(output.status.code(), Some(1), "{name}: {output:?}");
        assert_eq!(session.state(), "idle");
        let status = String::from_utf8(session.ztt(&["status"]).stdout).unwrap();
        assert!(status.contains("\"model\":\"small\""), "{status}");
    }
}

#[test]
fn switches_to_another_model_and_remembers_it() {
    let session = Session::new(WORKING);
    let config = session.folder.join("ztt/config.toml");
    let models = session.folder.join("ztt/models");
    // As when all configs are links to one place.
    let kept = session.folder.join("kept.toml");
    fs::rename(&config, &kept).unwrap();
    symlink(&kept, &config).unwrap();
    symlink(models.join("small.gguf"), models.join("mine.gguf")).unwrap();
    let list = || String::from_utf8(session.ztt(&["model", "list"]).stdout).unwrap();
    assert!(list().contains("\n  mine "), "{}", list());
    assert!(list().contains("\n* small "));

    let output = session.ztt(&["model", "use", "mine"]);
    assert!(output.status.success(), "{output:?}");
    assert!(list().contains("\n* mine "));
    assert_eq!(
        fs::read_to_string(&kept).unwrap(),
        "model = \"mine\"\ndevice = \"cpu\"\n"
    );
    assert!(config.is_symlink());

    // One that does not work changes nothing.
    fs::write(models.join("bad.gguf"), "no").unwrap();
    for name in ["bad", "missing", "../mine"] {
        assert_eq!(session.ztt(&["model", "use", name]).status.code(), Some(1));
    }
    assert!(list().contains("\n* mine "));
    let status = String::from_utf8(session.ztt(&["status"]).stdout).unwrap();
    assert!(status.contains("\"model\":\"mine\""), "{status}");
}

#[test]
fn a_download_that_is_wrong_leaves_nothing() {
    let folder = std::env::temp_dir().join(format!("ztt-test-{}-models", std::process::id()));
    fs::create_dir_all(folder.join("bin")).unwrap();
    let models = folder.join("ztt/models");
    let get = |name: &str, error: &str| {
        let output = ztt(&folder, &["model", "get", name]).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let printed = String::from_utf8(output.stderr).unwrap();
        assert!(printed.contains(error), "{printed}");
    };
    get("other", "ztt model list");
    let name = "parakeet-ultra";
    for (curl, error) in [
        ("echo \"$*\" >\"$TEST/arguments\"; echo no", "checksum"),
        ("echo no; exit 22", "failed"),
    ] {
        write_program(&folder.join("bin/curl"), curl);
        get(name, error);
        // Only the file for the lock.
        assert_eq!(fs::read_dir(&models).unwrap().count(), 1);
    }
    let arguments = fs::read_to_string(folder.join("arguments")).unwrap();
    assert_eq!(
        arguments.trim_end(),
        "--disable --fail --location --proto =https --tlsv1.2 --max-filesize 740363168 \
         --connect-timeout 20 --speed-limit 1000 --speed-time 30 \
         https://huggingface.co/handy-computer/parakeet-ultra-gguf/resolve/\
         a1539be1b849ea7463b88343e5277b373d0c4ea9/parakeet-ultra-Q8_0.gguf"
    );
    // It could be one that the user made.
    fs::write(models.join(format!("{name}.gguf")), "mine").unwrap();
    get(name, "there already");
    let kept = fs::read_to_string(models.join(format!("{name}.gguf")));
    assert_eq!(kept.unwrap(), "mine");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn opens_the_microphone_only_from_start_to_stop() {
    let session = Session::new(WORKING);
    assert_eq!(session.state(), "idle");
    assert_eq!(session.microphones(), (0, 0));
    session.run("start");
    session.wait_for_state("listening");
    assert_eq!(session.microphones(), (1, 1));
    // As a held hotkey does.
    session.run("start");
    assert_eq!(session.microphones(), (1, 1));
    std::thread::sleep(Duration::from_millis(250));
    let stopped = Instant::now();
    session.run("stop");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    // The end of the last word.
    assert!(stopped.elapsed() >= Duration::from_millis(150));
    session.wait_for_state("idle");
    assert_eq!(session.microphones(), (1, 0));
}

#[test]
fn cancel_closes_the_microphone_at_once() {
    let session = Session::new(WORKING);
    session.run("toggle");
    session.wait_for_state("listening");
    session.run("cancel");
    assert_eq!(session.state(), "idle");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    assert_eq!(session.read("notifications"), "");
}

#[test]
fn reports_a_microphone_that_is_missing() {
    let session = Session::new(MISSING);
    session.run("start");
    wait_for("notification", || {
        session.read("notifications").contains("no sound")
    });
    assert_eq!(session.state(), "idle");
    assert_eq!(session.microphones(), (1, 0));
}

#[test]
fn reports_a_microphone_that_gives_nothing() {
    let session = Session::new(SILENT);
    session.run("start");
    assert_eq!(session.state(), "opening");
    wait_for("notification", || {
        session.read("notifications").contains("no sound")
    });
    assert_eq!(session.state(), "idle");
    wait_for("closed microphone", || session.microphones() == (1, 0));
}

#[test]
fn the_microphone_closes_when_the_daemon_is_killed() {
    let mut session = Session::new(WORKING);
    session.run("start");
    session.wait_for_state("listening");
    session.daemon.kill().unwrap();
    session.daemon.wait().unwrap();
    wait_for("closed microphone", || session.microphones() == (1, 0));

    let output = session.ztt(&["start"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not running"));

    // The next one replaces the socket that was left behind.
    session.daemon = ztt(&session.folder, &["daemon"]).spawn().unwrap();
    session.wait_until_ready();
    session.wait_for_state("idle");
}

#[test]
fn reload_uses_the_new_config_or_says_what_is_wrong() {
    let session = Session::new(WORKING);
    fs::write(
        session.folder.join("ztt/config.toml"),
        format!("{CONFIG}microphone = \"-a b\""),
    )
    .unwrap();
    session.run("reload");
    session.run("start");
    session.wait_for_state("listening");
    assert!(session.read("arguments").ends_with(" --device=-a b\n"));
    session.run("cancel");

    fs::write(session.folder.join("ztt/config.toml"), "micro = 1").unwrap();
    let output = session.ztt(&["reload"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("config.toml"));
    assert_eq!(session.ztt(&["daemon"]).status.code(), Some(2));
}

#[test]
fn only_the_owner_can_reach_the_socket() {
    let session = Session::new(WORKING);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&session.socket()), 0o600);
    assert_eq!(mode(&session.folder.join("ztt/wayland-test.lock")), 0o600);

    let second = session.ztt(&["daemon"]);
    assert_eq!(second.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));
    assert_eq!(session.state(), "idle");

    // Other users could replace what is in there, or the folder itself.
    let is_refused = |why: &str| {
        let output = session.ztt(&["daemon"]);
        assert!(String::from_utf8_lossy(&output.stderr).contains(why));
    };
    let folder = session.folder.join("ztt");
    for path in [&folder, &session.folder] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o750)).unwrap();
        is_refused("for you alone");
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    is_refused("already running");
    fs::rename(&folder, session.folder.join("other")).unwrap();
    symlink(session.folder.join("other"), &folder).unwrap();
    is_refused("for you alone");

    let mut elsewhere = ztt(&session.folder, &["status"]);
    let output = elsewhere.env("WAYLAND_DISPLAY", "../wayland-test").output();
    let error = String::from_utf8(output.unwrap().stderr).unwrap();
    assert!(error.contains("not a plain name"), "{error}");
}

#[test]
fn other_programs_cannot_read_the_memory() {
    let session = Session::new(WORKING);
    let proc = Path::new("/proc").join(session.daemon.id().to_string());
    // The kernel also makes no core dump of such a process.
    let error = fs::read(proc.join("environ")).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
}

#[test]
fn bad_requests_do_no_harm() {
    let session = Session::new(WORKING);
    for request in [
        &b"\n"[..],
        b"{\n",
        b"\"fly\"\n",
        b"\xff\n",
        b"\"start\"\n\"start\"\n",
    ] {
        assert!(session.send(request).contains("Err"), "{request:?}");
    }
    // Without an answer, as it does not wait for the end.
    let mut huge = vec![b'x'; 1 << 20];
    huge.push(b'\n');
    assert_eq!(session.send(&huge), "");
    // Slow ones, more than there is room for, delay the others only until they are late.
    let slow: Vec<_> = (0..40)
        .map(|_| {
            let mut stream = session.connect();
            stream.write_all(b"\"sta").unwrap();
            stream
        })
        .collect();
    let start = Instant::now();
    assert_eq!(session.state(), "idle");
    assert!(start.elapsed() < Duration::from_millis(3500));
    for mut stream in slow {
        let _ = stream.read_to_end(&mut Vec::new());
    }
    assert_eq!(session.microphones(), (0, 0));
}

#[test]
fn a_follower_gets_every_status() {
    let session = Session::new(WORKING);
    let mut follower = session.connect();
    follower
        .write_all(b"{\"status\":{\"follow\":true}}\n")
        .unwrap();
    let mut lines = BufReader::new(follower).lines();
    let mut expect = |state: &str| {
        let line = lines.next().unwrap().unwrap();
        let state = format!("\"state\":\"{state}\"");
        assert!(line.contains(&state), "{line}, not {state}");
    };
    expect("idle");
    session.run("start");
    expect("opening");
    expect("listening");
    session.run("cancel");
    expect("idle");

    let others: Vec<_> = (0..7)
        .map(|_| {
            let mut stream = session.connect();
            stream
                .write_all(b"{\"status\":{\"follow\":true}}\n")
                .unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            stream
        })
        .collect();
    let mut refused = ztt(&session.folder, &["status", "--follow"])
        .spawn()
        .unwrap();
    wait_for("refusal", || refused.try_wait().unwrap().is_some());
    assert_eq!(refused.wait().unwrap().code(), Some(1));
    drop(others);
    session.wait_for_state("idle");
}

#[test]
fn ends_with_the_compositor() {
    // `parec` would never notice by itself.
    let mut session = Session::new(SILENT);
    session.run("start");
    wait_for("microphone", || session.microphones() == (1, 1));
    session.end_compositor();
    assert_eq!(session.daemon.wait().unwrap().code(), Some(0));
    assert_eq!(session.microphones(), (1, 0));

    // Also while there is something to transcribe.
    let mut session = Session::new(WORKING);
    session.run("start");
    session.wait_for_state("listening");
    std::thread::sleep(Duration::from_millis(350));
    session.run("stop");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    std::thread::sleep(Duration::from_millis(100));
    session.end_compositor();
    assert_eq!(session.daemon.wait().unwrap().code(), Some(0));
}

#[test]
fn what_is_cancelled_while_it_is_transcribed_is_forgotten() {
    let session = Session::new(WORKING);
    let history = || String::from_utf8(session.ztt(&["history"]).stdout).unwrap();
    session.run("start");
    session.wait_for_state("listening");
    session.run("stop");
    session.wait_for_state("working");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    session.run("cancel");
    session.wait_for_state("idle");
    assert_eq!(history(), "");
    assert_eq!(session.read("notifications"), "");

    // The next one is not cancelled too.
    std::thread::sleep(Duration::from_millis(600));
    session.run("start");
    session.wait_for_state("listening");
    session.run("stop");
    wait_for("text", || !history().is_empty());
}

#[test]
fn typing_can_be_cancelled_even_if_the_compositor_hangs() {
    let session = Session::new(WORKING);
    session.is_hanging.store(true, Ordering::Relaxed);
    session.run("start");
    session.wait_for_state("listening");
    session.run("stop");
    wait_for("text", || !session.ztt(&["history"]).stdout.is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(session.state(), "working");
    session.run("cancel");
    wait_for("end", || session.state() == "idle");
    assert_eq!(session.read("notifications"), "");
}

#[test]
fn refuses_what_would_write_down_what_is_said() {
    let folder = Path::new("/nonexistent");
    for name in [
        "TRANSCRIBE_DUMP_DIR",
        "TRANSCRIBE_SORTFORMER_OFFLINE_DUMP",
        "WAYLAND_DEBUG",
    ] {
        let output = ztt(folder, &["daemon"]).env(name, "1").output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains(name));
    }
}

#[test]
fn refuses_wrong_usage() {
    let output = ztt(Path::new("/nonexistent"), &["fly"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Usage"));
}
