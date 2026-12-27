#!/usr/bin/env python3
"""Dictates a sentence with the installed ztt, and prints what came out of it.

Usage: dev/try-installed.py MODEL, for example "$(dev/model.sh)".

It has folders of its own, and stand-ins for the compositor, the microphone and the desktop, so
it also runs in a container. Nothing is typed, so the text has to be in the history.
"""

import array
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

SPEECH = Path(__file__).parent.parent / "crates/ztt/src/speech.s16"


def write_program(path, body):
    path.write_text(f"#!/bin/sh\n{body}\n")
    path.chmod(0o755)


def compositor(path):
    """Takes everybody, answers nobody, and keeps only the first, which is the daemon's."""
    listener = socket.socket(socket.AF_UNIX)
    listener.bind(str(path))
    listener.listen()
    kept = []

    def serve():
        while True:
            connection = listener.accept()[0]
            if not kept:
                kept.append(connection)
            else:
                connection.close()

    threading.Thread(target=serve, daemon=True).start()


def wait_for(what, is_done):
    end = time.monotonic() + 60
    while not (result := is_done()):
        if time.monotonic() > end:
            sys.exit(f"no {what}")
        time.sleep(0.05)
    return result


def main():
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        (folder / "bin").mkdir()
        (folder / "ztt/models").mkdir(parents=True, mode=0o700)
        (folder / "ztt").chmod(0o700)
        (folder / "ztt/models/small.gguf").symlink_to(Path(sys.argv[1]).resolve())
        (folder / "ztt/config.toml").write_text('model = "small"\n')
        speech = array.array("h", SPEECH.read_bytes())
        (folder / "speech").write_bytes(array.array("f", (x / 32768 for x in speech)).tobytes())
        silence = "while head -c 3200 /dev/zero; do sleep 0.05; done"
        write_program(folder / "bin/parec", f"cat {folder}/speech; {silence}")
        for name in ("busctl", "notify-send"):
            write_program(folder / "bin" / name, "exit 0")
        compositor(folder / "wayland-test")
        environment = {
            "PATH": f"{folder}/bin:/usr/bin",
            "HOME": str(folder),
            "XDG_RUNTIME_DIR": str(folder),
            "XDG_CONFIG_HOME": str(folder),
            "XDG_DATA_HOME": str(folder),
            "WAYLAND_DISPLAY": "wayland-test",
        }

        def ztt(*arguments):
            command = ["ztt", *arguments]
            return subprocess.run(
                command,
                env=environment,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                text=True,
                timeout=10,
            ).stdout

        def is_in(state):
            status = ztt("status")
            return status and json.loads(status)["state"] == state and status

        daemon = subprocess.Popen(["ztt", "daemon"], env=environment)
        try:
            print(wait_for("model", lambda: is_in("idle")), end="")
            ztt("start")
            wait_for("sound", lambda: is_in("listening"))
            time.sleep(0.5)
            ztt("stop")
            text = wait_for("text", lambda: ztt("history"))
        finally:
            daemon.kill()
            daemon.wait()
    print(text, end="")
    if "Quilter is the apostle of the middle classes" not in text:
        sys.exit("that is not what was said")


main()
