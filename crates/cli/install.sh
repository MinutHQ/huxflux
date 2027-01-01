#!/bin/sh
# Installs Huxflux for the user who runs it, and updates or repairs it when run again:
#   curl -fsSL https://github.com/MinutHQ/huxflux/releases/download/server-stable/install.sh | sh
# Options go after `sh -s --`, such as --beta, --yes or --no-start. `huxflux uninstall` takes it off again.
set -eu

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

# In a function, so nothing runs if only half of this file arrives.
main() {
  place=${HUXFLUX_RELEASES:-https://github.com/MinutHQ/huxflux/releases/download}
  channel=stable
  for option in "$@"; do
    if [ "$option" = --beta ]; then channel=beta; fi
  done

  system=$(uname -s) processor=$(uname -m)
  case $system in
    Darwin) system=macos ;;
    Linux) system=linux ;;
    *) fail "Huxflux isn't built for $system yet." ;;
  esac
  case $processor in
    arm64 | aarch64) processor=aarch64 ;;
    x86_64 | amd64) processor=x86_64 ;;
    *) fail "Huxflux isn't built for $processor processors yet." ;;
  esac
  # A terminal that runs for another processor says what it is itself.
  if [ "$system $processor" = "macos x86_64" ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then
    processor=aarch64
  fi
  if command -v sha256sum >/dev/null; then sum=sha256sum; else sum='shasum -a 256'; fi

  folder=$(mktemp -d)
  trap 'rm -rf "$folder"' EXIT
  trap 'exit 1' HUP INT TERM

  from=${place%/}/server-$channel
  curl -fsSL "$from/release.json" -o "$folder/release.json" ||
    fail "There is no $channel version to install, or this computer can't reach $from."
  described=$(tr -d '\n' <"$folder/release.json" | sed -n "s/.*\"$system-$processor\": *{\([^}]*\)}.*/\1/p")
  url=$(printf '%s' "$described" | sed -n 's/.*"url": *"\([^"]*\)".*/\1/p')
  hash=$(printf '%s' "$described" | sed -n 's/.*"sha256": *"\([^"]*\)".*/\1/p')
  [ -n "$url" ] || fail "This version isn't built for this kind of computer ($system-$processor)."
  case $url in *://*) ;; *) url=$from/$url ;; esac

  echo "Downloading Huxflux…"
  curl -fL --progress-bar "$url" -o "$folder/huxflux.tar.gz" || fail "The download didn't finish. Try again."
  [ "$($sum "$folder/huxflux.tar.gz" | cut -d ' ' -f 1)" = "$hash" ] ||
    fail "What was downloaded isn't what was released, so it is not used. Try again."
  mkdir "$folder/new"
  tar -xzf "$folder/huxflux.tar.gz" -C "$folder/new"

  # The program checks the signature too. It asks in the terminal, because this script is the standard input.
  if (: </dev/tty) 2>/dev/null; then
    "$folder/new/huxflux" install --archive "$folder/huxflux.tar.gz" "$@" </dev/tty
  else
    "$folder/new/huxflux" install --archive "$folder/huxflux.tar.gz" "$@" </dev/null
  fi
}

main "$@"
