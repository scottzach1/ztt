#!/usr/bin/env python3
"""Records the animations of the README, in a headless river that nobody sees.

Usage: dev/demo/record.py dictate|pick OUTPUT.webp

Needs river, zbspwm, Chrome, fuzzel, awww, wlr-randr, grim, espeak-ng, ffmpeg and Pillow, the
default model in ~/.local/share/ztt/models, and a build of ztt with
`cargo build --release --features vulkan --bins --examples`. CARGO_TARGET_DIR says where that is.

The voice is synthetic, and takes the place of the microphone. The rest is what really happens,
at its real speed.
"""

import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
BUILD = Path(os.environ.get("CARGO_TARGET_DIR", HERE.parents[1] / "target")) / "release"
MODELS = Path.home() / ".local/share/ztt/models"
WIDTH, HEIGHT = 960, 540
RATE = 15
MESSAGE = (
    "Nearly there! The train was late, so I will be there in ten minutes. "
    "Could you order me a coffee, please?"
)
EARLIER = ["Happy birthday! Shall we have lunch on Friday?", "The keys are under the blue flower pot."]


def wait_for(what, is_true):
    for _ in range(600):
        if is_true():
            return
        time.sleep(0.05)
    sys.exit(f"no {what}")


class Desktop:
    def __init__(self, output):
        self.dir = Path(tempfile.mkdtemp(prefix="ztt-demo-"))
        self.children = []
        self.caption = None
        self.filming = None
        self.output = output
        d = self.dir
        for name in ["bin", "home", "config/zbspwm", "config/sxhkd", "config/ztt", "data/ztt"]:
            (d / name).mkdir(parents=True)
        (d / "data/ztt/models").symlink_to(MODELS)
        # The orb has the space below the window.
        self.write(
            "config/zbspwm/bspwmrc",
            "#!/bin/sh\nbspc config window_gap 14\nbspc config border_width 0\n"
            "bspc config bottom_padding 96\n",
        )
        self.write("config/sxhkd/sxhkdrc", "super + d\n\tztt start\nsuper + @d\n\tztt stop\n")
        self.write(
            "config/ztt/config.toml",
            'menu = ["fuzzel", "--dmenu", "--prompt", "ztt ", "--font", "Adwaita Sans:size=13", '
            '"--width", "56", "--lines", "3"]\n[look]\ntheme = "light"\nfont = "Adwaita Sans"\n',
        )
        # What is said, and then silence.
        self.write(
            "bin/parec",
            f"#!/bin/sh\ncat {d}/speech\nwhile head -c 1280 /dev/zero; do sleep 0.02; done\n",
        )
        self.write("bin/notify-send", f'#!/bin/sh\necho "$@" >>{d}/log\n')
        self.write(
            "init",
            f"#!/bin/sh\nwlr-randr --output HEADLESS-1 --custom-mode {WIDTH}x{HEIGHT}\n"
            f'echo "$WAYLAND_DISPLAY" >{d}/display\nexec zbspwm\n',
        )
        keep = ("LANG",)
        self.env = {name: os.environ[name] for name in keep if name in os.environ}
        self.env |= {
            "PATH": f"{d}/bin:{BUILD}:{BUILD}/examples:{os.environ['PATH']}",
            "HOME": f"{d}/home",
            "SHELL": "/bin/sh",
            "XDG_RUNTIME_DIR": str(d),
            "XDG_CONFIG_HOME": f"{d}/config",
            "XDG_DATA_HOME": f"{d}/data",
            "DBUS_SESSION_BUS_ADDRESS": "disabled:",
        }
        river = self.env | {
            "WLR_BACKENDS": "headless",
            "WLR_RENDERER": "pixman",
            "WLR_LIBINPUT_NO_DEVICES": "1",
        }
        self.start(["river", "-c", f"{d}/init"], env=river)
        wait_for("display", lambda: (d / "display").exists() and (d / "display").read_text())
        self.env["WAYLAND_DISPLAY"] = (d / "display").read_text().strip()
        self.wallpaper()
        self.start(["ztt", "daemon"])
        wait_for("ztt", lambda: self.state() == "idle")

    def write(self, name, text):
        (self.dir / name).write_text(text)
        (self.dir / name).chmod(0o755)

    def start(self, command, **options):
        options.setdefault("env", self.env)
        log = open(self.dir / "log", "a")
        # `env` finds the program in the PATH of the session.
        child = subprocess.Popen(
            ["env", *command], stdout=log, stderr=log, start_new_session=True, **options
        )
        self.children.append(child)
        return child

    def ask(self, *command):
        return subprocess.run(["env", *command], env=self.env, capture_output=True, text=True).stdout

    def state(self):
        status = self.ask("ztt", "status")
        return status.split('"')[3] if status else None

    def wallpaper(self):
        small = Image.new("RGB", (32, 18))
        for x in range(32):
            for y in range(18):
                t = (x / 31 + y / 17) / 2
                ends = zip((66, 52, 140), (238, 128, 120))
                small.putpixel((x, y), tuple(int(a + (b - a) * t) for a, b in ends))
        small.resize((WIDTH, HEIGHT), Image.Resampling.BICUBIC).save(self.dir / "wall.png")
        self.start(["awww-daemon"])
        show = ["env", "awww", "img", "--transition-type", "none", f"{self.dir}/wall.png"]
        wait_for(
            "wallpaper",
            lambda: subprocess.run(show, env=self.env, capture_output=True).returncode == 0,
        )

    def open_chat(self):
        # Without a network, as nothing here needs one.
        self.start(
            ["unshare", "-rn", "google-chrome-stable", "--no-sandbox", "--test-type"]
            + [f"--user-data-dir={self.dir}/chrome", "--ozone-platform=wayland", "--no-first-run"]
            + ["--disable-gpu", "--password-store=basic", f"--app=file://{HERE}/chat.html"]
        )
        time.sleep(4)

    def speak(self, text):
        """What the microphone hears next. Returns how long that takes."""
        wave = ["espeak-ng", "-v", "en-gb", "-s", "165", "-w", f"{self.dir}/speech.wav", text]
        subprocess.run(wave, check=True)
        raw = ["ffmpeg", "-v", "error", "-y", "-i", f"{self.dir}/speech.wav", "-ar", "16000"]
        subprocess.run([*raw, "-ac", "1", "-f", "f32le", f"{self.dir}/whole"], check=True)
        size = (self.dir / "whole").stat().st_size
        # Not faster than somebody speaks.
        self.write(
            "speech.py",
            "import sys, time\n"
            f"data, start = open('{self.dir}/whole', 'rb').read(), time.monotonic()\n"
            "for at in range(0, len(data), 1280):\n"
            "    time.sleep(max(0, start + at / 64000 - time.monotonic()))\n"
            "    sys.stdout.buffer.write(data[at:at + 1280])\n"
            "    sys.stdout.flush()\n",
        )
        self.write(
            "bin/parec",
            f"#!/bin/sh\npython3 {self.dir}/speech.py\n"
            "while head -c 1280 /dev/zero; do sleep 0.02; done\n",
        )
        return size / 64000

    def hold(self, seconds):
        """Super + D, as somebody would hold it."""
        child = self.start(
            ["hold", "super+d", str(round(seconds * 1000))], stdin=subprocess.DEVNULL
        )
        child.wait()

    def film(self):
        self.filming = threading.Event()
        self.thread = threading.Thread(target=self.take_pictures)
        self.thread.start()

    def take_pictures(self):
        video = subprocess.Popen(
            ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24"]
            + ["-s", f"{WIDTH}x{HEIGHT}", "-r", str(RATE), "-i", "-", "-loop", "0"]
            + ["-c:v", "libwebp_anim", "-quality", "80", "-compression_level", "5", self.output],
            stdin=subprocess.PIPE,
        )
        start, count = time.monotonic(), 0
        while not self.filming.is_set():
            shot = subprocess.run(
                ["grim", "-t", "ppm", "-"], env=self.env, capture_output=True, check=True
            )
            picture = Image.frombytes("RGB", (WIDTH, HEIGHT), shot.stdout[-WIDTH * HEIGHT * 3 :])
            if self.caption:
                draw_caption(picture, self.caption)
            # As often as time went by, so that it plays at the real speed.
            due = int((time.monotonic() - start) * RATE) + 1
            for _ in range(due - count):
                video.stdin.write(picture.tobytes())
            count = max(count, due)
            time.sleep(max(0, start + count / RATE - time.monotonic()))
        video.stdin.close()
        video.wait()

    def close(self):
        if self.filming:
            self.filming.set()
            self.thread.join()
        for child in reversed(self.children):
            for sign in [signal.SIGTERM, signal.SIGKILL]:
                try:
                    os.killpg(child.pid, sign)
                    time.sleep(0.1)
                except ProcessLookupError:
                    break
            child.wait()
        shutil.rmtree(self.dir, ignore_errors=True)


