#!/usr/bin/env bash
# Screenshots of TyDE without a screen: the app runs on a virtual X display of its own (Xvfb,
# with openbox so the window is placed and undecorated), drawn by Mesa's software Vulkan
# (lavapipe), and ImageMagick's `import` grabs the window. Nothing reaches the desktop, so it
# can run in the background and several runs can go at once on different displays. The method
# is weep's `tools/fleet-probe/xprobe.py`, cut down.
#
#   tools/shot.sh SHOTS [-- TYDE_ARGS...]
#
# SHOTS is a comma list of SECONDS:FILE, each taken that many seconds after the app starts;
# the app is stopped after the last. Input goes in through TYDE_PROBE (crates/tyde/src/probe.rs),
# which starts 1.5 s after the window opens. Example:
#
#   TYDE_PROBE='wait:3000,ctrl-3' tools/shot.sh '6:/tmp/source.png,11:/tmp/page.png' \
#       -- docs/tyde-demo --mode source
#
# Run it from a plain shell (not inside nix-shell): it builds the debug app in the repo's
# nix-shell, and takes Xvfb, openbox, xdotool and ImageMagick from nixpkgs. On a system
# with those on PATH and no nix-shell it uses them as they are.
#
# SHOT_DISPLAY (default 93) is the X display; SHOT_SCALE (default 1) the device pixels per
# logical pixel, given to gpui as GPUI_X11_SCALE_FACTOR; TYDE_EXE a prebuilt binary to run
# instead of building one. The app's output is in $SHOT_LOG (default: a temporary file whose
# path is printed).
set -euo pipefail

if [ $# -lt 1 ]; then
    sed -n '2,/^set -e/p' "$0" | sed '$d; s/^# \{0,1\}//'
    exit 2
fi
shots=$1
shift
[ "${1:-}" = "--" ] && shift

repo=$(cd "$(dirname "$0")/.." && pwd)
display=${SHOT_DISPLAY:-93}
scale=${SHOT_SCALE:-1}
log=${SHOT_LOG:-$(mktemp -t tyde-shot-XXXXXX.log)}
lavapipe=/run/opengl-driver/share/vulkan/icd.d/lvp_icd.x86_64.json

in_nix() {
    if command -v nix-shell >/dev/null 2>&1 && [ -z "${IN_NIX_SHELL:-}" ]; then
        (cd "$repo" && exec nix-shell --run "exec $1")
    else
        (cd "$repo" && exec sh -c "exec $1")
    fi
}

# The X tools, from nixpkgs when they are not on PATH.
if ! command -v Xvfb >/dev/null || ! command -v openbox >/dev/null \
    || ! command -v xdotool >/dev/null || ! command -v import >/dev/null; then
    tools=$(nix-shell -p xvfb openbox xdotool imagemagick --run \
        'for t in Xvfb openbox xdotool import; do dirname "$(command -v $t)"; done' | tail -4 | paste -sd:)
    PATH=$tools:$PATH
fi

if [ -n "${TYDE_EXE:-}" ]; then
    exe=$TYDE_EXE
else
    in_nix 'cargo build -q -p tyde'
    exe=$repo/target/debug/tyde
fi

if [ -e "/tmp/.X11-unix/X$display" ]; then
    echo "shot.sh: display :$display is in use; set SHOT_DISPLAY to another number" >&2
    exit 1
fi

work=$(mktemp -d -t tyde-shot-XXXXXX)
pids=()
cleanup() {
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    rm -rf "$work"
}
trap cleanup EXIT

width=$(awk "BEGIN { print int(1920 * $scale) }")
height=$(awk "BEGIN { print int(1200 * $scale) }")
Xvfb ":$display" -screen 0 "${width}x${height}x24" -nolisten tcp >"$work/xvfb.log" 2>&1 &
pids+=($!)
for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$display" ] && break; sleep 0.1; done

cat >"$work/openbox.xml" <<'EOF'
<?xml version="1.0"?>
<openbox_config xmlns="http://openbox.org/3.4/rc">
<applications><application class="*"><decor>no</decor>
<position force="yes"><x>0</x><y>0</y></position></application></applications>
</openbox_config>
EOF
DISPLAY=":$display" openbox --config-file "$work/openbox.xml" --sm-disable >"$work/openbox.log" 2>&1 &
pids+=($!)
sleep 0.5

# The app's own environment: the virtual display only, no Wayland, software Vulkan.
in_nix "env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET DISPLAY=:$display XDG_SESSION_TYPE=x11 \
    GPUI_X11_SCALE_FACTOR=$scale \
    $( [ -e $lavapipe ] && echo VK_DRIVER_FILES=$lavapipe VK_ICD_FILENAMES=$lavapipe ) \
    $(printf '%q ' "$exe" "$@")" >"$log" 2>&1 &
pids+=($!)
start=$(date +%s.%N)

IFS=',' read -ra list <<<"$shots"
for shot in "${list[@]}"; do
    at=${shot%%:*}
    out=${shot#*:}
    now=$(date +%s.%N)
    wait_for=$(awk "BEGIN { d = $start + $at - $now; print (d > 0 ? d : 0) }")
    sleep "$wait_for"
    window=$(DISPLAY=":$display" xdotool search --name 'TyDE' 2>/dev/null | head -1 || true)
    if [ -z "$window" ]; then
        echo "shot.sh: no TyDE window at ${at}s; the app's output is in $log" >&2
        exit 1
    fi
    import -display ":$display" -window "$window" "$out"
    echo "$out"
done
echo "log: $log"
