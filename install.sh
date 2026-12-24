#!/usr/bin/env bash
# Installs launch control for Pengvin, or updates it:
#   curl -fsSL https://raw.githubusercontent.com/OGShotz/pengvin-launch-control/main/install.sh | bash
# Another mods folder:   ... | bash -s -- /path/to/mods
# Take it off again:     ... | bash -s -- --remove
# It asks for no password and changes nothing outside your own folders.
set -euo pipefail

TAG=v2.0.0
FILE=pengvin-launch-control.tar.gz
SUM=32093cd7c2fad9b783e656f9a6d5b2afbe71c2aea2be05a857c7d4f3a534a690
FROM=${LAUNCHCONTROL_FROM:-https://github.com/OGShotz/pengvin-launch-control/releases/download/$TAG}

get() { # from, to, checksum
  if command -v curl > /dev/null; then
    curl -fL --retry 3 -sS -o "$2" "$1" || stop "the download failed. Check your internet and try again."
  elif command -v wget > /dev/null; then
    wget -q -O "$2" "$1" || stop "the download failed. Check your internet and try again."
  else
    stop "it needs curl or wget."
  fi
  printf '%s  %s\n' "$3" "$2" | sha256sum -c --status - || stop "the download is damaged. Try again."
}

say() { printf '%s\n' "$*"; }
stop() { printf '\nNot installed: %s\n' "$*" >&2; exit 1; }

# A folder of Pengvin's: the variable if it holds a whole path, else the usual place.
place() { case ${1:-} in /*) printf '%s' "$1/PengVIn" ;; *) printf '%s' "$HOME/$2/PengVIn" ;; esac; }

# Every value of one setting in Pengvin's config.toml, as "section<TAB>value".
setting() { # section key
  [ -f "$config" ] || return 0
  awk -v section="$1" -v key="$2" '
    /^[ \t]*\[/ { s = $0; sub(/^[ \t]*\[+[ \t]*/, "", s); sub(/[ \t]*\].*$/, "", s); next }
    /^[ \t]*[A-Za-z_"]/ {
      at = index($0, "="); if (!at) next
      k = substr($0, 1, at - 1); v = substr($0, at + 1)
      gsub(/[ \t"]/, "", k); sub(/^[ \t]*/, "", v)
      full = (s == "" ? k : s "." k); want = section "." key
      if (full != want && substr(full, length(full) - length(want)) != "." want) next
      q = substr(v, 1, 1); if (q != "\"" && q != "\047") next
      v = substr(v, 2); end = index(v, q); if (!end) next
      print (full == want ? "" : full) "\t" substr(v, 1, end - 1)
    }' "$config"
}
whole() { case $1 in "~/"*) printf '%s' "$HOME/${1#\~/}" ;; *) printf '%s' "$1" ;; esac; }

