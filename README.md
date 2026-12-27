<h1 align="center">
  <img src="docs/media/banner.webp" alt="ztt: Local Wayland dictation tool that types at your cursor">
</h1>

<p align="center">
  <a href="https://github.com/scottzach1/ztt/actions/workflows/checks.yml"><img src="https://github.com/scottzach1/ztt/actions/workflows/checks.yml/badge.svg?branch=main" alt="Checks"></a>
  <a href="https://github.com/scottzach1/ztt/actions/workflows/tests.yml"><img src="https://github.com/scottzach1/ztt/actions/workflows/tests.yml/badge.svg?branch=main" alt="Tests"></a>
  <a href="https://github.com/scottzach1/ztt/releases"><img src="https://img.shields.io/github/v/release/scottzach1/ztt" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/scottzach1/ztt" alt="Licence"></a>
  <a href="rust-toolchain.toml"><img src="https://img.shields.io/badge/rust-stable-orange" alt="Rust, stable"></a>
</p>

ztt is a local speech-to-text daemon for Wayland, written in Rust. Hold a hotkey, speak,
and release: ztt transcribes your voice on your own machine and types the result into the
focused window. It is built for Linux users who want quick, private dictation without cloud
services, browser extensions, or bloated desktop apps—similar in spirit to Blurt on macOS.

<p align="center">
  <img src="docs/media/dictate.webp" width="720" alt="A key is held, bars move with the voice, the words appear above them while talking, then the text is typed into a chat and sent">
</p>

## What it does

- **Stays on your machine.** Speech recognition runs locally via `transcribe.cpp` on a
  Vulkan GPU or the CPU. The background service runs under systemd with no network access
  and a read-only home directory.
- **Fast after startup.** The daemon keeps the model warm in memory so text arrives a
  fraction of a second after you stop speaking.
- **Hold, double-tap, or toggle.** Hold a key for short notes, tap it twice to keep
  recording hands-free until the next tap, or bind a single toggle key.
- **Floating status pill.** A small overlay at the bottom of the screen shows when the
  microphone is open, with bars that react to your voice. On a GPU, a live caption above
  the pill shows what ztt has heard so far.
- **Printable typing only.** ztt types through a Wayland virtual keyboard and can only
  emit printable characters—it can never press Enter, send a chat message, or execute a
  shell command.
- **Exchangeable models and custom words.** Switch between Parakeet, Cohere, Whisper, or
  your own GGUF models without recompiling. Add domain jargon to `vocabulary` and fix
  recurring misrecognitions with `[replacements]`.
- **In-memory history and picker.** Recent dictations (50 by default) stay in RAM so you
  can re-type or copy them later, and vanish on logout, reboot, or restart. `ztt pick`
  opens them in a dmenu-style menu such as `fuzzel`.

<p align="center">
  <img src="docs/media/pick.webp" width="720" alt="An earlier dictation is chosen in a menu and typed again">
</p>

## Status and known limits

