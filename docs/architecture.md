# Architecture

How ztt works, and why it works that way. [Code layout](code-layout.md) says which file does
what, and [security](security.md) what ztt protects you from.

## Shape

```
 hotkey -> ztt start --socket--> daemon -> core: what happens next, dictionary, history
 menu   -> ztt pick  --socket-->   |
                                   +-> recorder  parec, 16 kHz mono, in memory
                                   +-> engine    transcribe.cpp, model kept loaded
                                   +-> typist    a virtual keyboard
                                   +-> orb       shows that the microphone is open
```

There is one program. Your hotkey runs a short command, which sends a request to a daemon in
the background. The daemon keeps running, because loading a model takes seconds.

## Crates

| Crate | Contains | Must not contain |
|---|---|---|
| `core` | Config, messages, the states of a dictation, replacements, history, text to keys, the list of models, the look of the orb | Wayland, sockets, files, processes, the clock |
| `ztt` | Everything else, in one program | Decisions that could be tested in `core` |

## Rules

1. **`core` decides, the daemon acts.** Every event goes to `core` with the time, and comes
   back as a list of effects. All of the timing can be tested without waiting for it.
2. **The main loop never blocks.** It polls the socket. Recording, transcribing and typing
   each have a thread, which wakes the loop up.
3. **The microphone is open only during a dictation.** Only the recorder owns the recording
   process, and it kills and reaps it however the recording ends.
4. **Only printable characters are typed.** `core` cannot express any other key.
5. **Libraries stay in one place.** Only `engine` knows transcribe.cpp, and only `recorder`
   knows PulseAudio.

## A dictation

| Step | Where |
|---|---|
| `start`: run `parec` | Recorder |
| The first samples arrive, and `status` says `listening` | Recorder |
| `stop`: record for another 150 ms, to catch the end of the last word, then kill `parec` | Recorder |
| Transcribe | Engine |
| Clean the text and add it to the history | Main loop |
| Type it, unless `max_seconds` ended the recording | Typist |