# Switches the mod on or off as the Mods page does, and leaves everything else in the file as it is.
switch() { # state.toml true|false
  local new; new=$(mktemp "$1.XXXXXX")
  awk -v on="$2" '
    function put() { if (!done) { print "launchcontrol = " on; done = 1 } }
    /^[ \t]*\[/ { if (inside) put(); inside = ($0 ~ /^[ \t]*\[[ \t]*enabled[ \t]*\]/); if (inside) seen = 1 }
    inside && /^[ \t]*"?launchcontrol"?[ \t]*=/ { put(); next }
    { print }
    END { if (inside) put(); if (!seen) { print "[enabled]"; put() } }' "$1" > "$new"
  mv -f "$new" "$1"
}

in_use() { # whether a running game has it loaded
  local m; for m in /proc/[0-9]*/maps; do
    if grep -qsF '/launchcontrol/liblaunchcontrol.so' "$m" 2>/dev/null; then return 0; fi
  done; return 1
}

main() {
  [ "$(uname -s)" = Linux ] || stop "this line is for Linux."
  [ "$(uname -m)" = x86_64 ] || stop "this needs a 64-bit Intel or AMD processor."
  [ "$(id -u)" != 0 ] || stop "run it as yourself, without sudo."
  local t; for t in tar sha256sum awk grep mktemp find df; do command -v "$t" > /dev/null || stop "the program $t is missing."; done

  local data config mods="" remove=""
  data=$(place "${XDG_DATA_HOME:-}" .local/share)
  config=$(place "${XDG_CONFIG_HOME:-}" .config)/config.toml
  while [ $# -gt 0 ]; do
    case $1 in
      --remove) remove=1 ;;
      -*) stop "I don't know $1." ;;
      *) mods=$(whole "$1"); case $mods in /*) ;; *) mods=$PWD/$mods ;; esac ;;
    esac
    shift
  done

  if [ -z "$mods" ]; then
    mods=$(setting title mods | awk -F '\t' '$1 == "" { v = $2 } END { print v }')
    if [ -n "$mods" ]; then
      mods=$(whole "$mods")
    else
      [ -d "$data" ] || [ -f "$config" ] || stop "I can't find Pengvin here. Start it once and try again, or name your mods folder:
  curl -fsSL https://raw.githubusercontent.com/OGShotz/pengvin-launch-control/main/install.sh | bash -s -- /path/to/mods"
      mods=$data/mods
    fi
  fi
  case $mods in /*) ;; *) stop "the mods folder in $config isn't a whole path: $mods" ;; esac
  local state=$mods/.pengvin/state.toml
  in_use && stop "the game is running with launch control. Close it and try again."

  if [ -n "$remove" ]; then
    [ -f "$mods/launchcontrol/mod.toml" ] || stop "Launch control isn't in $mods, so there is nothing to remove."
    rm -rf -- "$mods/launchcontrol"
    [ ! -f "$state" ] || switch "$state" false
    say "Launch control is removed from $mods."
    return
  fi

  local glibc; glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{ print $2 }') || true
  if [ -n "$glibc" ] && [ "$(printf '%s\n' 2.35 "$glibc" | sort -V | head -1)" != 2.35 ]; then
    stop "your Linux is too old (glibc $glibc, it needs 2.35)."
  fi

  mkdir -p -- "$mods/.pengvin" || stop "I can't write in $mods."
  # Everything is made ready beside its place, on the same disk, so that a half one is never there.
  new=$(mktemp -d "$mods/.launchcontrol-XXXXXX")
  trap 'rm -rf -- "$new"' EXIT
  say "Getting launch control for Pengvin..."
  get "$FROM/$FILE" "$new/$FILE" "$SUM"
  tar -xzf "$new/$FILE" -C "$new" || stop "unpacking failed. Is the disk full?"
  [ -f "$new/launchcontrol/mod.toml" ] && [ -f "$new/launchcontrol/liblaunchcontrol.so" ] || stop "the download isn't what it should be."
  if [ -e "$mods/launchcontrol" ]; then
    [ -f "$mods/launchcontrol/mod.toml" ] || stop "$mods/launchcontrol is there already and isn't this mod. Move it away first."
    mv -- "$mods/launchcontrol" "$new/old"
  fi
  if ! mv -- "$new/launchcontrol" "$mods/launchcontrol"; then
    [ ! -e "$new/old" ] || mv -- "$new/old" "$mods/launchcontrol"
    stop "I couldn't put it in $mods."
  fi

  # Pengvin takes over the mods of its older versions as long as there's no state.toml: with others there, it stays so.
  local others on=1
  others=$(find "$mods" -mindepth 1 -maxdepth 1 ! -name '.*' ! -name launchcontrol -print -quit)
  if [ -f "$state" ]; then
    switch "$state" true
  elif [ -z "$others" ]; then
    printf '[enabled]\nlaunchcontrol = true\n' > "$state"
  else
    on=""
  fi

  say ""
  say "Launch control is installed in $mods"
  if [ -n "$on" ]; then
    say "It is switched on. Start the game and drive."
  else
    say "Now open the Pengvin Launcher, go to Mods and switch Launch Control on. Then start the game and drive."
  fi
  say "Stopped in a car: hold the handbrake, brake and gas for a moment. The revs lock, and the brake can be let go."
  say "D-pad right and left (or the arrow keys) set the rpm. Let go of the handbrake to launch."
  if setting title mods | awk -F '\t' '$1 != "" { found = 1 } END { exit !found }'; then
    say "Some of your Pengvin profiles have a mods folder of their own. For those, run this again with that folder at the end."
  fi
}

new=""
main "$@"
