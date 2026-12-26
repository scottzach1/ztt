# ztt

Dictation for Wayland that never leaves your machine. Press a hotkey, speak, and
the text is typed where your cursor is, as Blurt does on macOS.

Built for river with [zbspwm](https://github.com/scottzach1/zbspwm). It should work with
any compositor that has virtual keyboards, such as Sway, but that was not tried.

## Installing it

It needs PulseAudio or PipeWire, and to build for the GPU also Rust, CMake, `glslc` and the
headers of SPIR-V and Vulkan. On Arch:

```sh
sudo pacman -S --needed cmake shaderc spirv-headers vulkan-headers vulkan-icd-loader libpulse libnotify wl-clipboard fuzzel
dev/install.sh
```

The model goes to `~/.local/share/ztt/models/parakeet-unified-en-0.6b.gguf`. Until #13
downloads it, get it by hand from
[Hugging Face](https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf).

## Setting it up

1. **Start it with river.** In `~/.config/river/init`, below the line that tells systemd
   about `WAYLAND_DISPLAY`:

   ```sh
   systemctl --user restart ztt.service
   ```

2. **Choose hotkeys** in `sxhkdrc`. To hold a key while you talk:

   ```sh
   super + d
   	ztt start
   super + @d
   	ztt stop
   ```

   Or to tap it, once to start and once to stop:

   ```sh
   super + @d
   	ztt toggle
   ```

   `ztt cancel` stops everything, and can have one too.

   And to choose an earlier dictation, which Enter types and Alt+1 copies:

   ```sh
   super + v
   	ztt pick
   ```

3. **Stop it when the screen locks,** or what you just said could be typed into the
   password field. In `hypridle.conf`, and wherever else you start the locker:

   ```
   lock_cmd = timeout 1 ztt cancel; pidof hyprlock || hyprlock
   ```

   The `timeout` makes sure that the screen locks even if ztt hangs.

Now hold the key, wait a moment for the microphone, speak, and let go.

## Using it

- `ztt status` says what it is doing, and why if there is a problem.
- `ztt history` prints your last 50 dictations. They are only in memory, and gone after a
  reboot, a logout or a restart of ztt.
- `ztt type`, `ztt copy` and `ztt clear` work on them too.
- Names and jargon go into `vocabulary`, and what it still gets wrong into `replacements`.
- Settings go into `~/.config/ztt/config.toml`. They are listed in
  [docs/scope.md](docs/scope.md#config). `ztt reload` reads them again.
- ztt can only press keys that print something, so it never presses Enter.

## More

What it does and does not do is in [docs/scope.md](docs/scope.md), how it works in
[docs/architecture.md](docs/architecture.md), and what it protects in
[docs/security.md](docs/security.md).

## Licence

BSD-2-Clause. See [LICENSE](LICENSE).
