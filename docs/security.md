# Security

ztt runs as your own user, can switch on the microphone, and can type into any window. What it
hears can include private conversations and passwords. This page says what ztt does about that,
and what it cannot protect you from.

The whole project was reviewed in December 2026, by an AI model (Claude Fable) and not by an
independent security company. It checked each promise below against the code, tried to break
many of them, and fuzzed what ztt reads. It found nothing serious: no way for the network or
another user to get at what you say, on an ordinary system. Two promises were too strong, and
there were some smaller gaps in the code, which are fixed. What remains is on this page. To
report a problem, see [SECURITY.md](../SECURITY.md).

## What ztt defends against

| Threat | Response |
|---|---|
| Speech or text sent over a network | The service has no network: `PrivateNetwork`, and only Unix sockets. A separate command downloads the models |
| Listening when nobody asked | The microphone is only open between `start` and `stop`, or from two quick taps to the next, and never longer than `max_seconds`. If the computer sleeps, the recording ends. Commands that arrive in the wrong order do not open it. The orb and `ztt status` show that it is open |
| A microphone that stays open after a crash | systemd ends `parec` together with the daemon. Without systemd, `parec` ends when it next has sound to write |
| Speech or text left on disk | Both stay in memory. The service has no swap and makes no core dumps, and it cannot write to your home folder. Logs, notifications and error messages never contain what you said, and the logs of transcribe.cpp are off |
| A dictation that sends a message or runs a shell command | ztt cannot press Enter, Tab or Escape, or any key together with Ctrl, Alt or Super. Line breaks become spaces. Printable keys can still do something, see [below](#where-the-text-goes) |
| Text typed into the lock screen | Partly, see [below](#the-lock-screen) |
| Another user reading the history or starting a recording | The socket has mode 0600, in a folder with mode 0700 in `$XDG_RUNTIME_DIR`. The daemon and the commands refuse a folder that belongs to somebody else or that others can access, and never fall back to `/tmp` |
| `$WAYLAND_DISPLAY` pointing somewhere else | ztt only accepts a plain file name |
| A clipboard manager storing a copied dictation | `wl-copy --sensitive` asks it not to, and cliphist respects that |
| Running code from what was said | ztt never runs a shell. The menu and `wl-copy` get the text on standard input, never as an argument, which other users could see |
| A model name that leads to another file | A name only has letters, digits, `.`, `_` and `-`, and no dot at the start |
| A tampered or damaged download | Every model has a fixed address and SHA-256, and only gets its name once the checksum is right |
| Oversized, slow or damaged requests | Limits on size, time and number of clients. A client that says nothing makes room for others, so it cannot keep a `stop` out |
| Memory errors | There is no `unsafe` in ztt. transcribe.cpp is C++, and some of the crates have `unsafe` code |
| Vulnerable or malicious dependencies | There are few. They are locked, come from crates.io only, and are checked against published advisories |

## The service

`dist/ztt.service` has the settings. The most important ones:

- **No network:** no interface to the outside, and no socket for one.
- **Almost nothing on disk to write to.** The one exception is a cache for the shaders of the GPU
  driver, which holds nothing of what you said.
- **No swap and no core dumps.**
- **No new privileges,** no memory that is both writable and executable, and no system calls that
  ordinary services do not need.

Parakeet runs on an RTX 3080 with all of them, as fast as without.

ztt also marks itself, the daemon as well as the commands, as "not dumpable". The kernel then
makes no core dump of it, even without systemd, and your other programs cannot read its memory.
The programs that ztt starts, such as `parec`, inherit a core limit of zero, which
systemd-coredump respects. If ztt panics, it only logs the place in the code, because the
message could quote a text.

The daemon refuses to start if a `$TRANSCRIBE_…` variable is set, because transcribe.cpp could
then write what it hears to files, or `$WAYLAND_DEBUG`, which logs every key.

## Where the text goes

ztt types into the window that has the focus when the transcription ends. That is usually a
fraction of a second after you let go, but a long recording on a slow CPU takes longer. If you
switch windows meanwhile, or one opens by itself, the text goes there.

If no text field has the focus there, printable keys can still do something. Space presses the
selected button. Letters are commands in vim, in pagers such as `less`, and in web pages with
keyboard shortcuts, and can answer a question that waits for `y`. `ztt cancel` stops the typing,
if you are quick enough.

ztt also hears everybody else. Someone in the room, or a voice from the loudspeakers, can add
words to your dictation while it records.

## The lock screen

River lets a virtual keyboard type into the lock screen, and ztt cannot see whether the screen is
locked. Two things help:

- **`ztt finish` before locking** ends the recording and stops any typing. What you said goes to
  the history. The [README](../README.md#setting-it-up) shows how to add it to whatever locks the
  screen.
- **When the computer sleeps,** ztt ends the dictation. The text goes to the history and is not
  typed. If ztt was typing at that moment, it stops.

While the pill is shown, ztt keeps the screen from locking by itself, so a dictation without the
keyboard does not end there. If you walk away from one, the screen stays unlocked until
`max_seconds` is over, and then for as long as usual. With `orb = false`, it locks as always.

Without either of the two, a recording goes on until `max_seconds` with the microphone open, and
is then not typed. If you had just stopped it, or your hotkeys still work while the screen is
locked and you stop it then, the text is typed into the password field, but not sent.

## What ztt does not defend against

- **Malware running as your user.** It can record and type without ztt, ask ztt for the history,
  or pause the daemon while the microphone is open.
- **A malicious model that you add yourself.** ztt only checks the checksums of its own models,
  and only when it downloads them. A file that takes over the C++ code has no network of its own
  and cannot write to your home folder. But it can press any key, including Enter, and it can
  ask other programs of yours for help, such as systemd through the session bus. So it can do
  everything that you can. Only use models from people you trust.
- **A sandboxed program that can reach the socket.** Flatpak does not allow that by default. A
  bubblewrap or firejail profile that shares all of `$XDG_RUNTIME_DIR` does. Such a program could
  read the history and type.
- **A daemon that systemd does not start.** It works, but it is not locked down.
- **A kernel without unprivileged user namespaces.** systemd needs them to restrict a user's
  service. Without them it may start ztt with a writable home folder. The rule that only allows
  Unix sockets does not need them.
- **Hibernation,** which writes the memory to disk. `ztt clear` and `ztt cancel` free the memory,
  but do not overwrite it.
- **Copied text.** `wl-copy` keeps it, outside of the service, until something else is copied.
  Any program can read it then, and it can be swapped to disk.
- **The history while it is shown.** `ztt history`, `ztt pick` and the menu run outside of the
  service, so what they show can be swapped to disk.
- **A menu that keeps its entries.** fuzzel only does that when told to.
- **`ztt history` in a hotkey.** What a hotkey prints can end up in a log file. Use `ztt pick`,
  which prints none of it.
- **Somebody who sees your screen.** The orb shows the last words while you speak, also to people
  you share the screen with. `live_text = false` turns that off.
- **A missing orb.** If it is turned off, or the compositor cannot show it, only `ztt status`
  says that the microphone is open.
- **A desktop portal that lies.** ztt asks it for the theme and the accent colour each time the
  orb opens. It reads at most 10 kB for at most two seconds, and ignores an accent that would
  hide the bars. The worst result is another colour.
- **The compositor, PulseAudio, the menu, the locker, and the programs in `PATH`.** ztt trusts
  them.

## Checks

`dev/check.sh` runs Clippy, ast-grep rules of our own, cargo-deny, gitleaks, TruffleHog,
actionlint, zizmor and ShellCheck, here and in CI. Two of the rules guard this page: only one
file may start programs, and `core` may not touch files, sockets or processes. They read the
source and not its meaning, so they miss code inside a macro such as `vec![…]`, and they do not
look into dependencies.

Running `dev/check.sh` on somebody else's branch runs their code on your computer. Read the
branch first.

The review fuzzed these, without a crash or a broken promise. The events and the bytes on the
socket were fuzzed again after the fixes:

| What | Cases |
|---|---|
| The config, and rewriting it | 2.0 million |
| Messages on the socket, in both directions | 2.9 million |
| Cleaning a text, with random replacements | 1.4 million |
| Answers of the desktop portal, and colours | 4.6 million |
| Random events in a dictation | 107 million, in 421,000 sessions |
| Random bytes and hang-ups on the socket of a running daemon | 19,400 |
| Damaged model files | 195: 157 were refused, 38 loaded without a crash |

It did not cover the GPU driver, transcribe.cpp beyond those files, the compositor, or a real
microphone, lock screen or suspend.
