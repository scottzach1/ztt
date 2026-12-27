#!/usr/bin/env bash
# Builds ztt and installs it with its service for the current user.
# Usage: dev/install.sh [--cpu], where --cpu leaves out the GPU and what is needed to build for it.
# It does not change any config, and says at the end what is left to do.
set -euo pipefail
cd "$(dirname "$0")/.."

programs=(cargo cmake c++ parec) features=()
case ${1-} in
	--cpu) ;;
	"") programs+=(glslc) features=(--features vulkan) ;;
	*) echo "Usage: dev/install.sh [--cpu]" >&2 && exit 2 ;;
esac
for program in "${programs[@]}"; do
	command -v "$program" >/dev/null || missing="${missing-} $program"
done
if [ -z "${1-}" ]; then
	[ -e /usr/include/spirv/unified1/spirv.hpp ] || missing="${missing-} spirv-headers"
	[ -e /usr/include/vulkan/vulkan.h ] || missing="${missing-} vulkan-headers"
fi
if [ -n "${missing-}" ]; then
	echo "Install these first:$missing" >&2
	exit 1
fi

cargo build --release --locked "${features[@]}" --package ztt --target-dir target
units=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
mkdir -p ~/.local/bin "$units"
install -m 755 target/release/ztt ~/.local/bin/ztt
install -m 644 dist/ztt.service "$units/ztt.service"
systemctl --user daemon-reload
# Not a new one, as that is for river to start.
systemctl --user try-restart ztt.service

cat <<'END'

ztt is installed. If you have not done so yet, see "Setting it up" in the README for
the lines in river's init, sxhkdrc and whatever locks the screen.
END
