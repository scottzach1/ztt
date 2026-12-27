# Security

**Status:** in place, but for what [#14] to [#17] add. [#16] reviews all of it.

ztt runs as the logged-in user, can switch on the microphone, and can type into any
window. What it hears can include private conversations and passwords.

## What we defend against

| Threat | Response | Issue |
|---|---|---|
| Speech or text sent over a network | The service has no network: `PrivateNetwork`, and only Unix sockets. Models are downloaded by a separate command | [#10], [#13] |
| Listening when nobody asked | The microphone is open only between `start` and `stop`, or from two quick taps to the next, and for `max_seconds` at most. `parec` ends with the daemon. Commands that arrive in the wrong order do not open it. The orb and `status` show it | [#3], [#6], [#14], [#29] |
| Speech or text left on disk | Both stay in memory. The service has no swap, no core dumps, and cannot write to the home folder. Logs, notifications and error messages never contain them, and the logs of transcribe.cpp are off | [#6], [#10], [#12] |
| A dictation that runs a command or sends a message | Only printable characters can be typed. The type for a key cannot hold another one, and line breaks become spaces | [#4] |
| Text typed into the lock screen | Partly, see [below](#the-lock-screen) | [#3], [#10] |
| Another user reading the history or starting a recording | The socket has mode 0600, in a folder with mode 0700 in `$XDG_RUNTIME_DIR`. ztt does not start unless that directory belongs to the user and gives others no access, and never falls back to `/tmp` | [#5] |
| `$WAYLAND_DISPLAY` that points somewhere else | Accept it only as a plain file name, as zbspwm does | [#5] |
| A copied dictation that a clipboard manager stores | `wl-copy --sensitive`, which cliphist respects | [#12] |
| Running code from what was said | ztt never runs a shell. Text goes to the menu and `wl-copy` on standard input, never as an argument, where other users could see it | [#2], [#12] |
| A model name that leads to another file | Only letters, digits, `.`, `_` and `-`, and no dot at the start | [#7] |
| A malicious or damaged model | Downloads have a fixed address and SHA-256. The C++ code that reads them runs without network and cannot write to the home folder | [#10], [#13] |
| Oversized, slow or damaged requests | Limits on size, time and number of clients. Those that follow the status have their own, so they cannot keep a `stop` out | [#5] |
| Memory errors | No `unsafe` in ztt. transcribe.cpp is C++, and its crate has some | [#2] |
| Vulnerable or malicious dependencies | Few of them, locked, from crates.io only, and checked against published advisories | [#2] |

## The service

`dist/ztt.service` has the settings. The most important ones:

- **No network,** neither its own nor a socket for one.
- **Nothing on disk to write to** but a cache for the shaders of the GPU's driver, which has
  nothing of what was said.
- **No swap and no core dumps.**
- **No new privileges,** no memory that is writable and executable, no system calls that
  ordinary services do not need.

Parakeet runs on the RTX 3080 with all of them, as fast as without.

The daemon also makes itself "not dumpable". So the kernel makes no core dump of it, even
without systemd, and other programs of the user cannot read its memory. Its programs,
such as `parec`, make no core dumps either. If it panics, only
the place in the code is logged, because the message can quote a text. It does not start if a
`$TRANSCRIBE_…` variable is set, because transcribe.cpp then writes what it hears to files,
or `$WAYLAND_DEBUG`, which logs every key.

## The lock screen

River lets a virtual keyboard type into the lock screen, and ztt cannot see whether the
screen is locked. Two things help:

- **`ztt cancel` before locking** ends the recording, and stops a text that is being
  transcribed or typed. The README and `dev/install.sh` tell the user to add it to whatever
  locks the screen.
- **Without that,** zbspwm still turns hotkeys off when locked. A dictation that is being
  recorded then goes on until `max_seconds`, with the microphone open, and is not typed. One
  that had just been stopped is typed into the password field, but not sent.

## What we do not defend against

- **Malware running as the same user.** It can record and type without ztt, and ask it
  for the history.
- **A sandboxed program that can reach the socket.** Flatpak does not allow that by
  default. A bubblewrap or firejail profile that shares all of `$XDG_RUNTIME_DIR` does.
  Such a program could then read the history and type.
- **A daemon that is not started by systemd.** It works, but is not locked down.
- **A desktop portal that lies.** Each time that the orb opens, `busctl` asks it over the session
  bus for the theme and accent colour. ztt reads at most 10 kB of the answer for at most two
  seconds, and takes only those two from it, so the worst is another colour. An accent that would
  hide the bars is not used.
- **Getting out through other programs.** The daemon can reach every socket of the user,
  as it needs those of PulseAudio, Wayland and D-Bus. Code that takes it over could ask
  another program to use the network.
- **Hibernating,** which writes the memory to disk.
- **A menu that keeps its entries.** fuzzel only does that when it is told to.
- **Somebody who sees the screen.** The orb shows the last words while they are spoken, also
  to those with whom the screen is shared. `live_text = false` turns that off.
- **Copied text.** `wl-copy` keeps it, outside of the service, until something else is
  copied. Any program can then read it, and it can be swapped to disk.
- **The history while it is shown.** `ztt pick` and the menu are outside of the service too,
  so it can be swapped to disk while the menu is open.
- **`ztt history` in a hotkey.** What a hotkey prints can go to a log file, as it does with
  zbspwm here. Use `ztt pick`, which prints none of it.
- **The compositor, PulseAudio, the menu and the locker.** ztt trusts them.

## Checks

The same tools as zbspwm: Clippy, ast-grep rules, cargo-deny, gitleaks, TruffleHog,
actionlint, zizmor and ShellCheck. The whole project gets a
review before daily use, in [#16].

[#2]: https://github.com/scottzach1/ztt/issues/2
[#3]: https://github.com/scottzach1/ztt/issues/3
[#4]: https://github.com/scottzach1/ztt/issues/4
[#5]: https://github.com/scottzach1/ztt/issues/5
[#6]: https://github.com/scottzach1/ztt/issues/6
[#7]: https://github.com/scottzach1/ztt/issues/7
[#10]: https://github.com/scottzach1/ztt/issues/10
[#12]: https://github.com/scottzach1/ztt/issues/12
[#13]: https://github.com/scottzach1/ztt/issues/13
[#14]: https://github.com/scottzach1/ztt/issues/14
[#16]: https://github.com/scottzach1/ztt/issues/16
[#17]: https://github.com/scottzach1/ztt/issues/17
[#29]: https://github.com/scottzach1/ztt/issues/29
