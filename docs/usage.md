# Usage and configuration

This guide covers every `ztt` command, configuration option, model setting, appearance
control, and troubleshooting step. For installation and initial compositor setup, see the
[README](../README.md#setting-it-up).

## Commands

| Command | What it does |
|---|---|
| `ztt start` | Start recording (paired with `ztt stop` for hold-to-talk or double-tap) |
| `ztt stop` | Finish recording, transcribe, and type into the focused window |
| `ztt toggle` | Start recording if idle, or stop if already recording |
| `ztt cancel` | Abort any active recording, queued dictation, transcription, or typing |
| `ztt finish` | Stop like `ztt stop`, but only save the text to the history. For before the screen locks |
| `ztt status [--follow]` | Print daemon state as JSON once, or stream updates with `--follow` |
| `ztt pick` | Open recent dictations in the configured menu (Enter types, `Alt+1` copies) |
| `ztt history` | Print remembered dictations with their numbers, newest first |
| `ztt type [NUMBER]` | Type entry `NUMBER` again, or the newest entry if omitted |
| `ztt copy [NUMBER]` | Copy entry `NUMBER` (or the newest) to the clipboard as sensitive text |
| `ztt clear` | Forget all entries in memory |
| `ztt model list` | List built-in and local GGUF models, marking the configured one with `*` |
| `ztt model get NAME` | Download a built-in model and verify its SHA-256 checksum |
| `ztt model use NAME` | Load `NAME` and update `model` in `config.toml` if it succeeds |
| `ztt reload` | Re-read `config.toml`, update appearance, and reload the model if `model` or `device` changed |
| `ztt daemon` | Run the background daemon (normally launched by `ztt.service`) |
| `ztt help`, `-h`, `--help` | Print command usage |
| `ztt --version` | Print the `ztt` version |

### `ztt status` output

`ztt status` outputs a single JSON object (or one per line when `--follow` is passed):

```json
{"state":"idle","model":"parakeet-unified-en-0.6b","device":"NVIDIA GeForce RTX 3080","vocabulary":true,"problem":null}
```

- `state`: one of `opening` (waiting for the first audio samples), `listening` (recording
  audio), `working` (transcribing or typing), `loading` (loading or warming up a model),
  `no-model` (no model loaded), or `idle`.
- `model`: name of the loaded model, or the configured model if none is loaded.
- `device`: name of the GPU or CPU in use, or `null` when no model is loaded.
- `vocabulary`: `true` if the loaded model uses the `vocabulary` hint list.
- `problem`: explanation if no model could be loaded or if `device = "gpu"` fell back to
  the CPU; otherwise `null`.

### Exit codes

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Command or daemon failure (including config errors found by `ztt reload` or `ztt model`) |
| `2` | Invalid command-line arguments, or an invalid `config.toml` when starting the daemon or `ztt pick` (also prevents systemd restart loops) |
| `3` | Menu dismissed without choosing an entry in `ztt pick` |

## Configuration

Settings live in `~/.config/ztt/config.toml` (or `$XDG_CONFIG_HOME/ztt/config.toml`). The
file is optional, every key is optional, and unknown keys or invalid values are rejected.
Run `ztt reload` after editing it to apply changes without restarting the service.

The example below shows the default values alongside sample `vocabulary` and
`[replacements]` entries:

```toml
model = "parakeet-unified-en-0.6b"  # or another one from `ztt model list`
device = "gpu"          # falls back to the CPU, or "cpu" to leave the GPU alone
microphone = ""         # the name of a PulseAudio source, or the default one
max_seconds = 120       # a recording ends by itself, at most 600
volume_while_recording = 100  # of all other sound, in percent. 60 turns it down
trailing_space = true   # so that the next dictation does not stick to this one
orb = true              # shows at the bottom of the screen that the microphone is open
live_text = true        # and what it hears so far, if the model is on the GPU
history = 50            # at most 500, or 0 for none
menu = ["fuzzel", "--dmenu", "--prompt", "ztt "]  # or rofi

# Names and jargon that the model should expect. Not every model can.
vocabulary = ["Wayland", "Supabase"]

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

### Option reference

| Key | Default | Notes |
|---|---|---|
| `model` | `"parakeet-unified-en-0.6b"` | Model name without `.gguf`. ASCII letters, digits, `.`, `_`, `-` only; cannot start with `.`; max 100 characters. |
| `device` | `"gpu"` | `"gpu"` tries Vulkan and falls back to CPU if unavailable; `"cpu"` avoids touching the GPU. |
| `microphone` | `""` | PulseAudio/PipeWire source name passed to `parec --device=...`. Empty uses the system default. |
| `max_seconds` | `120` | Automatic recording cut-off (`1`–`600`). A recording that hits this limit is saved to history and not typed. |
| `volume_while_recording` | `100` | How loud everything else stays while the microphone is open, in percent of its volume (`0`–`100`). `100` leaves it alone. |
| `trailing_space` | `true` | Appends a space when typing so consecutive dictations do not run together. History stores text without the trailing space. |
| `orb` | `true` | Show the floating status pill at the bottom of the focused monitor. |
| `live_text` | `true` | Show live preview words above the pill while speaking (GPU only; requires `orb = true`). |
| `history` | `50` | Number of dictations kept in memory (`0`–`500`). `0` disables history. |
| `menu` | `["fuzzel", "--dmenu", "--prompt", "ztt "]` | Program and arguments for `ztt pick`. Receives one numbered entry per line on stdin and prints the chosen line on stdout. |
| `vocabulary` | `[]` | List of words or names passed to models that support vocabulary hints. No empty entries or control characters. |
| `[replacements]` | `{}` | Map of `"heard text" = "replacement"`. Keys cannot be empty; keys and values cannot contain control characters. |
| `[look].theme` | `"auto"` | `"auto"` follows the desktop portal (and its accent colour); `"light"` or `"dark"` forces a theme without querying the portal. |
| `[look].font` | `"sans-serif"` | Any font family or pattern understood by `fc-match`. |
| `[look].light` / `[look].dark` | Built-in defaults | Optional `{ background, text, accent }` hex colours (`"#rrggbb"`). Unset fields keep their defaults. |

`ztt reload` refuses to run while a dictation is recording, being processed, or while a
model is loading. If `model` or `device` changed, the daemon swaps models and only replies
once loading finishes.

### Turning down other sound

With `volume_while_recording = 60`, music, videos and calls play at 60 % of their volume while
the microphone is open, and then come back. This needs `pactl`, which comes with `parec`.

The percentages are those of PulseAudio, where a small step makes a big difference: 70 is about
9 dB quieter, 60 is 13 dB, 50 is 18 dB, and 30 is 31 dB, which can sound like silence.

ztt changes the volume of the default output, such as your speakers, so a volume display shows it
too. If you change the volume during a recording, yours stays. If ztt crashes or is stopped in the
middle of one, the volume stays down until ztt starts again. If your headphones are unplugged in
the middle of one, they get their volume back with the next recording.

## Models

`ztt model list` shows the built-in catalogue alongside any `.gguf` files you placed in
`~/.local/share/ztt/models/` (or `$XDG_DATA_HOME/ztt/models/`).

| Name | Languages | Download size | Licence | Notes |
|---|---|---|---|---|
| `parakeet-unified-en-0.6b` | English | 731 MB | NVIDIA Open Model License | Default. Most accurate on English; supports `vocabulary`. |
| `parakeet-ultra` | 25 languages | 740 MB | CC BY 4.0 | Multilingual; supports `vocabulary`. |
| `cohere-transcribe-2.0-nano` | 14 languages | 528 MB | Apache 2.0 | Multilingual; does not use `vocabulary`. |
| `whisper-large-v3-turbo` | 99 languages | 886 MB | MIT | Broad language support; supports `vocabulary`; can hallucinate phrases such as "Thank you." during silence. |

To download and activate another model:

```sh
ztt model get parakeet-ultra
ztt model use parakeet-ultra
```

Downloads run in the `ztt model get` command (never inside the network-isolated daemon),
use HTTPS only, enforce the expected file size, and check the SHA-256 digest against a
pinned Hugging Face revision before moving the file into place. `ztt model use` loads the
model first and only updates `config.toml` if loading succeeds.

You can also use your own GGUF model compatible with `transcribe.cpp`: place `my-model.gguf`
in `~/.local/share/ztt/models/` and run `ztt model use my-model`.

On the GPU, the default model uses roughly 1.3 GB of VRAM. If games or other GPU workloads
need that memory, set `device = "cpu"` and run `ztt reload`, or stop `ztt.service`.

## Vocabulary and replacements

`ztt` offers two complementary ways to improve accuracy for names, commands, and jargon:

1. **`vocabulary`** passes terms directly to the recognition engine so it prefers them when
   the audio is close. Parakeet and Whisper support this; Cohere does not (check
   `ztt status` to see whether the active model uses it).
2. **`[replacements]`** rewrites the transcript afterwards and works with every model.

Before typing or saving to history, every transcript is cleaned in this order:

1. Line breaks, tabs, and runs of whitespace collapse into single spaces; leading and
   trailing spaces and other control characters are removed.
2. `[replacements]` are applied. Matching is case-insensitive and respects word/symbol
   boundaries (no letter, digit, or `_` immediately before or after), so a rule for `%`
   does not touch `50%`, and `"bar"` does not alter `foo_bar`. Longer keys win over
   shorter ones, each matched span is replaced once (rules do not chain), and adjacent
   punctuation is preserved.
3. Typographic quotes, dashes, and ellipses (`“ ” ‘ ’ – — …`) are normalised to plain ASCII
   (`"`, `'`, `-`, `...`).

## History and picking

Each completed dictation gets a sequential number starting from `1` for the current daemon
session. Numbers stay fixed for the lifetime of an entry, so adding a new dictation while
the menu is open does not shift the entry you pick.

- `ztt pick` feeds the history to your configured `menu` program. Press **Enter** to type
  the chosen entry into the focused window, or **Alt+1** (exit code `10` in `fuzzel` and
  `rofi`) to copy it to the clipboard instead.
- `ztt copy [NUMBER]` runs `wl-copy --sensitive`, which asks clipboard managers such as
  `cliphist` not to persist the text. Keep in mind that `wl-copy` stays alive outside the
  hardened service until something else is copied, and clipboard managers are not forced to
  honour the sensitive hint.
- Avoid binding `ztt history` directly to a hotkey: hotkey daemons often capture stdout in
  a log file on disk. Use `ztt pick` for hotkeys instead.

History is kept in RAM only and disappears on logout, reboot, or daemon restart.

## Appearance

When `orb = true`, ztt displays a small pill at the bottom of the active monitor without
taking keyboard focus or pointer input:

- **Dim dots:** opening the microphone (no audio received yet).
- **Bright moving bars:** listening to your voice (bars gently breathe in silence).
- **Sweeping light over dots:** transcribing or typing.
- **Hidden:** idle.

When `live_text = true` and the model runs on the GPU, a single scrolling line above the
pill updates roughly twice a second with the last 15 seconds of speech. Because the final
pass transcribes the whole recording, the final typed words can differ slightly from the
preview.

> [!NOTE]
> Live preview captions are visible to anyone looking at your screen, including during
> screen sharing. Set `live_text = false` to disable captions while keeping the pill, or
> `orb = false` to hide both.

### Customising colours and font

With `theme = "auto"`, ztt queries the desktop portal via `busctl` each time the pill opens
to pick light or dark mode and your desktop's accent colour (if no portal replies within two
seconds, it keeps the last answer, or dark if there was none). If you set `theme = "light"` or
`theme = "dark"`, ztt skips querying the portal and uses either your `[look]` overrides or the
built-in palette.

