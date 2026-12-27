#!/usr/bin/env bash
# Dictates into real windows, in river sessions of their own that nobody sees.
# Usage: dev/headless.sh PROGRAM [WINDOW...], with ghostty, chrome or chrome-x11 as windows.
#
# With DEVICE=gpu, it also looks at the text that appears while speaking.
#
# Recorded speech takes the place of the microphone, and a replacement turns it into every
# character on the keyboard. Super + d is held on another keyboard, as when holding to talk.
# Needs river, zbspwm, hypridle, grim, ghostty, fuzzel, wl-clipboard, jq, and Chrome for its
# windows. The real session is not touched.
# shellcheck disable=SC2016,SC2329 # until_true and one run what is in the strings.
set -euo pipefail
cd "$(dirname "$0")/.."

program=$(realpath "${1:?which ztt? For example target/release/ztt}")
shift
windows=("$@")
[ $# -gt 0 ] || windows=(ghostty chrome chrome-x11)
model=$(dev/model.sh)
cargo build --quiet --locked --example hold
hold=$(realpath "${CARGO_TARGET_DIR:-target}/debug/examples/hold")

one() (
	window=$1 dir=$(mktemp -d)
	trap 'kill $(jobs -p) 2>/dev/null || true; wait; rm -r "$dir"' EXIT
	mkdir -p "$dir"/{bin,config/sxhkd,config/ztt,data/ztt/models}
	ln -s "$model" "$dir/data/ztt/models/small.gguf"
	ln -s "$program" "$dir/bin/ztt"
	: >"$dir/fired"

	cat >"$dir/bin/parec" <<-END
		#!/bin/sh
		cat "$dir/speech"
		while head -c 3200 /dev/zero; do sleep 0.05; done
	END
	printf '#!/bin/sh\necho "$*" >>%s/notifications\n' "$dir" >"$dir/bin/notify-send"
	cat >"$dir/bin/busctl" <<-'END'
		#!/bin/sh
		echo $$ >>"$XDG_RUNTIME_DIR/asked"
		# The first one hangs.
		[ "$(wc -l <"$XDG_RUNTIME_DIR/asked")" -gt 1 ] || exec sleep 1000
		echo '{"data":[{"org.freedesktop.appearance":{"color-scheme":{"type":"u","data":2}}}]}'
	END
	chmod +x "$dir"/bin/*
	python3 - crates/ztt/src/speech.s16 "$dir/speech" <<-'END'
		import array, sys
		speech = array.array("h", open(sys.argv[1], "rb").read())
		array.array("f", (x / 32768 for x in speech)).tofile(open(sys.argv[2], "wb"))
	END

	# Every character, and words that Chrome lost letters of with other tools.
	every=$(printf '%b' "$(printf '\\x%x' {33..126})")
	wanted="Quick test: jumpy boxes, eerie queue $every"
	{
		printf 'model = "small"\ndevice = "%s"\n[replacements]\n"mr. quilter" = ' "${DEVICE:-cpu}"
		jq -n --arg text "$wanted" '$text'
	} >"$dir/config/ztt/config.toml"
	# The other two must not fire, although super is held while e and q are typed.
	cat >"$dir/config/sxhkd/sxhkdrc" <<-END
		super + d
		    ztt start
		super + @d
		    ztt stop
		ctrl + space
		    ztt start
		ctrl + @space
		    ztt stop
		super + {e,q}
		    echo {e,q} >>$dir/fired
	END
	cat >"$dir/init" <<-END
		#!/bin/sh
		echo "\$WAYLAND_DISPLAY \$DISPLAY" >$dir/display
		exec zbspwm
	END
	chmod +x "$dir/init"

	unset DISPLAY WAYLAND_DISPLAY
	export PATH=$dir/bin:$PATH SHELL=/bin/sh XDG_RUNTIME_DIR=$dir
	export XDG_CONFIG_HOME=$dir/config XDG_DATA_HOME=$dir/data
	export DBUS_SESSION_BUS_ADDRESS=disabled:
	WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
		river -c "$dir/init" >"$dir/river.log" 2>&1 &
	until_true 'test -s "$dir/display"' || fail "river did not start"
	read -r WAYLAND_DISPLAY DISPLAY <"$dir/display"
	export WAYLAND_DISPLAY DISPLAY

	ztt daemon &
	until_true '[ "$(state)" = idle ]' || fail "ztt did not start"
	"open_${window//-/_}" || fail "the window did not open: $(cat "$dir/window.log")"

	# Super stays down until the text is there.
	mkfifo "$dir/held"
	"$hold" super+d 1200 <"$dir/held" &
	held=$!
	exec 3>"$dir/held"
	until_true '[ -n "$(ztt history)" ] && [ "$(state)" = idle ]' || fail "no text"
	# Both are typed with a space behind them.
	expected="$(ztt history | sed 's/^1  //') "
	case $expected in "$wanted is "*) ;; *) fail "it heard: $expected" ;; esac
	until_true '[ "$(content)" = "$expected|" ]' || fail "typed: $(content)"
	exec 3>&-
	wait "$held"

	# Cancel it in the middle, and type it again. Then nothing is held down, such as shift.
	ztt type
	sleep 0.25
	ztt cancel
	until_true '[ "$(state)" = idle ]' || fail "it does not stop"
	ztt type
	until_true '[[ $(content) == *"$expected|" ]]' || fail "after cancel: $(content)"
	typed=$(content)
	typed=${typed%|}
	part=${typed#"$expected"}
	part=${part%"$expected"}
	[[ -n $part && $part != "$expected" && $expected == "$part"* ]] || fail "cancelled: $part"

	# Type it again from the menu, once the window has the focus back, and copy it.
	ztt pick &
	sleep 1.5
	"$hold" enter 50 </dev/null
	until_true '[ "$(content)" = "$typed$expected|" ]' || fail "picked: $(content)"
	ztt pick &
	sleep 1.5
	"$hold" alt+1 50 </dev/null
	until_true '[ "$(wl-paste --no-newline)" = "${expected% }" ]' || fail "copied: $(wl-paste)"
	[[ $(wl-paste --list-types) == *x-kde-passwordManagerHint* ]] || fail "the copy is not sensitive"

	# Two taps record without the key, and a third one ends it. One alone does nothing.
	typed=$(content)
	"$hold" ctrl+space 80 1
	until_true '[ "$(state)" = idle ]' || fail "one tap records"
	[ "$(ztt history | wc -l)" = 1 ] || fail "one tap was written down"
	# Something that locks the screen would do so after a second, but not while it records.
	printf 'general {\n}\nlistener {\ntimeout = 1\non-timeout = echo idle >>%s/idle\n}\n' "$dir" >"$dir/hypridle.conf"
	# It wants both buses, and gets one of its own.
	dbus-daemon --session --nofork --address="unix:path=$dir/bus" &
	until_true '[ -S "$dir/bus" ]' || fail "dbus-daemon did not start"
	DBUS_SESSION_BUS_ADDRESS=unix:path=$dir/bus DBUS_SYSTEM_BUS_ADDRESS=unix:path=$dir/bus \
		hypridle -c "$dir/hypridle.conf" >"$dir/hypridle.log" 2>&1 &
	until_true '[ -s "$dir/idle" ]' || fail "hypridle does not work"
	"$hold" ctrl+space 80 2
	sleep 0.5
	: >"$dir/idle"
	sleep 2.5
	[ ! -s "$dir/idle" ] || fail "the screen is idle while it records"
	[ "$(state)" = listening ] || fail "two taps do not record: $(state)"
	until_true has_bars || fail "the orb has no bars"
	is_light || fail "the orb is not light, as the desktop is"
	[ "${DEVICE:-cpu}" = cpu ] || until_true has_caption || fail "there is no text above it"
	"$hold" ctrl+space 80 1
	until_true '[ "$(content)" = "${typed%|}$expected|" ]' || fail "after two taps: $(state), $(ztt history | wc -l) in the history, $(content)"
	until_true '[ "$(state)" = idle ]' && sleep 0.2
	! has_bars || fail "the orb is still there"
	! has_caption || fail "the text is still there"
	until_true '[ -s "$dir/idle" ]' || fail "the screen never gets idle again"

	# Once each time that it was shown.
	[ "$(wc -l <"$dir/asked")" -le 10 ] || fail "asked for the theme $(wc -l <"$dir/asked") times"
	[ ! -e "/proc/$(head -n 1 "$dir/asked")" ] || fail "the first question is still there"

	[ ! -s "$dir/fired" ] || fail "hotkeys: $(tr '\n' ' ' <"$dir/fired")"
	# If they could not fire at all, that would mean nothing.
	"$hold" super+e 50 </dev/null
	until_true '[ -s "$dir/fired" ]' || fail "super + e does not work"
	[ ! -e "$dir/notifications" ] || fail "$(cat "$dir/notifications")"
	echo "ok    $window"
)

until_true() {
	for _ in {1..150}; do
		eval "$1" && return
		sleep 0.1
	done
	return 1
}
fail() {
	echo "FAIL  $window: $1"
	exit 1
}
# These are for a screen of 1280 x 720. The darkest and brightest green in a part of it.
greens() {
	grim -g "$1" -t ppm - | tail -n +4 | od -An -v -tu1 -w3 |
		awk 'NR == 1 { low = $2 } { if ($2 < low) low = $2; if ($2 > high) high = $2 } END { print low, high }'
}
# Bright next to dark, which neither an empty window nor a dim pill has.
has_both() {
	read -r low high < <(greens "$1")
	[ -n "$low" ] || fail "grim does not work"
	[ "$low" -lt 90 ] && [ "$high" -gt 200 ]
}
has_bars() { has_both "600,672 80x12"; }
# Above the bars, where the pill has nothing.
is_light() {
	read -r low _ < <(greens "620,664 40x3")
	[ "$low" -gt 200 ]
}
has_caption() { has_both "560,628 160x32"; }
state() { ztt status 2>/dev/null | jq -r .state; }

open_ghostty() {
	ghostty --gtk-single-instance=false --confirm-close-surface=false \
		-e sh -c "stty -icanon -echo; exec cat >$dir/typed" >"$dir/window.log" 2>&1 &
	content() { cat "$dir/typed" && echo "|"; }
	until_true 'test -e "$dir/typed"' && sleep 1
}
open_chrome() {
	cat >"$dir/page.html" <<-'END'
		<title>-</title><textarea id=box autofocus></textarea><script>
		let other = []
		box.onkeydown = e => { if (e.key.length > 1 && !["Shift", "Meta", "Control"].includes(e.key)) other.push(e.key); show() }
		box.oninput = show
		function show() { document.title = JSON.stringify(box.value + other.join()) }
		</script>
	END
	port=$((20000 + RANDOM % 20000))
	google-chrome-stable --user-data-dir="$dir/chrome" --no-first-run --disable-gpu \
		--ozone-platform="${1:-wayland}" --remote-debugging-port="$port" \
		"file://$dir/page.html" >"$dir/window.log" 2>&1 &
	title() {
		curl -s "localhost:$port/json" |
			jq -r '.[] | select(.type == "page" and (.url | endswith("/page.html"))).title'
	}
	# Chrome reports it as HTML. The | keeps line breaks at the end.
	content() { title | python3 -c 'import html, json, sys; print(json.loads(html.unescape(sys.stdin.read())) + "|")' 2>/dev/null; }
	until_true '[ "$(title)" = - ]' && sleep 2
}
open_chrome_x11() { open_chrome x11; }

pids=()
for window in "${windows[@]}"; do
	one "$window" &
	pids+=("$!")
done
failed=0
for pid in "${pids[@]}"; do wait "$pid" || failed=1; done
exit "$failed"
