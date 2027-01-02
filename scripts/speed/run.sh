#!/usr/bin/env bash
# Runs the comparison where nothing can reach the internet. See README.md.
set -euo pipefail
usage="usage: run.sh <folder of today's server> <the new huxflux program> <empty work folder> <command> [options]"
[ $# -ge 4 ] || { echo "$usage" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
today=$(realpath "$1/dist/index.js")
new=$(realpath "$2")
mkdir -p "$3/programs"
work=$(realpath "$3")
shift 3

rustc --edition 2024 -O -C strip=symbols -o "$work/programs/agent" "$here/agent.rs"
# All that both servers find: today's looks for these by name, and must not reach a real one.
ln -sf "$(command -v node)" "$work/programs/node"
ln -sf agent "$work/programs/claude"
for name in npm npx gh codex gemini opencode pi headroom acli; do
  printf '#!/bin/sh\nexit 1\n' >"$work/programs/$name"
  chmod +x "$work/programs/$name"
done

user=()
[ "$(id -u)" = 0 ] || user=(--map-root-user)
# With processes of its own too, so that nothing of it can stay behind.
exec unshare "${user[@]}" --net --pid --fork --kill-child --mount-proc \
  node "$here/speed.mjs" "$today" "$new" "$work" "$@"