ztt is at version 0.1.0. It works and has just entered daily use by its author on a single
machine (Arch Linux, x86-64, [river](https://codeberg.org/river/river) 0.5.2 with
[zbspwm](https://github.com/scottzach1/zbspwm), NVIDIA RTX 3080).

Please keep these limits in mind before trying it:

- **ASCII typing only for now ([#15]).** English is the default, and other models support
  more languages, but typing currently handles printable ASCII characters only. If a
  transcript contains characters outside ASCII, ztt skips typing and keeps the full text in
  history so you can copy it.
- **Compositor support.** Tested only on river with zbspwm. Any Wayland compositor that
  implements `zwp_virtual_keyboard_v1`—and `wlr-layer-shell` for the floating pill—such as
  Sway or Hyprland should work, though none have been tested yet. GNOME and KDE are not
  supported because they do not allow virtual keyboard typing this way.
- **Source build only.** ztt is not packaged in the AUR or distribution repositories.
- **CPU mode has no live captions.** CPU transcription is still fast (about 0.33 s for 10
  seconds of speech on a Ryzen 5900X, compared to 0.07 s on an RTX 3080), but live preview
  text above the pill requires a GPU.
- **GPU memory.** The default model uses roughly 1.3 GB of VRAM while loaded.
- **No persistence.** Dictation history lives only in the daemon's memory and is cleared
  when the service restarts or you log out.
- **Security review pending ([#16]).** Individual changes have been reviewed, and the
  service is hardened, but the whole-project security audit has not yet been carried out.

## Requirements

- A Wayland compositor supporting `zwp_virtual_keyboard_v1` (plus `wlr-layer-shell` if you
  want the floating pill).
- PulseAudio, or PipeWire with its PulseAudio compatibility server, and `parec`
  (in `libpulse` on Arch, `pulseaudio-utils` on Debian, Ubuntu and Fedora).
- A systemd user session for the background service.
- Build tools: Rust 1.89 or newer (from `rustup` if your distribution's is older), CMake, and a
  C++ compiler. For a GPU build, you also need `shaderc` (`glslc`), SPIR-V headers, Vulkan
  headers, the Vulkan ICD loader, and the Vulkan driver for your GPU.
- Optional runtime helpers:
  - `fuzzel` (or any dmenu-compatible menu) for `ztt pick`
  - `wl-clipboard` (`wl-copy`) for `ztt copy` and copying from the menu
  - `libnotify` (`notify-send`) for desktop error notifications
  - `curl` for downloading models with `ztt model get`
  - `busctl` (systemd) and `fc-match` (fontconfig) for matching your desktop theme and font
    in the pill

## Installing

Clone the repository:

```sh
git clone https://github.com/scottzach1/ztt.git
cd ztt
```

Both installation paths below were verified in a clean Arch Linux container. Building takes
roughly one to three minutes on a Ryzen 5900X. If you already use `rustup` instead of
Arch's `rust` package, leave `rust` out of the `pacman` command.

### With a GPU (Vulkan)

Install the dependencies (plus the Vulkan driver for your GPU, such as `nvidia-utils`,
`vulkan-radeon`, or `vulkan-intel`) and run the installer:

```sh
sudo pacman -S --needed git base-devel rust cmake shaderc spirv-headers vulkan-headers vulkan-icd-loader libpulse libnotify wl-clipboard fuzzel
dev/install.sh
```

### Without a GPU (CPU only)

```sh
sudo pacman -S --needed git base-devel rust cmake libpulse libnotify wl-clipboard fuzzel
dev/install.sh --cpu
```

Then tell ztt not to probe Vulkan by creating `~/.config/ztt/config.toml` with:

```toml
device = "cpu"
```

### What the installer does

`dev/install.sh` compiles `ztt`, installs the binary to `~/.local/bin/ztt`, places the
systemd unit at `~/.config/systemd/user/ztt.service`, reloads systemd, and restarts the
service if it is already running. It does not touch your configuration files. Make sure
`~/.local/bin` is in `PATH`, including in the environment used by your hotkey daemon.

### Download a speech model

```sh
ztt model get parakeet-unified-en-0.6b
```

This downloads 731 MB from Hugging Face into `~/.local/share/ztt/models/` and verifies its
SHA-256 checksum. If `ztt.service` is already running without a model, run `ztt reload` to
load it.

### Setting it up

1. **Start ztt with your compositor.** The service needs `WAYLAND_DISPLAY` in systemd's
   user environment before it starts. In your compositor's startup script—for river,
   `~/.config/river/init`—export `WAYLAND_DISPLAY` and start the unit:

   ```sh
   systemctl --user import-environment WAYLAND_DISPLAY
   systemctl --user restart ztt.service
   ```

   Run the same two lines in a terminal now, or log in again.

2. **Bind hotkeys.** ztt does not grab keys itself. The first examples are for the `sxhkdrc` that
   zbspwm reads; other compositors can bind the same commands to key press and release.

   Hold to talk, or tap twice quickly to record hands-free and tap once more to stop:

   ```sh
   super + d
   	ztt start
   super + @d
   	ztt stop
   ```

   Alternatively, use a single key to toggle recording on and off (bound on release so key
   repeat does not fire it):

   ```sh
   super + @d
   	ztt toggle
   ```

   In Sway or Hyprland, holding to talk should look like this. Nobody has tried it yet:

   ```
   # Sway
   bindsym --no-repeat $mod+d exec ztt start
   bindsym --release $mod+d exec ztt stop

   # Hyprland
   bind = SUPER, D, exec, ztt start
   bindr = SUPER, D, exec, ztt stop
   ```

   You can also bind `ztt cancel` to abort recording, transcription, or typing, and
   `ztt pick` to re-type (Enter) or copy (`Alt+1`) an earlier dictation:

   ```sh
   super + v
   	ztt pick
   ```

3. **Cancel dictation before the screen locks.** Wayland virtual keyboards can type into
   lock screens, so cancel any active recording or pending typing before launching your
   locker. For `hypridle.conf` (and anywhere else you invoke your locker):

   ```ini
   lock_cmd = timeout 1 ztt cancel; pidof hyprlock || hyprlock
   ```

   `timeout 1` guarantees the screen still locks even if ztt is unresponsive.

### Updating

```sh
git pull
dev/install.sh
```

Pass `--cpu` again if you installed the CPU-only build. Re-running the installer restarts
the running daemon, which clears any in-memory history.

### Uninstalling

Stop the service, remove the installed files, and drop any lines you added to your
compositor startup file, hotkey configuration, and screen locker:

```sh
systemctl --user stop ztt.service
rm ~/.local/bin/ztt ~/.config/systemd/user/ztt.service
systemctl --user daemon-reload
```

To remove downloaded models, configuration, and the GPU shader cache as well:

```sh
rm -r ~/.local/share/ztt ~/.config/ztt ~/.cache/ztt
```

## Using it

### Your first dictation

Hold your dictation key. Wait a moment for the dim dots at the bottom of the screen to turn
into bright bars, speak, and let go. Your words will be typed into the focused window a
fraction of a second later.

A single quick tap (under 300 ms) is ignored as an accident; tapping twice within 300 ms
starts hands-free recording until you tap again. Recordings stop automatically after two
minutes by default (configurable up to ten via `max_seconds`) and are saved to history
rather than typed, so an unattended recording cannot type into a lock screen.

### Everyday commands

- `ztt status` prints the daemon's current state, loaded model, device, and any problem as
  JSON.
- `ztt history`, `ztt pick`, `ztt type`, `ztt copy`, and `ztt clear` let you inspect,
  re-type, copy, or wipe in-memory dictations.
- `ztt model list`, `ztt model get NAME`, and `ztt model use NAME` manage speech models.

### Settings

Edit `~/.config/ztt/config.toml` to tune `vocabulary`, `[replacements]`, `[look]`,
`live_text`, `orb`, and other options, then run `ztt reload`. Note that live captions are
visible to anyone watching a shared screen; set `live_text = false` to hide them.

See [docs/usage.md](docs/usage.md) for the complete command reference, every configuration
setting, model details, appearance options, and troubleshooting.

## Documentation

- [Usage and configuration](docs/usage.md)
- [Scope and known limits](docs/scope.md)
- [Architecture](docs/architecture.md)
- [Code layout](docs/code-layout.md)
- [Security design](docs/security.md)

## Contributing

Bug reports and pull requests are welcome—see [CONTRIBUTING.md](CONTRIBUTING.md). To report
a security vulnerability privately, see [SECURITY.md](SECURITY.md).

## Licence

Licensed under the BSD-2-Clause licence, see [LICENSE](LICENSE). The program includes a spoken
sentence from the [LibriSpeech corpus](https://www.openslr.org/12), which is licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). [NOTICE](NOTICE) has the full
attribution, and that of the libraries.

[#15]: https://github.com/scottzach1/ztt/issues/15
[#16]: https://github.com/scottzach1/ztt/issues/16
