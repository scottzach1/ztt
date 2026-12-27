#!/usr/bin/env bash
# Draws the banner of the README, and the picture that GitHub shows with links to the
# repository, which has to be uploaded in its settings. Usage: dev/demo/banner.sh
# Needs Chrome and ffmpeg.
set -euo pipefail
cd "$(dirname "$0")/../.."

profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
draw() {
	google-chrome-stable --headless --user-data-dir="$profile" --hide-scrollbars \
		--force-device-scale-factor="$3" --window-size="$2" \
		--screenshot="$PWD/docs/media/$1.png" "file://$PWD/dev/demo/banner.html" 2>/dev/null
}
draw banner 1280,360 2
draw social 1280,640 1
# A sixth of the size, without a difference to see.
ffmpeg -v error -y -i docs/media/banner.png -c:v libwebp -quality 92 docs/media/banner.webp
rm docs/media/banner.png
