#!/usr/bin/env bash
# Runs a command while the example hub runs, with what it prints as variables: `with-example-hub.sh <command…>`.
set -euo pipefail

said=$(mktemp)
"${CARGO_TARGET_DIR:-target}/debug/huxflux-example" --empty --away --listen 127.0.0.1:0 > "$said" &
hub=$!
trap 'kill -INT "$hub"; wait "$hub" || true; rm -f "$said"' EXIT
for _ in $(seq 300); do
  if grep -q "^End it" "$said"; then break; fi
  sleep 0.1
done
variables=$(grep "^export " "$said")
eval "$variables"
"$@"
