#!/usr/bin/env bash
# Runs every check that CI runs, in parallel. Usage: dev/check.sh [BASE [CHECK...]]
# BASE is the commit or branch to compare commit messages with. Without a CHECK, all run.
# The checks are called through the list below.
# shellcheck disable=SC2329
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

base=${1:-origin/main}
tools=$(dev/tools.sh) || exit 1
PATH=$tools:$PATH
# Installs the toolchain first if needed, so parallel checks do not race to.
rustc --version >/dev/null || exit 1
logs=$(mktemp -d)
trap 'rm -r "$logs"' EXIT

lint() { cargo clippy --quiet --all-targets --locked -- -D warnings; }
tests() {
	ZTT_TEST_MODEL=$(dev/model.sh) || return 1
	export ZTT_TEST_MODEL
	cargo test --quiet --locked
}
format() { cargo fmt --check; }
rules() { ast-grep test --skip-snapshot-tests && ast-grep scan; }
dependencies() { cargo-deny --locked --all-features check; }
scripts() { shellcheck dev/*.sh dev/demo/*.sh dev/hooks/*; }
workflows() { actionlint && zizmor --offline --quiet .github; }
leaks() { gitleaks git --no-banner --redact --verbose .; }
# Asks the provider whether a suspected secret works, so it sends nothing
# unless it finds one.
live_secrets() { trufflehog git "file://$PWD" --results=verified --fail --no-update --log-level=0; }
commits() {
	local commit list
	list=$(git rev-list "$base..HEAD") || return 1
	for commit in $list; do
		git log -1 --format=%B "$commit" >"$logs/message" || return 1
		dev/hooks/commit-msg "$logs/message" committed || return 1
	done
}

checks=("${@:2}")
[ $# -gt 1 ] || checks=(lint tests format rules dependencies scripts workflows leaks live_secrets commits)
for check in "${checks[@]}"; do
	declare -F "$check" >/dev/null || { echo "there is no check $check" >&2; exit 2; }
done
pids=()
for check in "${checks[@]}"; do
	"$check" >"$logs/$check" 2>&1 &
	pids+=("$!")
done
failed=0
for i in "${!checks[@]}"; do
	if wait "${pids[$i]}"; then
		echo "ok    ${checks[$i]}"
	else
		failed=1
		echo "FAIL  ${checks[$i]}"
		sed 's/^/      /' "$logs/${checks[$i]}"
	fi
done
exit "$failed"
