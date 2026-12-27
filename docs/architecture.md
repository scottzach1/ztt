# Architecture

**Status:** proposed in #1. Details may change as M1 tests the assumptions.

## Shape

```
 hotkey -> ztt start --socket--> daemon -> core: what happens next, dictionary, history
 menu   -> ztt pick  --socket-->   |
                                   +-> recorder  parec, 16 kHz mono, in memory
                                   +-> engine    transcribe.cpp, model kept loaded
                                   +-> typist    a virtual keyboard
                                   +-> orb       shows that the microphone is open
```

There is one program. The command that a hotkey starts sends a request to a background
process. That process has to stay, because loading a model takes seconds.

## Crates

| Crate | Contains | Must not contain |
|---|---|---|
| `core` | Config, messages, the states of a dictation, replacements, history, text to keys, the list of models, what the orb looks like | Wayland, sockets, files, processes, the clock |
| `ztt` | Everything below, in one program | Decisions that could be tested in `core` |

| Module of `ztt` | Does |
|---|---|
| `cli` | Arguments, exit codes, the menu, copying |
| `programs` | The only place that starts other programs |
| `daemon` | The main loop, and what follows from what |
| `socket` | Lock, listener, requests and replies |
| `recorder` | Runs `parec` and collects samples |
| `engine` | Loads a model and transcribes |
| `typist` | Presses keys |
| `orb`, `font` | Shows the state at the bottom of the screen, and what was said so far |
| `models` | Finds, downloads and checks model files |

## Rules

1. **`core` decides, the daemon acts.** Every event goes to `core` with the time, and
   comes back as a list of effects. So all of the timing can be tested without waiting.
2. **Never block the main loop.** It polls the socket, and recording, transcribing and
   typing each have a thread that wakes it up.
3. **The microphone is open only during a dictation.** Only the recorder has the process,
   and it kills and reaps it however the recording ends.
4. **Only printable characters are typed.** `core` has no way to express another key.
5. **Only `engine` knows transcribe.cpp,** and only `recorder` knows PulseAudio.

## A dictation

| Step | Where |
|---|---|
| `start`: run `parec` | Recorder |
| The first samples arrive, so `status` says `listening` | Recorder |
| `stop`: go on for 150 ms, for the end of the last word, then kill `parec` | Recorder |
| Transcribe | Engine |
| Clean the text, add it to the history | Main loop |
| Type, unless `max_seconds` ended it | Typist |