**Two at a time.** You can record one dictation while the previous one is being finished. If
another is already waiting, `start` fails with a notification. The engine and the typist get
one piece of work at a time. A time limit therefore counts only the work itself, not the wait for
other work, except that of a [preview](#the-orb) that is still running. Cancelling one dictation
cannot hit another.

### Commands that overtake each other

Every command is its own process, started through a shell, so commands can arrive in a
different order than the keys were pressed. Some hotkey programs also repeat the command of a
held key: zbspwm starts it again after 0.4 seconds, and then 40 times a second. This is what
`start` does:

| When | What happens |
|---|---|
| Less than 300 ms after the `stop` of a tap | The recording goes on. If this is a tap too, it goes on until the next press |
| While recording after two taps, once the key was let go | The recording ends, as with `stop` |
| At any other time while recording, or in the 150 ms after `stop` | Nothing |
| Less than 300 ms after a `stop` | Nothing. Either a tap whose `stop` came first, or a late repeat |
| Less than 500 ms after a `cancel`, a failed `start`, or a recording that ended without `stop` | Nothing. The key is still held, so each `start` extends this by 500 ms |
| Otherwise | It records |

For this table, a `stop` counts even if nothing was being recorded. `toggle` does nothing less
than 300 ms after another `toggle`, in case it is bound to a key that repeats. Doing nothing
counts as success.

### Two taps

A `stop` less than 300 ms after its `start` is a tap, and does not end the recording yet.

- If a second tap follows within 300 ms, the recording goes on without the key until the next
  press.
- If the second press is longer than a tap, it is an ordinary hold, and letting go ends the
  recording.
- If nothing follows, the tap was an accident, and what was heard is thrown away.

The microphone stays open throughout, so no words are lost between the taps.

A `stop` does not count as a tap if the key was pressed before the recording started. That
happens when you press again less than 300 ms after a `stop`: the first `start` does nothing,
and a repeat from holding the key begins the recording. A `stop` after `toggle` is not a tap
either.

### Ending early

**`cancel`** drops the recording, whatever is waiting, and whatever is being transcribed, and
stops typing before the next key. Entries that are already in the history stay. The engine and
the typist count as busy until they answer, so a late answer cannot be mistaken for the next
one.

**`finish`** is for before the screen locks. It ends the recording like `stop`, but the text only
goes to the history, also if it was being transcribed already. If ztt was typing, it stops.

**Accidents.** A recording with less than 0.2 seconds of sound before `stop` is thrown away. So
is an empty transcript, which the default model returns for silence.

**Endings without `stop`.** If `max_seconds` runs out, or `parec` ends by itself, the recording
is transcribed but only goes to the history, and a notification says so. If no sound arrives for
three seconds, the recording fails.

**Sleep.** When the computer wakes up, ztt ends the recording and stops typing. What was said
goes to the history and is not typed, because the lock screen may be showing. ztt notices the
sleep by comparing two clocks, one of which stops during sleep. It does that at least once a
second during a dictation, and before each key.

**`status`** reports the first of these that is true: `opening` (the microphone gives no sound
yet), `listening`, `working`, `loading`, `no-model`, `idle`.

## Recording

`parec`, from libpulse, writes raw samples to a pipe. It works with both PulseAudio and
PipeWire. ztt runs it as a process instead of using the library because a process can always be
killed, even when a microphone hangs, and needs no `unsafe` code.

```
parec --raw --format=float32le --rate=16000 --channels=1 --latency-msec=20 --client-name=ztt --verbose [--device=NAME]
```

The recorder polls both pipes of `parec` and one from the main loop, and gives up when the main
loop is gone. If the whole daemon is killed, `parec` ends at its next write to the pipe. If the
microphone hangs as well, systemd ends it. A read can end inside a sample, so up to three bytes
are kept for the next read.

**Without a microphone,** PulseAudio gives ztt the monitor of an output instead, which hears what
the speakers play. It does the same with a running recording if the microphone is unplugged. With
`--verbose`, `parec` prints which device it got, and when that changes, so ztt ends the recording
before it takes any of that sound, or as soon as it hears of the change. The same messages tell a
missing microphone from a missing sound server. A monitor is fine if `microphone` in the config
names it. This was only tried with PulseAudio. If PipeWire gives nothing instead of a monitor, the
recording fails after three seconds without sound.

**Turning down other sound.** With `volume_while_recording`, a thread sets the volume of the
default sink with `pactl` when a recording starts, and back once `parec` is gone. It only puts it
back if it is still what the sink made of that, give or take 2 %, as otherwise the user has changed
it. Before it changes anything, it writes both volumes to `$WAYLAND_DISPLAY.volume` next to the
socket. The next daemon reads that after a crash or a SIGTERM, so systemd has to keep the folder.
ztt changes the output and not each program, so that sound that starts meanwhile is quiet too, and
there is only one volume to put back.

Two minutes of sound take 7.7 MB of memory, and ten minutes 38 MB.

## Transcribing

transcribe.cpp runs 16 families of models, each from a single file, on the GPU through Vulkan or
on the CPU. Its official Rust crate, `transcribe-cpp`, builds it from source, which needs CMake,
and for the GPU also `glslc` and the SPIR-V headers. The Arch package has the code for each kind
of processor, and that for the GPU, as libraries of their own in `/usr/lib/ztt`. ztt picks the
one that fits when it starts, and needs no Vulkan driver to run. The alternative was ONNX
Runtime, which needs separate code for each family, and CUDA for the GPU.

- **Warming up.** The first run on a GPU takes 7 seconds, because the driver prepares its
  shaders. The daemon gets this over with by transcribing a spoken sentence before it reports
  that it is ready. Silence is not enough, because the model then writes nothing. Longer
  recordings need other shaders, which took another 3 to 5 seconds. The driver caches all of
  them in a folder of 1 MB, which holds nothing of what you said. With that cache, a start takes
  0.4 seconds, and longer recordings no longer wait. This was only measured with the NVIDIA
  driver. You can already record one dictation while the model loads. If no model loads in the
  end, that recording is lost, and a notification says so.
- **No model.** The daemon runs without one, so that `ztt model` can be used. `start` fails and
  says what to run.
- **No GPU.** `device = "gpu"` asks for Vulkan and not for "the best available", which would
  hide why the GPU was not used. If Vulkan fails, the CPU takes over and `status` says so. The
  CPU is about five times slower, which is still quick.
- **Time limit.** A transcription is cancelled after the length of the recording plus 30
  seconds. If it still runs ten seconds later, the process ends and systemd starts a new one.
  Parakeet cannot be cancelled halfway. On the CPU it took 6 seconds for 105 seconds of speech,
  so after `ztt cancel` it finishes in the background and the text is thrown away. Loading a
  model may take five minutes, then the process ends too.
- **Incomplete text.** If the model gives up before the end, or repeats itself, the text goes to
  the history and is not typed.
- **Logs.** The logs of transcribe.cpp are off, because journald keeps logs on disk.

### Models

These are the error rates measured on clean speech, and on the same speech made to sound as if
the microphone were far away:

| Name | Languages | Size | Errors, clean | Errors, far microphone |
|---|---|---|---|---|
| `parakeet-unified-en-0.6b` | English | 731 MB | 2.3 % | 5.0 % |
| `parakeet-ultra` | 25 | 740 MB | 4.3 % | 6.2 % |
| `cohere-transcribe-2.0-nano` | 14 | 528 MB | 4.0 % | 6.5 % |

`whisper-large-v3-turbo` (99 languages, 886 MB) was not measured. It writes "Thank you." after
three seconds of silence.

The list is part of the program, with an address, size, SHA-256 and licence for each model. Each
address names a fixed revision, so the file behind it cannot change. You can also put your own
GGUF file in the folder and use it by its name.

Files are in `~/.local/share/ztt/models/`, named after the model. A name can only have letters,
digits, `.`, `_` and `-`, and cannot start with a dot, so it cannot lead to another folder.

**Downloading.** `ztt model get` runs `curl` itself, so the daemon needs no network. It only
uses HTTPS and stops at the known size. It writes to a temporary file in the same folder and
renames it once the checksum is right, so a file that is in use never changes. A lock allows one
download at a time.

**Switching.** `ztt model use` goes through these steps, and so does `ztt reload` if the model or
the device changed. It is refused during a dictation or while another model is loading. The
command waits until it is done:

1. Read only the header of the new file. If that fails, nothing else happens.
2. Drop the old model and load the new one. Having both loaded would take twice the memory, and
   the driver might then quietly use slow memory instead of failing.
3. If that fails, load the old one again.

`ztt model use` changes the config only once the new model works. It reads the file again first,
in case you edited it meanwhile, replaces the `model` line above the first `[table]` or adds one
at the top, and then swaps the file with a rename.

## Typing

For each text, ztt connects to the compositor, creates a `zwp_virtual_keyboard_v1` and gives it
the ordinary US keymap. The compositor builds that keymap from its own files, so ztt only has to
name it, and passes it on through a memfd instead of a file. `core` has a table from each
printable ASCII character to a key and shift, with the codes that a real keyboard sends.

**Why not wtype?** It makes up a keymap in which the keys have arbitrary codes. Terminals read
the symbols, so they work. Chrome also looks at the codes: on Wayland it lost the first letter,
and on XWayland it typed digits and pressed Backspace and Tab.

**Waiting for the keymap.** Programs need a moment to take over the new keymap. Without a pause,
Chrome on XWayland lost the first five characters. ztt sends modifiers, which makes the
compositor pass on the keymap without a key press, and waits 150 ms. It then types a key about
every millisecond, so 100 characters take 0.26 seconds.

**While Super is held.** With a hotkey such as `super + @d`, Super is usually still down when
ztt starts, and goes up during the pause or while it types. The virtual keyboard has modifiers
of its own, so the text arrives unchanged and triggers no hotkeys.

**Other letters.** Typographic quotes and dashes become plain ones. A text with any other
character beyond ASCII is not typed at all, but kept in the history with a notification. The
plan in [#15] is to make a keymap for each text, with letters such as é on unused function keys
from F13 up. That worked in foot and Chrome.

**Cancelling.** The daemon hangs up, which works even if the compositor does not answer. The
compositor then removes the keyboard, and releases Shift if it was down. Typing a text may take
10 seconds, plus 50 ms for each key.

## The orb

The orb is the small pill at the bottom of the focused screen. [Appearance](usage.md#appearance)
says what it shows. When there is nothing to show, it has no window and its thread sleeps.

It is a `zwlr_layer_surface_v1` above everything else, with a Wayland connection of its own. It
asks for no keyboard and accepts no clicks, so the window below keeps the focus, which typing
needs. `core` draws the pixels 30 times a second without a graphics library, and they reach the
compositor through a memfd. This takes 1 to 2 % of a CPU core, or 7 % on a screen with twice the
scale. The bars follow a single number, the loudness of the last samples, which the recorder
updates.

**Staying awake.** While the window is there, it asks the compositor with
`zwp_idle_inhibit_manager_v1` not to become idle. Otherwise the screen would lock in the middle of
a long dictation without the keyboard. Compositors without that protocol lock as
always, and so does hypridle with `ignore_wayland_inhibit`.

If the compositor has no layer shell, as in GNOME, or something else fails, the log says so.
Everything else then works without the orb until ztt restarts.

**Live text.** About twice a second, the engine transcribes the last 15 seconds again, and the
end of that appears above the pill, on one line that fades out at its start. It has a background
as wide as the text, because it could not be read on top of other text without one. What ztt
types in the end comes from the whole recording, so it can differ.

This only runs on the GPU, where one preview takes 45 ms, and only while the engine has nothing
else to do. A shorter recording is padded with silence to 15 seconds. The driver prepares
shaders for each new length, so every preview has this one, which the daemon warms up when it
loads the model. While you speak, it all takes about 30 % of a CPU core. If a preview hangs for
40 seconds, ztt ends and systemd starts it again.

`fc-match` finds the font the first time that there is text to show. Letters that the font lacks
become boxes. The text only goes into the pixels, and is forgotten when the window closes. The
line is 680 pixels wide at scale 1, so it needs a screen of at least that width.

**Colours.** Each time the orb opens, `busctl` asks the desktop portal whether the desktop is
light or dark, and for its accent colour. The bars and the edge use the accent unless it is too
close to the background. Nothing waits for the answer: until it arrives, or if there is none
after two seconds, ztt uses the last one, or dark. With `theme = "light"` or `"dark"` it does not
ask, and therefore has no accent from the desktop.

ztt only asks a portal that is already running, and never starts one. Starting it from a
question once crashed the session's message bus.

## Dictionary

`vocabulary` goes to the model, which then prefers those words where it hears something similar.
Parakeet and Whisper support this, Cohere does not. `[replacements]` change the text afterwards,
and work with every model. [Vocabulary and replacements](usage.md#vocabulary-and-replacements)
has the exact order and rules.

The history keeps the cleaned text. The space from `trailing_space` is only added when typing.

## History

The history is a list in the daemon's memory. Each entry gets the next number, counted from 1
since the daemon started, and keeps it. A number therefore means the same entry even if you
dictate again while the menu is open. Asking for an entry that is gone is an error.

`ztt pick` gives the menu one line per entry, starting with its number, and reads only the number
of the line that comes back. Exit code 10, which rofi and fuzzel use for Alt+1, copies instead of
typing. After the menu has closed, the pause for the keymap also gives your window time to get
the focus back. `dev/headless.sh` checks that with fuzzel.

`ztt copy` runs `wl-copy --sensitive` with the text on standard input. It closes the output of
`wl-copy`, which stays in the background.

## Daemon

The socket and lock are `$WAYLAND_DISPLAY.sock` and `.lock` in `$XDG_RUNTIME_DIR/ztt/`, so a
nested session has its own. systemd creates that folder, because the rest of `$XDG_RUNTIME_DIR`
is read-only for the service. Without systemd, the daemon creates it.

Requests and replies are one line of JSON each. The main loop polls the listener and the clients
without blocking. A client has two seconds to send its request. At most 32 can be connected, and
8 more that follow the status. If they are all taken, the one that has waited longest without a
request makes room. A follower that does not read is dropped.

If no daemon runs, a command fails and says how to start it. It does not start one itself,
because that daemon would miss the protection of the systemd service.

When something fails after the command has ended, `notify-send` shows it. Notifications never
contain what you said.

A thread reads the config for `ztt reload`, so that a disk that hangs does not keep `stop`
waiting. Only one reload at a time can do that.

Replies carry the version of the daemon. If it differs from that of the command, the command
still works, and says on standard error to restart the service.

**Starting.** River has no systemd target to wait for, so the compositor's startup file starts
the service, once it has told systemd about `$WAYLAND_DISPLAY`. The
[README](../README.md#setting-it-up) has the lines for it.

**Ending.** The daemon keeps one idle connection to the compositor and exits without an error
when it closes. Logging out therefore frees the GPU and forgets the history. The service has
`Restart=on-failure`, so it only comes back after a crash or a transcription that hung. SIGTERM
simply ends the daemon: everything is in memory, and systemd ends `parec`. The next daemon
replaces the socket that is left if its lock is free.

## Dependencies

| Crate | For |
|---|---|
| `transcribe-cpp` | Speech recognition |
| `wayland-client`, `wayland-protocols-misc`, `wayland-backend` | The virtual keyboard |
| `wayland-protocols`, `wayland-protocols-wlr`, `ab_glyph` | The orb and its text |
| `toml`, `serde`, `serde_json` | Config and messages |
| `rustix` | Polling, locks, memfd, the user's id |
| `sha2` | Checksums of models |

There is no async runtime and no HTTP library. ztt runs these programs: `parec`, and when needed
`pactl`, `curl`, `wl-copy`, `notify-send`, `fc-match`, `busctl` and the menu.

## Testing

| Level | What | When |
|---|---|---|
| Unit | `core`: every order of events, config, replacements, keys, damaged messages | Every change |
| Program | The real program and engine with a small model, and stand-ins for `parec`, `notify-send` and the compositor | Every change, also in CI |
| Fuzz | Config, messages, replacements, events, the socket, [with these results](security.md#checks) | Once, in the review of the whole project |
| Headless | `dev/headless.sh`: a real river in a private session, a script in place of `parec` that plays known speech, a held hotkey, and Ghostty and Chrome showing what they receive | By hand, for changes to the daemon, engine or typing |
| Real session | A real voice and microphone, the GPU, the lock screen, suspend | By hand |

## Measurements

Taken in December 2026 on a Ryzen 5900X and an RTX 3080, with river 0.5.2 and a Logitech C920.

| Fact | How |
|---|---|
| 10 seconds of speech take 0.07 s on the GPU and 0.33 s on the CPU | `transcribe-cpp` 0.6.0 for Python, Parakeet Unified, once warm |
| 10 minutes of speech take 1.5 s on the GPU, and 5.2 GB of its memory including everything else that ran | ztt itself, with one sentence repeated |
| The error rates [above](#models) | 73 clips of LibriSpeech. "Far" adds echo, noise and a low level by calculation, not in a real room |
| Silence and noise give no text | Three seconds of each, with the three models in the table |
| A vocabulary fixes 5 of 9 long words that were missed | The same clips, with the missing word as the only term |
| All 95 characters arrive in Ghostty, and in Chrome on Wayland and XWayland, while Super is held | `dev/headless.sh`, nine times under load |
| Typing works in foot, and in Chrome on Wayland and XWayland, also é on F13 | A prototype in C, in a headless river. Chrome twice for each case, foot once |
| Super on another keyboard changes nothing, whether held or let go in the pause or while typing | The same, with a hotkey on one of the typed letters |
| Sending modifiers is enough for the keymap, without pressing Shift | The same |
| The bars are bright while the microphone is open, and gone afterwards | `dev/headless.sh`, and pictures at scale 1 and 2 |
| `parec` ends when nothing reads its pipe | It took 15 ms |
| Without a microphone, or when it is unplugged, PulseAudio 17 records the monitor of the output | A private PulseAudio server with outputs and microphones that go nowhere |
| The C920 gives its first samples after 0.20 to 0.27 s, or 0.01 s if it was open a second before | Timed `parec` three times |
| The service can only create its socket in a `RuntimeDirectory` | `systemd-run --user` |
| The model runs on the GPU without network and with a read-only home folder | `systemd-run --user` with the settings in [security](security.md) |

## Risks

| Risk | Response |
|---|---|
| The first word is cut off | The orb and `status` show when the microphone is ready. If that is not enough in daily use ([#17]), ztt could play a sound |
| The model does worse with a real room or accent | Models can be exchanged. [#17] finds out |
| Windows that were not tested lose characters | `dev/headless.sh` tests Chrome and Ghostty. The pause can be made longer |
| transcribe.cpp is young and changes quickly | Only `engine` uses it, at a fixed version |
| A damaged model file attacks the C++ code | Checksums, and a service that can do little |
| Games need the GPU's memory | `device = "cpu"`, or stop the service |

[#15]: https://github.com/scottzach1/ztt/issues/15
[#17]: https://github.com/scottzach1/ztt/issues/17
