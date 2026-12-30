//! The real program, with stand-ins for the compositor, `parec` and `notify-send`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "it is a test"
)]

mod harness;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use harness::{
    CONFIG, LOUD, MISSING, SILENT, SPEAKERS, Session, UNPLUGGED, WORKING, wait_for, write_program,
    ztt,
};

/// What `ztt status --follow` sends.
const FOLLOW: &[u8] = b"{\"status\":{\"follow\":true}}\n";

#[test]
fn writes_down_what_was_said() {
    let session = Session::new(WORKING);
    let history = || session.prints(&["history"]);
    assert_eq!(history(), "");
    session.start();
    session.run("stop");
    wait_for("text", || !history().is_empty());
    let text = history();
    assert!(text.starts_with("1  Mr. Quilter is the"), "{text}");
    let status = session.prints(&["status"]);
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
        session.start();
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
    session.configure("micro = 1");
    assert_eq!(code(&["pick"]), Some(2));
    for told in ["does not answer", "mistake in the config"] {
        wait_for(told, || session.read("notifications").contains(told));
    }
}

#[test]
fn says_that_there_is_no_model() {
    let session = Session::with_config(WORKING, "model = \"other\"");
    session.wait_for_state("no-model");
    let status = session.prints(&["status"]);
    assert!(status.contains("ztt/models/other.gguf"), "{status}");
    assert_eq!(session.ztt(&["start"]).status.code(), Some(1));
    wait_for("notification", || {
        session.read("notifications").contains("no model")
    });
    assert_eq!(session.microphones(), (0, 0));

    session.configure(CONFIG);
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
        session.configure(&config);
        let output = session.ztt(&["reload"]);
        assert_eq!(output.status.code(), Some(1), "{name}: {output:?}");
        assert_eq!(session.state(), "idle");
        let status = session.prints(&["status"]);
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
    let list = || session.prints(&["model", "list"]);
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
    let status = session.prints(&["status"]);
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
    std::thread::sleep(Duration::from_millis(350));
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
        session
            .read("notifications")
            .contains("No microphone was found")
    });
    assert_eq!(session.state(), "idle");
    assert_eq!(session.microphones(), (1, 0));

    session.configure(&format!("{CONFIG}microphone = \"mic\""));
    session.run("reload");
    // Not a hotkey that is still held.
    std::thread::sleep(Duration::from_millis(600));
    session.run("start");
    wait_for("notification", || {
        session.read("notifications").contains("in the config")
    });

    // Not removed, as the real one would run then.
    let refused = "echo 'Connection failure: Connection refused' >&2; exit 1";
    write_program(&session.folder.join("bin/parec"), refused);
    std::thread::sleep(Duration::from_millis(600));
    session.run("start");
    wait_for("notification", || {
        session.read("notifications").contains("cannot be reached")
    });
    assert_eq!(session.state(), "idle");
}

#[test]
fn does_not_record_what_the_speakers_play() {
    let session = Session::new(SPEAKERS);
    session.run("start");
    wait_for("notification", || {
        session
            .read("notifications")
            .contains("No microphone was found")
    });
    assert_eq!(session.state(), "idle");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    assert_eq!(session.prints(&["history"]), "");
}

