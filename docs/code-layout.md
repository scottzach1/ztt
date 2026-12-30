# Code layout

Where the code is, and what passes between its parts. [Architecture](architecture.md) says what
the parts do and why.

## Files

```
crates/core/src/          no Wayland, sockets, files, processes or clock
  config.rs               Config, reading it from TOML, changing the model line
  message.rs              Command and Reply, one line of JSON each
  event.rs                Event and Effect: what the session hears and wants
  session.rs              Session: from events to effects
  text.rs                 replacements, control characters, typographic marks
  keys.rs                 Key: from text to key presses
  history.rs              History
  catalog.rs              the list of models
  orb.rs                  the pixels of the orb
  look.rs                 its colours, from the config and the desktop
  microphone.rs           why there is no microphone, from what parec says
  volume.rs               how loud an output was, and is while ztt records

crates/ztt/src/
  main.rs                 picks the command or the daemon
  cli.rs                  arguments, exit codes
  client.rs               talking to the daemon
  files.rs                where the config, the sockets and the models are
  pick.rs                 choosing in a menu, copying
  daemon.rs               the main loop, carrying out effects
  socket.rs               lock, listener, clients
  recorder.rs             the thread that records
  volume.rs               the thread that turns down other sound
  engine.rs               transcribe.cpp
  speech.s16              a sentence, to warm up and for the tests
  typist.rs               the virtual keyboard
  orb.rs                  the thread that shows the orb
  window.rs               its window, which only knows pixels
  font.rs                 its letters
  appearance.rs           asking the desktop for its colours
  models.rs               listing, downloading and choosing
  programs.rs             the only place that starts programs
  wake.rs                 how threads wait, and wake each other up

crates/core/tests/session/    whole dictations, also in random order, without a daemon
crates/ztt/tests/daemon/      the real program, with stand-ins for what surrounds it
crates/ztt/examples/hold.rs   a keyboard that holds a hotkey, for dev/headless.sh

dist/ztt.service              the systemd unit
dist/PKGBUILD                 the Arch package

dev/
  install.sh              builds and installs ztt
  check.sh                every check that CI runs
  headless.sh             dictates into real windows in a private river
  try-installed.py        dictates a sentence with an installed package
  tools.sh, tools.txt     downloads the checking tools, with their checksums
  model.sh                downloads the small model for the tests
  hooks/                  Git hooks for commit messages and secrets
  rules/, rule-tests/     our own ast-grep rules and examples for them
  demo/                   makes the banner and the recordings in docs/media

.github/workflows/        runs dev/check.sh for pull requests and main, and makes the package
```

## Types that hold it together

```rust
// core::message
enum Command { Start, Stop, Toggle, Cancel, Finish, Status { follow: bool }, History,
               Type(Option<u64>), Text(Option<u64>), Clear, Use(String), Reload }
struct Reply { version: String, result: Result<Answer, String> }

// core::event. Take is the number of a dictation, Client that of who asked.
enum Event {
    Command(Client, Command),
    Config(Client, Result<Config, String>), // read again, for `reload`
    Sound(Take),                            // the first samples
    Recorded(Take, Recorded),               // how much before `stop`, and if by itself
    Previewed,                              // the text of it only goes to the orb
    Transcribed(Result<Transcript, String>),
    Typed(Result<(), String>),
    Loaded(Loaded),                         // the model is warm, or why there is none
    Tick,
}
enum Effect {
    Record(Take), StopRecording(Take), Discard(Take),
    Preview(Take),                          // of the last seconds, while it goes on
    Transcribe(Take), CancelTranscription,
    Type(Vec<Key>), CancelTyping,
    Load(String, Device),
    Reply(Client, Result<Answer, String>),
    Status(Status),
    Notify(Notice),                         // fixed texts, never what was said
    Abort,                                  // a transcription that cannot be cancelled
}

// core::session
impl Session {
    fn handle(&mut self, event: Event, now: Millis) -> Vec<Effect>;
    fn deadline(&self) -> Option<Millis>;   // when it wants a Tick
}

// core::keys. The only thing that the typist can be asked to press.
struct Key { code: u32, shift: bool }       // private, only this file can make one
```

`Session` knows at most three dictations: one being recorded, one being finished, and one
waiting for that. It ignores events from a recording that it no longer knows. The engine and the
typist get no new work until they have answered, even after `cancel`, so their answers need no
number. The exception is a preview, which can still be running when a transcription or a new
model comes along. It has an answer of its own.

Samples never go through `core`. The daemon keeps them by the number of their `Take`, and drops
them once they are transcribed or discarded.

## Threads

| Thread | Waits for |
|---|---|
| Main | `poll`: the listener, clients, the compositor's connection, and a wake-up from the others, until `Session::deadline` |
| Recorder, during a recording | `poll`: the two pipes from `parec`, and the main loop |
| Engine | Work. It owns the model |
| Typist | Work. It connects to the compositor for each text |
| Volume | Work. It runs `pactl`, and waits for it |
| Orb | `poll`: a new state, the compositor, and the next frame while it is shown |

Threads own their data. They send events through a channel, and then write to an eventfd that
the main loop polls. Only a few things are shared: a token for each transcription and the socket
of each text, to cancel them, and the loudness and samples of the current recording, for the orb
and its live text.

## Errors

Functions return `Result<_, String>` with a message for the user. Wrong usage has an
[exit code](usage.md#exit-codes) of its own. A mistake in the config has the same one when the
daemon starts or `ztt pick` reads it. Elsewhere it is an ordinary failure.