Any colour set in `[look].light` or `[look].dark` must be a six-digit `#rrggbb` hex value.
To make sure the open-microphone indicator stays clearly visible, `ztt` rejects
configurations where `text` or `accent` has a WCAG contrast ratio below `2.0` against
`background`.

`font` accepts any fontconfig name that `fc-match` resolves (default `"sans-serif"`).

## Troubleshooting

Start with these two commands whenever something behaves unexpectedly:

```sh
ztt status
journalctl --user -u ztt.service --no-pager -n 50
```

Daemon logs never include dictated text, though you should still read them before sharing
in a bug report.

### Common issues

- **"the daemon is not running"** — Start it with `systemctl --user restart ztt.service`
  after ensuring `WAYLAND_DISPLAY` is imported (`systemctl --user import-environment
  WAYLAND_DISPLAY`). Check `journalctl --user -u ztt.service` if it exited immediately.
- **Hotkeys do nothing** — Run the same command in a terminal to see what is wrong. If you
  built ztt with `dev/install.sh`, make sure `~/.local/bin` is on `PATH` in your hotkey
  daemon's environment.
- **`state` is `"no-model"`** — Download the configured model with `ztt model get
  parakeet-unified-en-0.6b` (or whichever model you configured) and run `ztt reload`.
- **Running on CPU despite `device = "gpu"`** — Check the `problem` field in `ztt status`.
  Common causes are a missing Vulkan driver, building with `dev/install.sh --cpu`, or
  the GPU being out of memory.