def draw_caption(picture, text):
    """What is pressed, at the top."""
    font = ImageFont.truetype("AdwaitaSans-Regular.ttf", 18)
    width = font.getlength(text) + 36
    left, top = (WIDTH - width) / 2, 24
    place = (left, top, left + width, top + 38)
    layer = Image.new("RGBA", picture.size)
    draw = ImageDraw.Draw(layer)
    draw.rounded_rectangle(place, 12, fill=(22, 24, 34, 235), outline=(255, 255, 255, 60))
    draw.text((WIDTH / 2, top + 19), text, font=font, fill="white", anchor="mm")
    picture.paste(layer, (0, 0), layer)


def dictate(desktop):
    """Hold a key, talk, and let go."""
    desktop.open_chat()
    length = desktop.speak(MESSAGE)
    desktop.film()
    time.sleep(0.8)
    desktop.caption = "Hold Super + D and talk"
    desktop.hold(length + 0.4)
    desktop.caption = None
    wait_for("text", lambda: desktop.state() == "idle")
    time.sleep(1.2)
    desktop.caption = "Enter"
    desktop.start(["hold", "enter", "50"], stdin=subprocess.DEVNULL).wait()
    time.sleep(0.4)
    desktop.caption = None
    time.sleep(2)


def pick(desktop):
    """Type an earlier dictation again."""
    for text in [*EARLIER, MESSAGE]:
        length = desktop.speak(text)
        desktop.hold(length + 0.4)
        wait_for("text", lambda: desktop.state() == "idle")
        time.sleep(0.6)
    desktop.open_chat()
    desktop.film()
    time.sleep(0.8)
    desktop.caption = "Super + V"
    desktop.start(["ztt", "pick"])
    time.sleep(2)
    desktop.caption = "Enter"
    desktop.start(["hold", "enter", "50"], stdin=subprocess.DEVNULL).wait()
    time.sleep(0.5)
    desktop.caption = None
    time.sleep(2.5)


DEMOS = {"dictate": dictate, "pick": pick}


def main():
    name, output = sys.argv[1:]
    desktop = Desktop(output)
    try:
        DEMOS[name](desktop)
    except BaseException:
        print((desktop.dir / "log").read_text()[-3000:], file=sys.stderr)
        raise
    finally:
        desktop.close()


main()