**Two at a time.** One dictation can be recorded while the one before it is finished.
A `start` when one is finished and another waits for that fails with a notification.
The engine and the typist get one piece of work at a time, so time limits do not count
the wait for something else but a [preview](#the-orb), and cancelling one cannot hit another.

**Commands that overtake each other.** Every command is its own process behind a shell, so
the time at which it reaches the daemon says little about the order of the keys. zbspwm
also starts the command of a held hotkey again after 0.4 seconds, and then 40 times a
second. So `start`:

| When | Does |
|---|---|
| Less than 300 ms after the `stop` of a tap | The recording goes on. If this is a tap too, until the next press |
| While recording after two taps, once the key was let go | Ends the recording, as `stop` does otherwise |
| Otherwise while recording, or in the 150 ms after `stop` | Nothing |
| Less than 300 ms after a `stop` | Nothing. It is a tap whose `stop` came first, or a late repeat |
| Less than 500 ms after a `cancel`, a `start` that failed, or a recording that ended without `stop` | Nothing. The key is still held, so each `start` makes this last 500 ms longer |
| Otherwise | Records |

**Two taps.** A `stop` less than 300 ms after its `start` is a tap, and does not end the
recording yet. If a second tap follows within 300 ms, the recording goes on without the key,
until it is pressed again. If the second press is longer than a tap, it is held to talk, and
letting go ends the recording. The microphone is open all the time, so nothing is lost. If none
follows, the tap was an accident and what was heard is thrown away.

A `stop` is no tap if the key was pressed before the recording started. That happens when it
is pressed again less than 300 ms after a `stop`: the first `start` does nothing, and one that
comes from holding it begins the recording. Nor is it one after `toggle`.

`stop` counts for the table even if nothing was being recorded. `toggle` does nothing less than
300 ms after another `toggle`, in case it is bound to a held key. Doing nothing counts as
success.

**`cancel`** drops the recording, what waits, and what is being transcribed, and stops
typing before the next key. What is already in the history stays. The engine and the typist
still count as busy until they answer, so a late answer cannot be taken for that of
the next one.

**Accidents.** If less than 0.2 seconds of sound arrived before `stop`, it is thrown away.
So is an empty transcript, which the default model gives for silence.

**Ends without `stop`.** At `max_seconds`, or if `parec` ends by itself, what was
recorded is transcribed but only goes to the history, and a notification says so.
If nothing arrives for three seconds, the recording fails.

**What `status` says**, the first that is true: `opening` (the microphone does
not hear anything yet), `listening`, `working`, `loading`, `no-model`, `idle`.

## Recording

`parec` from libpulse writes raw samples to a pipe. It works with PulseAudio, which runs
here, and with PipeWire. A process rather than the library, because it can always be
killed, even when a microphone hangs, and needs no `unsafe`.

The recorder polls that pipe and another from the main loop, and gives up when the
main loop is gone. If the whole daemon is killed, `parec` ends at its next write to the pipe,
and if the microphone hangs, systemd ends it.
Reads can end inside a sample, so up to three bytes wait for the next one.

```
parec --raw --format=float32le --rate=16000 --channels=1 --latency-msec=20 --client-name=ztt [--device=NAME]
```

PulseAudio converts from the 32 kHz stereo of the C920. Two minutes take 7.7 MB.

## Transcribing

transcribe.cpp runs 16 families of models from one file each, on the GPU through Vulkan
or on the CPU. Its official Rust crate `transcribe-cpp` builds it from source, which
needs CMake, `glslc` and the SPIR-V headers. ONNX Runtime was the alternative. It needs
code for each family, and CUDA for the GPU.

- **Warm up:** the first run on the GPU takes 7 seconds, as it prepares shaders. The
  daemon does this with a sentence of speech before it says that it is ready. Silence is not
  enough, because then nothing is written. Longer recordings need other shaders, which
  took 3 to 5 seconds more. The driver keeps all of them in a folder of 1 MB that has nothing
  of what was said, and then a start takes 0.4 seconds and never needs more. One dictation
  can already be recorded meanwhile, and waits. If there is no model in the end, the
  recording stops and is lost, and a notification says so.
- **No model:** the daemon runs without one, so that `ztt model` can be used. `start` then
  fails and says what to run.
- **No GPU:** `device = "gpu"` asks for Vulkan and not for "the best", because that would
  hide the reason. If it fails, the CPU takes over, and `status` says so. It is about five
  times slower, which is still quick.
- **Time limit:** a transcription is cancelled after 30 seconds and the length of the
  recording, with a token of its own. If that has no effect in another ten, the process ends
  and systemd starts a new one. Parakeet cannot be cancelled in the middle. On the CPU it
  took 6 seconds for 105 seconds of speech, and `ztt cancel` then waits for that in the
  background. The text is thrown away. Loading a model has five minutes.
- **Incomplete:** if the model gives up before the end, or repeats itself, what it wrote goes
  to the history and is not typed.
- **Logs:** the crate's own are off, because journald keeps them on disk.

### Models

| Name | Languages | Size | Errors, clean | Errors, far microphone |
|---|---|---|---|---|
| `parakeet-unified-en-0.6b` | English | 731 MB | 2.3 % | 5.0 % |
| `parakeet-ultra` | 25 | 740 MB | 4.3 % | 6.2 % |
| `cohere-transcribe-2.0-nano` | 14 | 528 MB | 4.0 % | 6.5 % |

`whisper-large-v3-turbo` is there too, for 99 languages and 886 MB. Its errors were not
measured, and it writes "Thank you." after three seconds of silence. The list is part of
the program, with an address, size, SHA-256 and licence for each. Each address names a
revision, so the file behind it cannot change. A GGUF file that the user puts in the folder
can be used by its name.

Files are in `~/.local/share/ztt/models/`, named after the model. A name is letters,
digits, `.`, `_` and `-`, and does not start with a dot, so it cannot lead elsewhere.

`ztt model get` runs `curl` in the command and not in the daemon, only with HTTPS and up to
the known size. It writes to a temporary file in the same folder, and renames that once the
checksum is right, so a file that is in use never changes. A lock allows one download at a
time.

`ztt model use`, and `reload` if the model or the device changed, go through these steps.
The command waits for the last, and is refused during a dictation or while another model
is loading:

1. Read only the header of the new file. If that fails, nothing else happens.
2. Drop the old model and load the new one. Both at once would need twice the memory, and
   the driver might then quietly use slow memory instead of failing.
3. If that fails, load the old one again.

Only when the new one works does `ztt model use` change the config: the `model` line above
the first `[table]`, or a new first line, by writing a new file and renaming it. It reads the
config again for this, in case the user changed it meanwhile.

## Typing

ztt connects to the compositor for each text, makes a `zwp_virtual_keyboard_v1`, and
gives it the ordinary US keymap. The compositor builds that from its own files, so ztt
only names it. `core` has a table from each printable ASCII character to a key and
shift, with the codes that a real keyboard sends.

**Why not wtype.** It makes up a keymap in which keys have arbitrary codes. Terminals
read the symbols and work. Chrome also looks at the codes: on Wayland it lost the first
letter, and on XWayland it typed digits and pressed Backspace and Tab.

**Waiting for the keymap.** Programs need a moment to take it over. Without a pause,
Chrome on XWayland lost the first five characters. ztt sends modifiers, which makes the
compositor pass on the keymap without a key press, waits 150 ms, and then types a key about
every millisecond, so 100 characters take 0.26 seconds.

**While super is held.** With `super + @d`, super is usually still down, and goes up during
the pause or while typing. The virtual keyboard has its own modifiers, so the text
arrives unchanged in each case and starts no hotkeys.

**Other letters.** Typographic quotes and dashes become plain ones. #15 adds letters such
as é to unused function keys, F13 and up, for each text. That worked in foot and Chrome.
Until then, a text with any other character is not typed at all, but kept in the
history with a notification.

To cancel, the daemon hangs up, which also works if the compositor does not answer. The
compositor then removes the keyboard, and with it a shift that was down. Typing has 10 seconds,
and 50 ms for each key.
The keymap goes through a memfd, not a file.

## The orb

A small pill at the bottom of the screen that has the focus. Dim dots mean that the
microphone does not hear anything yet, bright bars that move with the voice that it does,
and dots with a dim light that runs over them that the text is being written or typed. In
silence the bars breathe a little. Otherwise there is no window, and its thread sleeps. `orb
= false` turns it off.

It is a `zwlr_layer_surface_v1` above everything, with a connection of its own. It asks for
no keyboard and has no place to click, so the window below keeps the focus, which the typing
needs. The pixels are calculated in `core` 30 times a second and go through a memfd, without
a graphics library. That takes 1 to 2 % of a CPU core, or 7 % on a screen with twice the scale.

**What was said so far.** About twice a second, the engine transcribes the last 15 seconds again,
and the end of that floats above the pill, in one line whose start fades out. It has a
box of its own, as wide as the text, because it could not be read above other text without
one. It only happens on the GPU, where one takes 45 ms, and while the engine has nothing
else to do. What is typed at the end still comes from the whole recording, so it can differ.
Less than 15 seconds are filled up with silence, because the driver prepares shaders for
each new length. The daemon does that for 15 seconds when it loads the model. While somebody
speaks, all this takes about 30 % of a CPU core. `live_text = false` turns it off. A preview
that does not end in 40 seconds ends ztt, as with a transcription.

`fc-match` finds the font from the config, by default the one that the user has chosen for
`sans-serif`, the first time that there is text. The text goes nowhere but into the pixels,
and is forgotten with the window. Letters that this font lacks become boxes. The line is 680
wide, so it needs a screen of that width.

**Colours.** Each time that the orb opens, `busctl` asks the desktop portal whether the desktop
is light or dark, and for its accent colour, which the bars and the edge get unless it is
too close to the background. Nothing waits for the answer: until it is there, and if there is
none after two seconds, the last one counts, or dark. With a `theme` in the config it asks
nothing, so there is no accent of the desktop either. The
config can set each colour, because many desktops have no accent, and the theme and the font.
ztt never starts the portal, but only asks one that runs. When such a question started it
once, the message bus of the session crashed, for a reason outside of ztt, and most programs
with it.

The recorder leaves the loudness of the last samples in a number that the orb reads. If the
compositor has no layer shell, as in GNOME, or something else fails, the log says so, and
everything else works without the orb until ztt restarts.

## Dictionary

`vocabulary` goes to the model, which then prefers those words where it hears something
similar. Parakeet and Whisper can do that, Cohere cannot.

The transcript is then cleaned in this order, which works with every model:

1. Line breaks, tabs and other white space become single spaces, none at the ends.
   Other control characters are dropped.
2. `replacements`. One matches where no letter, digit or `_` comes right before or after,
   so `%` does not match in `50%`. The longest one that matches a place wins, words are not
   replaced twice, and what follows keeps its punctuation. One that is empty or has a
   control character, such as a line break, is an error in the config.
3. Typographic quotes and dashes become plain ones.

That is what the history keeps. The space of `trailing_space` is only added for typing.

## History

A list in the daemon's memory. Each entry gets the next number, counted from 1 since the
daemon started, and keeps it. So a number means the same entry even if another dictation is
added while the menu is open, and one that is gone is an error.

`ztt pick` gives the menu one line for each, with the number first, and reads only the number
of the line that comes back. Exit code 10, which rofi and fuzzel use for Alt+1, copies
instead of typing. After the menu has closed, the pause for the keymap also gives the
window time to get the focus back. `dev/headless.sh` checks that with fuzzel.

`ztt copy` runs `wl-copy --sensitive` with the text on its standard input, and its output
closed, because it stays in the background.

## Daemon

The socket and lock are `$WAYLAND_DISPLAY.sock` and `.lock` in `$XDG_RUNTIME_DIR/ztt/`, so
a nested session has its own. systemd makes that folder, because the rest of
`$XDG_RUNTIME_DIR` is read-only for the service. Without systemd the daemon does.

Requests and replies are one line of JSON. The main loop polls the listener and clients
without blocking, as zbspwm does. Clients have two seconds to send a request. At most 32
are connected, and apart from them 8 that follow the status. One of those that does not
read is dropped.

A command that finds no daemon fails and says how to start it, because a daemon that a
command starts would not be locked down.

When something fails after the command has ended, `notify-send` shows it. Notifications
never contain what was said.

Replies have the version of the daemon. If it is not the same, the command works but
says on standard error to restart the service.

**Start:** river has no systemd target to wait for, so its `init` starts the service, once it
has told systemd about `$WAYLAND_DISPLAY`:

```sh
systemctl --user restart ztt.service
```

**End:** the daemon keeps one idle connection to the compositor and exits without an error
when that closes, so logging out frees the GPU and forgets the history. The service has
`Restart=on-failure`, so it only comes back after a crash or a transcription that hung.
SIGTERM just ends it. Everything is in memory, systemd ends `parec` and removes the folder,
and without systemd the next daemon replaces a socket whose lock is free.

## Dependencies

| Crate | For |
|---|---|
| `transcribe-cpp` | Speech recognition |
| `wayland-client`, `wayland-protocols-misc`, `wayland-backend` | The virtual keyboard |
| `wayland-protocols-wlr`, `ab_glyph` | The orb and its text |
| `toml`, `serde`, `serde_json` | Config and messages |
| `rustix` | Polling, locks, memfd, the user's id |
| `sha2` | Checksums of models |

No async runtime and no HTTP library. Programs: `parec`, and if used, `curl`,
`wl-copy`, `notify-send`, `fc-match`, `busctl` and a menu.

## Testing

| Level | What | When |
|---|---|---|
| Unit | `core`: every order of events, config, replacements, keys, damaged messages | Every change |
| Headless | A real river, with a script in place of `parec` that plays known speech, a held hotkey, and Ghostty and Chrome that show what they get. It is `dev/headless.sh` | Changes to the daemon, engine or typing, by hand |
| Program | The real program and engine with a small model, and stand-ins for `parec`, `notify-send` and the compositor | Every change, also in CI |
| Fuzz | Config, messages, replacements | Once, in the review before daily use |
| Real session | A real voice and the C920, the GPU, the lock screen, suspend | Every milestone |

## Verified

Checked on 2026-12-27 on the Ryzen 5900X and RTX 3080, with river 0.5.2.

| Fact | How |
|---|---|
| 10 minutes of speech take 1.5 s on the GPU, and 5.2 GB of its memory with everything else that runs | ztt itself, with one sentence repeated |
| 10 seconds of speech take 0.07 s on the GPU and 0.33 s on the CPU | `transcribe-cpp` 0.6.0 for Python, Parakeet Unified, once warm |
| The error rates above | 73 clips of LibriSpeech. "Far" adds echo, noise and a low level by calculation, not a real room |
| Silence and noise give no text | Three seconds of each, all three models |
| A vocabulary fixes 5 of 9 long words that were missed | The same clips, with the missing word as the only term |
| The Rust crate builds with Vulkan in 98 s and gives the same text | A small program |
| ztt types all 95 characters into Ghostty, and into Chrome on Wayland and XWayland, while super is still held | `dev/headless.sh`, nine times under load |
| Typing works in foot and in Chrome on Wayland and XWayland, also é on F13 | A prototype in C, in a headless river. Chrome twice for each case, foot once |
| Super on another keyboard changes nothing, held or let go in the pause or while typing | The same, with a hotkey on one of the typed letters |
| Sending modifiers is enough for the keymap, without pressing shift | The same |
| The service can only make its socket in a `RuntimeDirectory` | `systemd-run --user` |
| The bars are bright while the microphone is open and gone afterwards | `dev/headless.sh`, and pictures at scale 1 and 2 |
| `parec` ends when nothing reads its pipe | It took 15 ms |
| The model runs on the GPU without network and with a read-only home | `systemd-run --user` with the settings in [security](security.md) |
| The C920 gives its first samples after 0.20 to 0.27 s, or 0.01 s if it was open a second before | Timed `parec` three times |

## Risks

| Risk | Response |
|---|---|
| The first word is cut off | `status` tells when the microphone is ready. #17 tries it with a real voice. If it is bad, add a sound |
| The model is worse with a real room and accent | Models can be exchanged. #17 |
| Windows other than those tested lose characters | `dev/headless.sh` tests Chrome and Ghostty, #17 the rest. The pause can be made longer |
| transcribe.cpp is young and changes quickly | Only `engine` uses it, at a fixed version |
| A damaged model file attacks the C++ code | Checksums, and a service that can do little |
| The build is slow in CI | Keep the build of the engine between runs |
| Games need the GPU's memory | `device = "cpu"`, or stop the service |
