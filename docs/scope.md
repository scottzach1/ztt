# Scope

## Goal

Press a hotkey, speak, and have the words typed straight into the focused Wayland window
using a speech model that runs entirely on your own machine—like Blurt on macOS, but local
and built for Wayland. Success means being able to dictate throughout an ordinary work week
without falling back to the keyboard because ztt gets in the way.

## Principles

1. **Nothing leaves the machine.** The process that hears you has no network access.
2. **Low latency.** Text should appear moments after you finish speaking, so the model
   stays loaded in a background service.
3. **Typing only, never actions.** ztt cannot emit Enter or non-printing keys, so a
   misheard phrase can never send a message or execute a command.
4. **Never lose what was said.** If text cannot be typed—because it hit a time limit,
   contains unsupported characters, or the model cut off early—it stays in memory so you
   can still copy or re-type it.
5. **Compose with existing tools.** Hotkeys, menus, and status bars belong to dedicated
   programs rather than being re-implemented inside ztt.

For the full list of commands and configuration options, see [docs/usage.md](usage.md).

## In scope

### Implemented

- **Dictation:** hold-to-talk, double-tap hands-free recording, and toggle mode, with
  local transcription and virtual-keyboard typing.
- **Hardened service:** always-warm systemd user daemon locked down with no network and a
  read-only home directory, started from the compositor.
- **Dictionary:** model-level `vocabulary` hints plus post-processing `[replacements]` and
  punctuation normalisation that work across every model.
- **History:** in-memory history (50 entries by default) that can be re-typed or copied
  through a dmenu-style menu (`ztt pick`) or CLI commands.
- **Exchangeable models:** list, download (with pinned revisions and SHA-256 verification),
  and switch between Parakeet, Cohere, Whisper, or local GGUF models.
- **Status pill (orb):** floating layer-shell indicator showing when the microphone is
  open, with GPU live preview captions and desktop theme/font matching.

### Planned

- **Waybar status integration** ([#14])
- **Typing characters beyond ASCII** ([#15])
- **Full-project security review** ([#16])
- **A week of daily real-world use and tuning** ([#17])

## Out of scope

| Out of scope | Reason or alternative |
|---|---|
| Built-in hotkey grabbing | Use your compositor's keybindings, or any program that runs commands on key press and release |
| LLM cleanup or rewriting | Not planned for now; Parakeet already drops most filler words |
| Streaming typing into windows while speaking | Not planned for now; corrections mid-sentence are disruptive in real apps |
| Voice commands, meeting transcription, or text-to-speech | Different problem space |
| Storing recordings or history on disk | Excluded deliberately for privacy |
| System tray icon or graphical settings window | Configure via `config.toml`; status bar integration via Waybar ([#14]) |
| Cloud or network-based speech recognition | Excluded deliberately |
| GNOME and KDE | Neither exposes virtual-keyboard typing in a way ztt can use |
| X11 | Use a tool that supports X11, such as Voxtype |

## Known limits

- **Focus and turnaround delay.** Text is typed into whichever window holds focus when
  transcription completes—roughly 0.4 s after you release the key (0.15 s trailing audio
  tail, ~0.1 s GPU transcription, 0.15 s keymap settle pause).
- **Microphone spin-up.** Some microphones take a moment to deliver samples (a Logitech
  C920 took 0.2–0.3 s); anything spoken before audio arrives is lost. ztt deliberately
  opens the microphone only during dictation instead of leaving it hot.
- **No history across restarts.** Logging out, rebooting, or restarting `ztt.service`
  clears all remembered dictations.
- **One queued dictation during startup.** While the model loads (up to ~7 s on a cold
  shader cache), you can record one dictation; ztt transcribes and types it once the model
  is ready.
- **Hibernation.** Suspending to disk writes all RAM—including in-memory history—to swap
  or the hibernation image.
- **VRAM usage.** The default model occupies roughly 1.3 GB of GPU memory while loaded.
- **Clipboard sensitivity.** `ztt copy` marks clipboard contents with `--sensitive`, but a
  clipboard manager is free to ignore that hint, and `wl-copy` stays alive outside the
  hardened service until something else is copied.

## Decisions

1. **Commands only, no hotkey daemon.** Keeping `ztt` as plain subcommands (`start`, `stop`,
   `toggle`, `cancel`, `pick`) lets every compositor or hotkey runner bind it however the
   user prefers.
2. **In-memory history only.** Keeping recent dictations solely in daemon RAM (default 50,
   maximum 500) avoids leaking spoken text to disk while still protecting against lost
   dictations.
3. **Always-warm daemon.** A cold GPU run takes 6–7 seconds, whereas a warm model
   transcribes in under 0.1 seconds. Keeping a background daemon makes dictation feel
   immediate.
4. **Exchangeable models without code changes.** Pinning a small built-in catalogue and
   accepting local GGUF files lets users pick accuracy, speed, or language coverage without
   rebuilding.
5. **English default, multilingual optional.** `parakeet-unified-en-0.6b` is English-only and
   gave the lowest error rate in testing; other catalogue models cover up to 99 languages.
6. **Time-limited recordings are never typed.** If a recording hits `max_seconds`, the user
   probably forgot it was running or locked the screen, so typing it could land in a
   password field. ztt saves it to history and notifies instead.

[#14]: https://github.com/scottzach1/ztt/issues/14
[#15]: https://github.com/scottzach1/ztt/issues/15
[#16]: https://github.com/scottzach1/ztt/issues/16
[#17]: https://github.com/scottzach1/ztt/issues/17
