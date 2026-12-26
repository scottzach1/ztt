#!/usr/bin/env bash
# Builds ztt for the GPU and installs it with its service for the current user.
# It does not change any config, and says at the end what is left to do.
set -euo pipefail
cd "$(dirname "$0")/.."

for program in cargo cmake glslc c++ parec; do
	command -v "$program" >/dev/null || missing="${missing-} $program"
done
[ -e /usr/include/spirv/unified1/spirv.hpp ] || missing="${missing-} spirv-headers"
[ -e /usr/include/vulkan/vulkan.h ] || missing="${missing-} vulkan-headers"
if [ -n "${missing-}" ]; then
	echo "Install these first:$missing" >&2
	exit 1
fi

cargo build --release --locked --features vulkan --package ztt --target-dir target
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
