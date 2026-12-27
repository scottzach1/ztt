# Code layout

**Status:** proposed in #1. [Architecture](architecture.md) says what the parts do and
why. This says where the code goes, what passes between the parts, and the order of work.

## Files

```
crates/core/src/          no Wayland, sockets, files, processes or clock
  config.rs               Config, reading it from TOML, changing the model line
  message.rs              Command and Reply, one line of JSON each
  session.rs              Session: from events to effects
  text.rs                 replacements, control characters, typographic marks
  keys.rs                 Key: from text to key presses
  history.rs              History
  catalog.rs              the list of models
  orb.rs                  the pixels of the orb
  look.rs                 its colours, from the config and the desktop

crates/ztt/src/
  main.rs                 picks the command or the daemon
  cli.rs                  arguments, exit codes
  client.rs               talking to the daemon
  files.rs                where the config, the sockets and the models are
  pick.rs                 choosing in a menu, copying
  daemon.rs               the main loop, carrying out effects
  socket.rs               lock, listener, clients
  recorder.rs             the thread that records
  engine.rs               transcribe.cpp
  speech.s16              a sentence, to warm up and for the tests
  typist.rs               the virtual keyboard
  orb.rs                  the window of the orb
  font.rs                 its letters
  appearance.rs           asking the desktop for its colours
  models.rs               listing, downloading and choosing
  programs.rs             the only place that starts programs
  wake.rs                 how threads wake up the main loop

dist/ztt.service
crates/ztt/examples/hold.rs   a keyboard for the script below
dev/headless.sh           dictating into real windows in a private river
```

## Types that hold it together

```rust
// core::message
enum Command { Start, Stop, Toggle, Cancel, Status { follow: bool }, History,
               Type(Option<u64>), Text(Option<u64>), Clear, Use(String), Reload }
struct Reply { version: String, result: Result<Answer, String> }

// core::session. Take is the number of a dictation, Client that of who asked.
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
impl Session {
    fn handle(&mut self, event: Event, now: Millis) -> Vec<Effect>;
    fn deadline(&self) -> Option<Millis>;   // when it wants a Tick
}

// core::keys. The only thing that the typist can be asked to press.
struct Key { code: u32, shift: bool }       // private, only this file can make one
```

`Session` knows at most one recording, one dictation that is being finished and one that
waits for that. A recording that it no longer knows is ignored. The engine and the typist get
nothing new until they answered, also after `cancel`, so their answers need no number. Only a
preview can still go on when a transcription or a model comes, and it has its own answer.

Samples never go through `core`. The daemon keeps them by the number of their `Take`, and
drops them once they are transcribed or discarded.

## Threads

| Thread | Waits for |
|---|---|
| Main | `poll`: the listener, clients, the compositor's connection, and a wake-up from the others, until `Session::deadline` |
| Recorder, during a recording | `poll`: the pipe from `parec`, and the main loop |
| Engine | Work. It owns the model |
| Typist | Work. It connects to the compositor for each text |
| Orb | `poll`: a new state, the compositor, and the next frame while it is shown |

Threads get owned data and send events through a channel, and then write to an eventfd that
the main loop polls. The only things shared are flags for cancelling, a new one for each
transcription and each text, and for the orb the loudness and the samples of the recording
that goes on.

## Errors

Functions return `Result<_, String>` with a message for the user, as in zbspwm and znip.
Wrong usage and config are told apart from other failures for the exit code, unless it is
the daemon that finds the mistake for `ztt reload`.

## Order of work

Each line is a pull request. They are reviewed and merged one after the other.

| Pull request | Issues | Works afterwards |
|---|---|---|
| Checks, rules and CI, with the keys in `core` | #2, #4 | `dev/check.sh` |
| Config, messages, session, cleaning the text | #3, #4 | Tests only |
| Daemon, commands, recording | #5, #6 | `ztt start` and `stop`, without a result |
| Engine, with a model file that is already there | #7 | `ztt history` shows what was said |
| Typing | #8 | Dictating |
| Headless tests | #9 | The same, checked in river |
| Service | #10 | Trying it out in the real session |
| Vocabulary and replacements | #11 | |
| Picking, typing and copying from the history | #12 | `ztt pick` |
| Models | #13 | `ztt model` |
| Status for Waybar | #14 | |
| Letters beyond ASCII | #15 | |
| Security review of everything | #16 | Ready for daily use, which #17 tries for a week |
