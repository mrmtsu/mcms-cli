#!/bin/sh
# Install the microcms executable from GitHub Releases on macOS or Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/mrmtsu/mcms-cli/main/install.sh | sh
#   ... | sh -s -- --version 0.13.0 --bin-dir "$HOME/bin"
#
# It writes one file, <bin-dir>/microcms, and never uses sudo or edits a shell
# profile. Run it again to update. Delete that file to uninstall.
set -eu

fail() {
  echo "install.sh: $*" >&2
  exit 1
}

fetch() {
  curl -fsSL --retry 2 "$1" -o "$2" || fail "Download failed: $1"
}

main() {
  # The tests replace the origin with a loopback server.
  releases=${MCMS_CLI_RELEASES_URL:-https://github.com/mrmtsu/mcms-cli/releases}
  manual=https://github.com/mrmtsu/mcms-cli/blob/main/distribution/README.md
  version=
  bin_dir=

  while [ $# -gt 0 ]; do
    case $1 in
      --version | --bin-dir)
        [ $# -ge 2 ] && [ -n "$2" ] || fail "$1 needs a value"
        if [ "$1" = --version ]; then version=${2#v}; else bin_dir=$2; fi
        shift 2
        ;;
      *) fail "Unknown option: $1 (use --version VERSION or --bin-dir DIR)" ;;
    esac
  done
  case $version in
    *[!0-9A-Za-z.-]*) fail "Invalid version: $version" ;;
  esac
  if [ -z "$bin_dir" ]; then
    [ -n "${HOME:-}" ] || fail "HOME is not set. Pass --bin-dir DIR."
    bin_dir=$HOME/.local/bin
  fi

  system=$(uname -s)
  machine=$(uname -m)
  case $system in
    Darwin)
      os=apple-darwin
      # A shell under Rosetta reports x86_64 on Apple Silicon.
      if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then machine=arm64; fi
      ;;
    Linux) os=unknown-linux-musl ;;
    *) fail "No script install for $system. See $manual" ;;
  esac
  case $machine in
    arm64 | aarch64) target=aarch64-$os ;;
    x86_64 | amd64) target=x86_64-$os ;;
    *) fail "No prebuilt executable for $system $machine. See $manual" ;;
  esac

  command -v curl >/dev/null || fail "curl is required"
  command -v tar >/dev/null || fail "tar is required"
  if command -v sha256sum >/dev/null; then
    sha256='sha256sum'
  elif command -v shasum >/dev/null; then
    sha256='shasum -a 256'
  else
    fail "sha256sum or shasum is required"
  fi

  destination=$bin_dir/microcms
  if [ -L "$destination" ] || { [ -e "$destination" ] && [ ! -f "$destination" ]; }; then
    fail "$destination is a link or not a regular file, so another tool may manage it. Remove it there or pass --bin-dir DIR."
  fi

  staged=
  work=$(mktemp -d)
  trap 'rm -rf "$work" ${staged:+"$staged"}' EXIT
  trap 'exit 1' HUP INT TERM

  # SHA256SUMS names every file, so the latest version needs no API request.
  if [ -n "$version" ]; then
    fetch "$releases/download/v$version/SHA256SUMS" "$work/SHA256SUMS"
  else
    fetch "$releases/latest/download/SHA256SUMS" "$work/SHA256SUMS"
  fi
  line=$(awk -v tail="-$target.tar.gz" '
    index($2, "mcms-cli-") == 1 && length($2) > length(tail) &&
      substr($2, length($2) - length(tail) + 1) == tail' "$work/SHA256SUMS")
  [ "$(printf '%s\n' "$line" | grep -c .)" -eq 1 ] || fail "Expected one archive for $target in SHA256SUMS"
  checksum=${line%% *}
  archive=${line##* }
  found=${archive#mcms-cli-}
  found=${found%-"$target".tar.gz}
  if [ "$found" != "${version:-$found}" ]; then fail "Release v$version lists version $found"; fi
  version=$found
  case $version in
    '' | *[!0-9A-Za-z.-]*) fail "Unexpected archive name: $archive" ;;
  esac

  echo "Downloading microcms $version ($target)" >&2
  fetch "$releases/download/v$version/$archive" "$work/archive.tar.gz"
  actual=$($sha256 "$work/archive.tar.gz")
  [ "${actual%% *}" = "$checksum" ] || fail "Checksum mismatch for $archive. Nothing was installed."
  tar -xzf "$work/archive.tar.gz" -C "$work" microcms
  if [ -L "$work/microcms" ] || [ ! -f "$work/microcms" ]; then fail "Unexpected archive content"; fi

  mkdir -p "$bin_dir"
  staged=$(mktemp "$bin_dir/.microcms.XXXXXX")
  cp "$work/microcms" "$staged"
  chmod 755 "$staged"
  reported=$("$staged" --version) || fail "The downloaded executable does not run here. Nothing was installed."
  [ "$reported" = "$version" ] || fail "Expected version $version but the executable reports $reported"
  mv -f "$staged" "$destination"
  staged=

  echo "Installed microcms $version to $destination" >&2
  selected=$(command -v microcms || true)
  if [ -z "$selected" ]; then
    echo "Add $bin_dir to PATH to run it as microcms." >&2
  elif ! [ "$selected" -ef "$destination" ]; then
    echo "Your shell runs $selected first. Remove that copy or put $bin_dir earlier in PATH." >&2
    echo "For the old npm package: npm uninstall -g @mrmtsu/mcms-cli" >&2
  fi
}

# The call is last, so a truncated download runs nothing.
main "$@"
