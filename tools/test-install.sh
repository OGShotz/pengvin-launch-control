#!/usr/bin/env bash
# Tries install.sh in made-up homes.
set -uo pipefail
script=$(realpath "$(dirname "$0")/../install.sh")
room=$(mktemp -d); trap 'rm -rf "$room"' EXIT
unset XDG_DATA_HOME XDG_CONFIG_HOME
bad=0
ok() { if eval "$2"; then echo "ok    $1"; else echo "WRONG $1"; tail -20 "$out" | tr '\r' '\n' | tail -20 | sed 's/^/      /'; bad=1; fi; }
home() { export HOME="$room/$1 home"; out=$room/$1.txt; data=$HOME/.local/share/PengVIn; conf=$HOME/.config/PengVIn; mkdir -p "$HOME"; cd "$HOME" || exit 1; }
run() { bash -s -- "$@" < "$script" > "$out" 2>&1; }
put() { mkdir -p "$(dirname "$1")"; printf '%b' "$2" > "$1"; }

home none
ok "without Pengvin it stops" '! run && grep -q "find Pengvin" "$out" && [ -z "$(ls -A "$HOME")" ]'

home plain; mkdir -p "$data"; at=$data/mods/launchcontrol
ok "fresh" run
ok "  the mod is there" '[ -f "$at/mod.toml" ] && [ -f "$at/liblaunchcontrol.so" ]'
ok "  it is on" '[ "$(cat "$data/mods/.pengvin/state.toml")" = "$(printf "[enabled]\nlaunchcontrol = true")" ]'
ok "  nothing is left over" '[ -z "$(find "$data/mods" -maxdepth 1 -name ".launchcontrol-*")" ]'
ok "  the mod can be loaded" '! ldd "$at/liblaunchcontrol.so" | grep -q "not found"'
printf '[enabled]\nalpha = true\nlaunchcontrol = false\nduomp = true\n' > "$data/mods/.pengvin/state.toml"; echo old > "$at/extra"
ok "again, over an older one" 'run && [ ! -e "$at/extra" ] && [ -f "$at/liblaunchcontrol.so" ]'
ok "  only its own switch changes" '[ "$(cat "$data/mods/.pengvin/state.toml")" = "$(printf "[enabled]\nalpha = true\nlaunchcontrol = true\nduomp = true")" ]'
ok "removing" 'run --remove && [ ! -e "$at" ] && grep -q "launchcontrol = false" "$data/mods/.pengvin/state.toml" && grep -q "duomp = true" "$data/mods/.pengvin/state.toml"'
ok "removing twice stops" '! run --remove'

home beside; put "$conf/config.toml" '[title]\nmods = "~/my mods"\n'; put "$HOME/my mods/duomp/mod.toml" x; put "$HOME/my mods/.pengvin/state.toml" '[enabled]\nduomp = true\n'
ok "beside Duomp, in the folder from the settings" 'run && [ -f "$HOME/my mods/launchcontrol/mod.toml" ] && [ "$(cat "$HOME/my mods/duomp/mod.toml")" = x ] && [ "$(cat "$HOME/my mods/.pengvin/state.toml")" = "$(printf "[enabled]\nduomp = true\nlaunchcontrol = true")" ]'

home stranger; put "$data/mods/launchcontrol/notes" mine
ok "somebody else's folder is left alone" '! run && [ "$(cat "$data/mods/launchcontrol/notes")" = mine ] && [ -z "$(find "$data/mods" -maxdepth 1 -name ".launchcontrol-*")" ]'

home broken; mkdir -p "$data" "$room/wrong"; echo nonsense > "$room/wrong/pengvin-launch-control.tar.gz"
ok "a damaged download" '! LAUNCHCONTROL_FROM="file://$room/wrong" run && grep -q damaged "$out" && [ ! -e "$data/mods/launchcontrol" ]'
exit $bad
