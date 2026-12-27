# Contributing

Bug reports, questions and pull requests are welcome. ztt is maintained by one person, so an
answer can take a while.

- [Reporting a bug](#reporting-a-bug)
- [Building and testing](#building-and-testing)
- [Code](#code)
- [Commits](#commits)
- [Pull requests](#pull-requests)
- [For the maintainer](#for-the-maintainer)

## Reporting a bug

If it is a security problem, do not open an issue. [SECURITY.md](SECURITY.md) says how to report
it privately.

For anything else, [open an issue](https://github.com/scottzach1/ztt/issues/new) with:

- what you did, what you expected, and what happened instead
- the output of `ztt --version` and `ztt status`
- your compositor and its version
- whether you installed the package or built ztt yourself, and which GPU you have
- the lines around the problem from `journalctl --user -u ztt.service`

Issues are public, so read the output and the log lines before you post them. Please do not send
recordings, or dictations with anything private in them.

## Building and testing

You need Rust 1.89 or newer (from `rustup` if your distribution's is older), CMake and a C++
compiler. To build for the GPU, you also need `glslc`, the headers of SPIR-V and Vulkan, and the
Vulkan loader. On Arch:

```sh
sudo pacman -S --needed git base-devel rust cmake libpulse
sudo pacman -S --needed shaderc spirv-headers vulkan-headers vulkan-icd-loader   # for the GPU
```

Then:

```sh
cargo build                       # for the CPU
cargo build --features vulkan     # for the GPU
dev/check.sh                      # everything that CI runs
dev/check.sh origin/main tests    # only the tests
```

`dev/check.sh` must pass before review. It needs CMake and a C++ compiler for transcribe.cpp,
and `curl` and `unzip` to download the checking tools and a small model for the tests. They go
to `~/.cache/ztt-tools`, and are for x86-64 Linux only. Run the tests this way too, because
`cargo test` alone does not know where the model is. It compares your commits with
`origin/main`, unless you name another branch. It only builds for the CPU, so it does not test
the GPU.

If you change the daemon, the engine or the typing, also run `dev/headless.sh target/debug/ztt`.
It dictates recorded speech into real windows in a private river session, and leaves your own
session alone. It needs river, [zbspwm](https://github.com/scottzach1/zbspwm), hypridle, grim,
Ghostty, fuzzel, wl-clipboard, jq, Python and Chrome. If you cannot run it, say so in the pull
request.

`dev/install.sh` builds ztt for your own processor and installs it for your user only, in
`~/.local/bin` and `~/.config/systemd/user`. With `--cpu` it leaves out the GPU. It is the way to
try your changes, and to install ztt where there is no package. Both copies take the place of a
package that is installed too, so remove them to go back to that.

`dist/PKGBUILD` builds the Arch package from the released tag. The `package` workflow builds it for
each release, tries it in a clean container, and adds it to the release. To build one from your own
commit, set `ZTT_SOURCE`:

```sh
cd dist && ZTT_SOURCE="git+file://$PWD/..#commit=$(git rev-parse HEAD)" makepkg
```

Set up the Git hooks once per clone. They check your commit messages, and look for secrets
before each commit:

```sh
git config core.hooksPath dev/hooks
dev/tools.sh
```

## Code

[Architecture](docs/architecture.md) explains the design and [code layout](docs/code-layout.md)
shows where things are. For something larger than a fix, open an issue first, so that we can
agree on it before you put in the work. [Scope](docs/scope.md) says what ztt leaves to other
programs.

When a mistake turns up that could happen again, add a rule for it together with the fix:

1. Use a Clippy lint if one exists, in `Cargo.toml`.
2. To ban a function or type everywhere, use `disallowed-methods` or `disallowed-types` in
   `clippy.toml`.
3. For a pattern, or a rule for one crate, add an ast-grep rule in `dev/rules` with good and bad
   examples in `dev/rule-tests`.

The rule's message must say why, and what to do instead. To make an exception, silence the rule
on that line and give the reason.

Update the docs along with the code. GitHub turns `#12` into a link in commits, issues and pull
requests, but not in files. In the docs, write `[#12]` and add its address at the end of the
file.

## Commits

Commits follow [Conventional Commits](https://www.conventionalcommits.org):
`type(scope): summary`. Use the imperative, no full stop, and at most 72 characters.

Every commit has a body with three parts:

1. **What changed and why**, including anything a reader would not expect.
2. **`Testing:`** how it was verified: the commands run, what they showed, and
   what was not tested. Only list checks that were really done.
3. **The issue**, as `Refs #12`, or `Closes #12` when the commit finishes it.
   Separate several with commas, as in `Refs #12, #13`, but give each `Closes`
   its own line. GitHub closes only the first issue in a list.

For example:

```
fix(typing): wait until the window has the keymap

A program under XWayland lost the first five characters, because it still had
the old keymap when they arrived. Wait 150 ms after sending ours.

Testing: typed the same sentence three times into Chrome on XWayland in a
headless river, and compared the text. Not tested on real hardware.

Refs #8
```

| Type | For |
|---|---|
| `feat` | New behaviour |
| `fix` | Corrected behaviour |
| `perf` | Same behaviour, faster or lighter |
| `refactor` | Same behaviour, different code |
| `test` | Tests only |
| `docs` | Documentation only |
| `build` | Cargo, toolchain, packaging |
| `ci` | GitHub Actions |
| `chore` | Anything else that does not change behaviour |
| `revert` | Undoing an earlier commit |

| Scope | For |
|---|---|
| `core` | Everything in the core crate |
| `audio` | Recording from the microphone |
| `engine` | Speech recognition and models |
| `typing` | Typing into windows |
| `cli` | Commands and the background process |
| `dev` | Development scripts and hooks |
| `deps` | Dependency updates |

Leave the scope out when a change is project-wide. If it needs two scopes, it is probably two
commits. Mark a breaking change with `!`, as in `feat(cli)!:`, and explain it in a
`BREAKING CHANGE:` footer, which the hook also requires.

## Pull requests

1. Find or open the issue that your change belongs to. Each commit has to name one.
2. Branch from `main` as `type/short-name`, for example `feat/recording`.
3. Commit in small steps that each build and pass the tests.
4. Run `dev/check.sh`.
5. Open a pull request that links the issue. Its title follows the same format as a commit.
   Describe what changed, and what you did and did not test.

You can force-push to your branch whenever you like. You do not need to sign your commits.

## For the maintainer

Commits on `main` are signed with GPG.

1. Review the full diff with Gemini Neon, or with Claude Fable if Neon is not available, and deal
   with the findings.
2. Once approved, rebase onto `main` and push the branch again. To sign the commits of a
   contributor, rebase with `--force-rebase --gpg-sign`.
3. When CI passes, fast-forward `main` and push it. GitHub then marks the pull request as merged.

```sh
git switch main && git merge --ff-only feat/recording && git push
```

Do not use GitHub's merge button. Its rebase option creates the commits again, without their GPG
signatures.

Rewrite `main` only on purpose, and with `--force-with-lease`.