#[test]
fn keeps_what_it_heard_until_the_microphone_was_unplugged() {
    let session = Session::new(UNPLUGGED);
    session.start();
    fs::write(session.folder.join("unplugged"), "").unwrap();
    wait_for("notification", || {
        session.read("notifications").contains("stopped by itself")
    });
    assert_ne!(session.prints(&["history"]), "");
    wait_for("closed microphone", || session.microphones() == (1, 0));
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
fn turns_down_the_volume_while_it_records() {
    // 30 %, in the steps that this output has.
    let quiet = "16384 8192\n";
    let config = format!("{CONFIG}volume_while_recording = 30\n");
    let mut session = Session::with_config(WORKING, &config);
    session.wait_for_state("idle");
    let is = |session: &Session, volume| wait_for(volume, || session.read("volume") == volume);
    assert_eq!(session.read("volume"), LOUD);
    for end in ["stop", "cancel", "finish"] {
        session.start();
        is(&session, quiet);
        session.run(end);
        is(&session, LOUD);
        session.wait_for_state("idle");
        std::thread::sleep(Duration::from_millis(600));
    }

    // Somebody else changed it.
    session.start();
    is(&session, quiet);
    fs::write(session.folder.join("volume"), "25000 12000\n").unwrap();
    session.run("cancel");
    wait_for("end of it", || {
        session.read("ztt/wayland-test.volume").is_empty()
    });
    assert_eq!(session.read("volume"), "25000 12000\n");
    fs::write(session.folder.join("volume"), LOUD).unwrap();
    std::thread::sleep(Duration::from_millis(600));

    // It is unplugged, and there again for the next recording.
    session.start();
    is(&session, quiet);
    fs::write(session.folder.join("unplugged"), "").unwrap();
    session.run("cancel");
    std::thread::sleep(Duration::from_millis(600));
    fs::remove_file(session.folder.join("unplugged")).unwrap();
    session.start();
    is(&session, quiet);
    session.run("cancel");
    is(&session, LOUD);
    std::thread::sleep(Duration::from_millis(600));

    // The next daemon puts it back.
    session.start();
    is(&session, quiet);
    session.daemon.kill().unwrap();
    session.daemon.wait().unwrap();
    assert_eq!(session.read("volume"), quiet);
    session.daemon = ztt(&session.folder, &["daemon"]).spawn().unwrap();
    session.wait_until_ready();
    is(&session, LOUD);
    session.wait_for_state("idle");

    // So does this one when it ends by itself.
    session.start();
    is(&session, quiet);
    session.end_compositor();
    assert_eq!(session.daemon.wait().unwrap().code(), Some(0));
    assert_eq!(session.read("volume"), LOUD);
}

#[test]
fn a_sound_server_that_hangs_keeps_nobody_waiting() {
    let config = format!("{CONFIG}volume_while_recording = 30\n");
    let mut session = Session::with_config(WORKING, &config);
    session.wait_for_state("idle");
    write_program(&session.folder.join("bin/pactl"), "exec sleep 60");
    session.start();
    let stopped = Instant::now();
    session.run("cancel");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    assert!(stopped.elapsed() < Duration::from_secs(1));
    session.end_compositor();
    assert_eq!(session.daemon.wait().unwrap().code(), Some(0));
}

#[test]
fn leaves_the_volume_alone_by_default() {
    let session = Session::new(WORKING);
    session.start();
    session.run("cancel");
    session.wait_for_state("idle");
    assert!(!session.folder.join("asked").exists());
}

#[test]
fn reload_uses_the_new_config_or_says_what_is_wrong() {
    let session = Session::new(WORKING);
    session.configure(&format!("{CONFIG}microphone = \"-a b\""));
    session.run("reload");
    session.run("start");
    session.wait_for_state("listening");
    assert!(session.read("arguments").ends_with(" --device=-a b\n"));

    // Even if reading it hangs, the microphone can be closed.
    let config = session.folder.join("ztt/config.toml");
    fs::remove_file(&config).unwrap();
    let made = Command::new("mkfifo").arg(&config).status();
    assert!(made.unwrap().success());
    let mut reload = ztt(&session.folder, &["reload"]).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let second = session.ztt(&["reload"]);
    assert!(String::from_utf8_lossy(&second.stderr).contains("still being read"));
    session.run("cancel");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    // Once it can be read, all is well again.
    fs::write(&config, CONFIG).unwrap();
    assert!(reload.wait().unwrap().success());
    fs::remove_file(&config).unwrap();

    session.configure("micro = 1");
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
    let says = |command: &str, why: &str| {
        let output = session.ztt(&[command]);
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(why), "{command}: {error}");
    };
    let is_refused = |why: &str| says("daemon", why);
    let folder = session.folder.join("ztt");
    for path in [&folder, &session.folder] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o750)).unwrap();
        is_refused("for you alone");
        // So it could also be the daemon of somebody else.
        says("history", "for you alone");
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

    // Nor that of a command which waits, and may have the history.
    let mut follower = ztt(&session.folder, &["status", "--follow"]);
    let mut follower = follower.stdout(Stdio::piped()).spawn().unwrap();
    let mut first = [0];
    follower
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut first)
        .unwrap();
    let proc = Path::new("/proc").join(follower.id().to_string());
    let error = fs::read(proc.join("environ")).unwrap_err();
    follower.kill().unwrap();
    follower.wait().unwrap();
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
    // Slow ones, far more than there is room for, do not delay the others.
    let slow: Vec<_> = (0..100)
        .map(|_| {
            let mut stream = session.connect();
            stream.write_all(b"\"sta").unwrap();
            stream
        })
        .collect();
    let start = Instant::now();
    assert_eq!(session.state(), "idle");
    assert!(start.elapsed() < Duration::from_secs(1));
    for mut stream in slow {
        let _ = stream.read_to_end(&mut Vec::new());
    }
    assert_eq!(session.microphones(), (0, 0));
}

#[test]
fn a_follower_gets_every_status() {
    let session = Session::new(WORKING);
    let mut follower = session.connect();
    follower.write_all(FOLLOW).unwrap();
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
            stream.write_all(FOLLOW).unwrap();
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
    session.start();
    session.run("stop");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    std::thread::sleep(Duration::from_millis(100));
    session.end_compositor();
    assert_eq!(session.daemon.wait().unwrap().code(), Some(0));
}

#[test]
fn what_is_cancelled_while_it_is_transcribed_is_forgotten() {
    let session = Session::new(WORKING);
    let history = || session.prints(&["history"]);
    session.start();
    session.run("stop");
    session.wait_for_state("working");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    session.run("cancel");
    session.wait_for_state("idle");
    assert_eq!(history(), "");
    assert_eq!(session.read("notifications"), "");

    // The next one is not cancelled too.
    std::thread::sleep(Duration::from_millis(600));
    session.start();
    session.run("stop");
    wait_for("text", || !history().is_empty());
}

#[test]
fn what_is_finished_goes_to_the_history_and_is_not_typed() {
    let session = Session::new(WORKING);
    session.start();
    session.run("finish");
    wait_for("closed microphone", || session.microphones() == (1, 0));
    wait_for("text", || !session.prints(&["history"]).is_empty());
    session.wait_for_state("idle");
    wait_for("notification", || !session.read("notifications").is_empty());
    let notifications = session.read("notifications");
    assert_eq!(notifications.lines().count(), 1, "{notifications}");
    assert!(notifications.contains("was not typed"), "{notifications}");
}

#[test]
fn typing_can_be_cancelled_even_if_the_compositor_hangs() {
    let session = Session::new(WORKING);
    session.is_hanging.store(true, Ordering::Relaxed);
    session.start();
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
