#!/usr/bin/env bash
# Downloads a small speech model for the tests, once, and prints where it is.
# It is moonshine-tiny (MIT), which is quick on a CPU.
set -euo pipefail

sum=2fd348d7b38f97d309cc3ec6848f3f57f537b80244950f07d2637e463f95a3a1
url=https://huggingface.co/handy-computer/moonshine-tiny-gguf/resolve/c71a93b8f1cb2b7f7336f31bb54bc96960c16f41/moonshine-tiny-Q8_0.gguf
dir="${XDG_CACHE_HOME:-$HOME/.cache}/ztt-tools"
model=$dir/moonshine-tiny.gguf

matches() { echo "$sum  $1" | sha256sum --check --status 2>/dev/null; }

if ! matches "$model"; then
	mkdir -p "$dir"
	tmp=$(mktemp "$dir/.model.XXXXXX")
	trap 'rm -f "$tmp"' EXIT
	curl --proto '=https' --tlsv1.2 -sSfL --retry 3 -o "$tmp" "$url"
	matches "$tmp" || {
		echo "the model has the wrong checksum" >&2
		exit 1
	}
	mv -f "$tmp" "$model"
fi
echo "$model"