- **"No microphone was found."** — Plug one in, and check that `pactl get-default-source` prints
  it. If that name ends in `.monitor`, it is what your speakers play, which ztt does not record
  unless you put the name into `microphone` in `config.toml`.
- **"The microphone in the config was not found."** — Plug it in, or change `microphone` in
  `config.toml` and run `ztt reload`.
- **"The sound server cannot be reached."** — Check that PulseAudio or `pipewire-pulse` runs, for
  example with `pactl info`.
- **Wrong microphone or "The microphone gives no sound."** — List PulseAudio/PipeWire
  sources with `pactl list short sources`, copy the desired source name into `microphone`
  in `config.toml`, and run `ztt reload`.
- **Warning about a version mismatch** — You updated the `ztt` binary while an older daemon
  was running. Restart it with `systemctl --user restart ztt.service`.
- **Daemon refuses to start because of `$TRANSCRIBE_…` or `$WAYLAND_DEBUG`** — ztt blocks
  startup when those debugging variables are present because the underlying libraries would
  log spoken audio or typed keys to disk. Unset them in the service environment.
- **Text not typed, notification says characters cannot be typed yet** — Typing currently
  supports printable ASCII only ([#15]). Run `ztt copy` or `ztt pick` (`Alt+1`) to copy the
  transcript from history instead.

[#15]: https://github.com/scottzach1/ztt/issues/15
