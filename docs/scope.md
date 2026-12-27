# Scope

**Status:** agreed in [#1]. The decisions behind it are at the end.

## Goal

Press a hotkey, speak, and have the text typed into the focused window, as Blurt does
on macOS, but with a model that runs on this machine. Built first for one user's daily
setup: river with zbspwm and an RTX 3080. Success means dictating for a normal work
week without going back to typing because ztt got in the way.

## Principles

1. **Nothing leaves the machine.** The part that hears you has no network.
2. **Quick.** The text is there a moment after you stop speaking, so the model is
   always loaded.
3. **Never do more than type.** ztt cannot press Enter, so it can neither send a
   message nor run a command.
4. **Never lose what was said.** Text that cannot be typed is in the history.
5. **Use what exists.** Hotkeys, menus and the bar belong to other programs.

## Commands

```
ztt start | stop           hold to talk, or tap twice to talk until the next tap
ztt toggle                 tap to start, tap to stop
ztt cancel                 stop everything: recording, transcribing and typing
ztt status [--follow]      what ztt is doing, as JSON
ztt pick                   choose an earlier dictation in a menu, to type or copy it
ztt history                print them with their numbers, newest first
ztt type [NUMBER]          type one again, or the newest
ztt copy [NUMBER]          copy one, or the newest
ztt clear                  forget them all
ztt model list | get NAME | use NAME
ztt reload                 read the config again, and load the model if it or the device changed
ztt daemon                 the background process, which systemd starts
```

Exit codes: 0 done, 1 failed, 2 wrong usage or config, 3 cancelled in the menu.

ztt has no hotkeys of its own. In `sxhkdrc`, for example:

```sh
# Hold to talk, or tap twice and then once more at the end
super + d
	ztt start
super + @d
	ztt stop

# Or tap, instead of both above. On release, because a held hotkey repeats
super + @d
	ztt toggle

super + v
	ztt pick
```

Whatever locks the screen should run `ztt cancel` first, see
[security](security.md#the-lock-screen). For hypridle:
`lock_cmd = timeout 1 ztt cancel; pidof hyprlock || hyprlock`.

## Config

`~/.config/ztt/config.toml`. Every setting is optional, and an unknown one is an error.

```toml
model = "parakeet-unified-en-0.6b"  # or another one from `ztt model list`
device = "gpu"          # falls back to the CPU, or "cpu" to leave the GPU alone
microphone = ""         # the name of a PulseAudio source, or the default one
max_seconds = 120       # a recording ends by itself, at most 600
trailing_space = true   # so that the next dictation does not stick to this one
orb = true              # shows at the bottom of the screen that the microphone is open
live_text = true        # and what it hears so far, if the model is on the GPU
history = 50            # at most 500, or 0 for none
menu = ["fuzzel", "--dmenu", "--prompt", "ztt "]  # or rofi

# Names and jargon that the model should expect. Not every model can.
vocabulary = ["vetaur", "zbspwm", "Supabase"]

# What it still gets wrong. Whole words or symbols on their own, in any case.
[replacements]
"vet our" = "vetaur"

# Colours and font of the orb.
[look]
theme = "auto"          # as the desktop, or "light" or "dark", without its accent colour
font = "sans-serif"     # any name that `fc-match` knows
# For each theme, what is not set stays as it is. This is Catppuccin with mauve.
# light = { background = "#eff1f5", text = "#4c4f69", accent = "#8839ef" }
# dark = { background = "#1e1e2e", text = "#cdd6f4", accent = "#cba6f7" }
```

## In scope

| Area | What | State |
|---|---|---|
| Dictating | Hold or tap, transcribe, type | Done |
| Service | Always loaded, locked down, started from river | Done |
| Dictionary | Vocabulary for the model, and replacements for any model | Done |
| History | The last 50, typed or copied from a menu | Done |
| Models | List, download and switch. Parakeet, Whisper, Cohere and others | Done |
| Orb | Shows that the microphone is open, and what it hears so far | Done |
| Status | For Waybar | [#14] |
| Letters | More than ASCII | [#15] |

## Out of scope

| Not doing | Instead |
|---|---|
| Hotkeys | `sxhkdrc`, or whatever starts commands |
| Cleaning up or rewriting with a language model | Not for now. Parakeet leaves out most fillers itself |
| Typing while you still speak | Not for now. It would have to be corrected in the window |
| Commands by voice, meetings, reading aloud | Not planned |
| Keeping recordings, or the history on disk | Not planned, on purpose |
| A tray icon, or a window other than the orb | The config file, and Waybar |
| Speech recognition over a network | Not planned, on purpose |
| GNOME and KDE | They do not let programs type this way |
| X11 | Voxtype |
| Packaging | Not for now |

## Known limits

- The text goes to whichever window has the focus when it is ready, which is about 0.4
  seconds after you stop: 0.15 for the end of the last word, 0.1 to transcribe, 0.15 for
  the window to be ready.
- A microphone needs a moment to open. The C920 took 0.2 to 0.3 seconds, and what is said
  in that time is lost. ztt does not keep it open, because then it would always listen.
- The history is gone after a reboot or logout, and also when the daemon restarts.
- While a model is loading, which takes up to 7 seconds, one dictation can be recorded. It
  is typed once the model is ready.
- Hibernating writes all memory to disk, the history too.
- On the GPU the default model takes about 1.3 GB of its memory.
- Copied text is marked as sensitive. A clipboard manager can ignore that. `wl-copy` keeps
  it, outside of the service, until something else is copied.

## Decisions

Agreed in [#1].

1. **Commands only.** Hotkeys are set in `sxhkdrc`, for holding and for tapping.
2. **The history is in memory only,** at most 50 by default, and never on disk.
3. **A daemon that is always warm,** because the first transcription after a start
   takes 6 to 7 seconds and later ones less than 0.1.
4. **Models are exchangeable** without changing code.
5. **English first.** The default model only knows English and is the most accurate of
   those tried. Others know more languages.
6. **A recording that reaches `max_seconds` is not typed.** Its end was probably missed,
   for example because the screen was locked, so typing could reach the lock screen.
7. **Audience:** personal for now, as for zbspwm.

[#1]: https://github.com/scottzach1/ztt/issues/1
[#14]: https://github.com/scottzach1/ztt/issues/14
[#15]: https://github.com/scottzach1/ztt/issues/15
