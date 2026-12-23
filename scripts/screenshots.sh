#!/usr/bin/env bash
# scripts/screenshots.sh — deterministic headless screenshots for the README/docs.
#
# Boots a throwaway X server (Xvfb), runs the demo overlay against it, captures
# the root window with ImageMagick, and tears everything down again. No GPU and
# no game client required: llvmpipe (mesa) does the OpenGL work.
#
# usage:
#   scripts/screenshots.sh              # build + capture price-check, crafting, cli
#   scripts/screenshots.sh --skip-build # reuse target/release/exilium as-is
#   scripts/screenshots.sh --help
#
# outputs (docs/screenshots/):
#   price-check.png   `exilium demo`
#   crafting.png      `exilium demo --crafting`
#   cli.png           `exilium --help` + `exilium methods`, rendered as text
#
# env:
#   EXILIUM_DISPLAY      X display to use            (default :99)
#   EXILIUM_SCREEN       Xvfb screen geometry        (default 1600x1000x24)
#   EXILIUM_WAIT_SECS    seconds to wait for a window (default 30)
#   EXILIUM_SETTLE_SECS  seconds to let the UI draw before capture (default 2)
#   EXILIUM_FONT         font for cli.png            (default DejaVu-Sans-Mono)
#
# Requirements: Xvfb, xdotool, ImageMagick (import/convert), mesa llvmpipe
# (Debian: libgl1-mesa-dri), DejaVu fonts. Safe to re-run: it overwrites the
# PNGs, reuses a healthy :99 if one is already up, and always reaps its own
# processes (trap).
set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=${REPO_ROOT:-$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)}
OUT_DIR="$REPO_ROOT/docs/screenshots"
BIN="$REPO_ROOT/target/release/exilium"

XDISPLAY=${EXILIUM_DISPLAY:-:99}
SCREEN=${EXILIUM_SCREEN:-1600x1000x24}
WAIT_SECS=${EXILIUM_WAIT_SECS:-30}
SETTLE_SECS=${EXILIUM_SETTLE_SECS:-2}
FONT=${EXILIUM_FONT:-DejaVu-Sans-Mono}
WINDOW_NAME="Exilium"

SKIP_BUILD=0
LOG_DIR="${TMPDIR:-/tmp}/exilium-screenshots.$$"

APP_PID=""
XVFB_PID=""
STARTED_XVFB=0
CLI_TXT=""
RENDERED_WITH=""
FAILURES=0

say() { printf '%s\n' "$*"; }
note() { printf '  · %s\n' "$*"; }
ok() { printf '  ✓ %s\n' "$*"; }
warn() { printf '  ! %s\n' "$*" >&2; }
die() {
  printf 'screenshots: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
screenshots — headless capture of the exilium demo overlay

usage:
  scripts/screenshots.sh              # build + capture price-check, crafting, cli
  scripts/screenshots.sh --skip-build # reuse target/release/exilium as-is
  scripts/screenshots.sh --help

outputs: docs/screenshots/{price-check,crafting,cli}.png
env    : EXILIUM_DISPLAY, EXILIUM_SCREEN, EXILIUM_WAIT_SECS, EXILIUM_SETTLE_SECS, EXILIUM_FONT
EOF
}

# ── process hygiene ──────────────────────────────────────────────────────────

kill_tree() {
  local pid=$1 kids k
  kids=$(pgrep -P "$pid" 2>/dev/null || true)
  for k in $kids; do
    kill_tree "$k"
  done
  kill -TERM "$pid" 2>/dev/null || true
}

stop_app() {
  [ -n "$APP_PID" ] || return 0
  kill_tree "$APP_PID"
  local i
  for i in $(seq 1 40); do
    if ! kill -0 "$APP_PID" 2>/dev/null; then
      break
    fi
    sleep 0.1
  done
  kill -KILL "$APP_PID" 2>/dev/null || true
  wait "$APP_PID" 2>/dev/null || true
  APP_PID=""
}

cleanup() {
  local rc=$?
  stop_app
  if [ "$STARTED_XVFB" -eq 1 ] && [ -n "$XVFB_PID" ]; then
    kill -TERM "$XVFB_PID" 2>/dev/null || true
    wait "$XVFB_PID" 2>/dev/null || true
    rm -f "/tmp/.X${XDISPLAY#:}-lock" 2>/dev/null || true
  fi
  [ -n "$CLI_TXT" ] && rm -f -- "$CLI_TXT" 2>/dev/null
  rm -rf -- "$LOG_DIR" 2>/dev/null || true
  return "$rc"
}
trap cleanup EXIT INT TERM

# ── prerequisites ────────────────────────────────────────────────────────────

need() {
  command -v "$1" >/dev/null 2>&1 || die "missing '$1' — install it first (see docs/DISK.md)"
}

check_deps() {
  need Xvfb
  need xdotool
  need xdpyinfo
  need import
  if ! command -v convert >/dev/null 2>&1 && ! command -v magick >/dev/null 2>&1; then
    die "ImageMagick not found (need 'convert' or 'magick')"
  fi
  [ -x "$BIN" ] || die "binary missing: $BIN (drop --skip-build or build it first)"
}

# ── X server ─────────────────────────────────────────────────────────────────

start_xvfb() {
  local num=${XDISPLAY#:}
  if [ -e "/tmp/.X${num}-lock" ]; then
    if xdpyinfo -display "$XDISPLAY" >/dev/null 2>&1; then
      note "reusing the X server already running on $XDISPLAY"
      return 0
    fi
    warn "removing stale lock /tmp/.X${num}-lock"
    rm -f "/tmp/.X${num}-lock" "/tmp/.X11-unix/X${num}"
  fi

  Xvfb "$XDISPLAY" -screen 0 "$SCREEN" -nolisten tcp >"$LOG_DIR/xvfb.log" 2>&1 &
  XVFB_PID=$!
  STARTED_XVFB=1

  local i
  for i in $(seq 1 100); do
    if xdpyinfo -display "$XDISPLAY" >/dev/null 2>&1; then
      ok "Xvfb $XDISPLAY ($SCREEN)"
      return 0
    fi
    sleep 0.1
  done
  sed 's/^/      /' "$LOG_DIR/xvfb.log" >&2 2>/dev/null || true
  die "Xvfb did not come up on $XDISPLAY"
}

# ── capture ──────────────────────────────────────────────────────────────────

# Every window currently carrying the overlay title. A shared display can hold
# windows from earlier runs, so capture only ever accepts a *new* window.
window_ids() {
  xdotool search --name "$WINDOW_NAME" 2>/dev/null | sort -u || true
}

# new_window_id <known ids> -> first id not in the known set
new_window_id() {
  local known=" $1 " w
  for w in $(window_ids); do
    case "$known" in
      *" $w "*) continue ;;
    esac
    printf '%s\n' "$w"
    return 0
  done
  return 1
}

im_bin() {
  if command -v magick >/dev/null 2>&1; then
    printf 'magick'
  else
    printf 'convert'
  fi
}

# A frame without a drawn UI is uniform black; stddev ~= 0 means nothing rendered.
frame_blank() {
  local png=$1 sd
  sd=$("$(im_bin)" "$png" -format '%[fx:standard_deviation]' info: 2>/dev/null || echo 1)
  awk -v s="$sd" 'BEGIN { exit !((s + 0) < 0.002) }'
}

# capture_demo <output.png> [demo args...]
capture_demo() {
  local out=$1
  shift
  local log="$LOG_DIR/$(basename "$out" .png).log"
  local wid="" i tmp="${out}.tmp" pre="" attempt=0

  say "→ $(basename "$out") (exilium demo $*)"
  pre=$(window_ids)
  # A stale file must never masquerade as a fresh capture.
  rm -f -- "$out"

  # The app is launched through cargo exactly like a developer would; the
  # binary itself is already built, so this is a no-op rebuild.
  cargo run --release -p exilium -- demo "$@" >"$log" 2>&1 &
  APP_PID=$!

  local app=""
  for i in $(seq 1 $((WAIT_SECS * 4))); do
    # Match by the app's own pid first (cargo is the parent); X recycles window
    # ids, so "an id I have not seen" is only a fallback.
    app=$(pgrep -P "$APP_PID" 2>/dev/null | head -n 1 || true)
    wid=""
    if [ -n "$app" ]; then
      wid=$(xdotool search --name "$WINDOW_NAME" --pid "$app" 2>/dev/null | head -n 1 || true)
    fi
    if [ -z "$wid" ]; then
      wid=$(new_window_id "$pre" || true)
    fi
    if [ -n "$wid" ]; then
      break
    fi
    if ! kill -0 "$APP_PID" 2>/dev/null; then
      warn "app exited before opening a window; log:"
      sed 's/^/      /' "$log" >&2 || true
      APP_PID=""
      return 1
    fi
    sleep 0.25
  done

  if [ -z "$wid" ]; then
    warn "no window named '$WINDOW_NAME' after ${WAIT_SECS}s; log:"
    sed 's/^/      /' "$log" >&2 || true
    stop_app
    return 1
  fi

  # Wait until the window is actually mapped/viewable, then give the renderer a
  # moment to land its first frames before grabbing the root window.
  for i in $(seq 1 100); do
    if xdotool search --onlyvisible --name "$WINDOW_NAME" 2>/dev/null | grep -qx "$wid"; then
      break
    fi
    sleep 0.1
  done
  sleep "$SETTLE_SECS"

  # Retry until the frame is not uniform black: the first paint can lose the
  # race against a slow llvmpipe start.
  while [ "$attempt" -lt 10 ]; do
    attempt=$((attempt + 1))
    rm -f -- "$tmp"
    if ! import -window root "png:$tmp" 2>"$LOG_DIR/import.log"; then
      warn "import failed: $(cat "$LOG_DIR/import.log" 2>/dev/null || true)"
      stop_app
      rm -f -- "$tmp"
      return 1
    fi
    if [ -s "$tmp" ] && ! frame_blank "$tmp"; then
      break
    fi
    note "frame still blank (attempt $attempt/10) — waiting for the UI"
    sleep 1
  done
  stop_app

  if [ ! -s "$tmp" ]; then
    warn "capture produced no data"
    rm -f -- "$tmp"
    return 1
  fi
  if frame_blank "$tmp"; then
    warn "captured a blank frame — the overlay never drew"
    rm -f -- "$tmp"
    return 1
  fi
  mv -f -- "$tmp" "$out"
  ok "$out ($(du -h -- "$out" | cut -f1))"
  return 0
}

# render_chunk <chunk.txt> <out.png> — one ImageMagick invocation, with the
# `@file` policy workarounds in order of preference.
render_chunk() {
  local txt=$1 out=$2
  local bg="#1e1e1e" fg="#d4d4d4"
  local ims=() im
  command -v convert >/dev/null 2>&1 && ims+=(convert)
  command -v magick >/dev/null 2>&1 && ims+=(magick)
  [ "${#ims[@]}" -gt 0 ] || die "ImageMagick not found"

  for im in "${ims[@]}"; do
    # 1. label:@file (blocked by the default `@*` security policy on IM7)
    if "$im" -background "$bg" -fill "$fg" -font "$FONT" -pointsize 13 \
      label:@"$txt" PNG24:"$out" 2>/dev/null && [ -s "$out" ]; then
      RENDERED_WITH="$im label:@file"
      return 0
    fi
    # 2. pango:@file — same char limit issue, still the nicer shaper
    if "$im" -background "$bg" -fill "$fg" -font "$FONT" -pointsize 13 \
      pango:@"$txt" PNG24:"$out" 2>/dev/null && [ -s "$out" ]; then
      RENDERED_WITH="$im pango:@file"
      return 0
    fi
    # 3. label: with the text inlined as an argument (no @file indirection)
    if "$im" -background "$bg" -fill "$fg" -font "$FONT" -pointsize 13 \
      label:"$(cat "$txt")" PNG24:"$out" 2>/dev/null && [ -s "$out" ]; then
      RENDERED_WITH="$im label:text"
      return 0
    fi
  done
  return 1
}

# render_text <in.txt> <out.png>
#
# ImageMagick's label:/pango: silently truncate long strings (~2 KB) and the
# `@file` form is refused by the default security policy, so the text is split
# into small chunks, rendered one by one, and appended vertically. The result
# is a flat, deterministic PNG24 with the same 24px gutter all around.
render_text() {
  local txt=$1 out=$2
  local bg="#1e1e1e"
  local work="$LOG_DIR/render.$$"
  local lines=${RENDER_CHUNK_LINES:-25}
  local f rendered

  rm -rf -- "$work"
  mkdir -p -- "$work"

  split -l "$lines" -d -a 3 -- "$txt" "$work/chunk-"

  local chunks=()
  for f in "$work"/chunk-*; do
    [ -e "$f" ] || continue
    rendered="$f.png"
    if ! render_chunk "$f" "$rendered"; then
      rm -rf -- "$work"
      warn "could not render text with ImageMagick"
      return 1
    fi
    chunks+=("$rendered")
  done

  if [ "${#chunks[@]}" -eq 0 ]; then
    rm -rf -- "$work"
    warn "nothing to render into $out"
    return 1
  fi

  local im
  im=$(im_bin)
  if ! "$im" "${chunks[@]}" -background "$bg" -append -bordercolor "$bg" -border 24 -strip PNG24:"$out" 2>/dev/null || [ ! -s "$out" ]; then
    rm -rf -- "$work"
    warn "could not compose $out"
    return 1
  fi

  rm -rf -- "$work"
  note "rendered with ${RENDERED_WITH:-$im} (${#chunks[@]} chunk(s))"
  return 0
}

capture_cli() {
  local out="$OUT_DIR/cli.png"
  CLI_TXT="$LOG_DIR/cli.txt"
  say "→ $(basename "$out") (exilium --help + exilium methods)"

  {
    "$BIN" --help
    echo
    "$BIN" methods
  } >"$CLI_TXT" 2>&1 || {
    warn "could not collect CLI text from $BIN"
    return 1
  }

  if ! render_text "$CLI_TXT" "$out"; then
    return 1
  fi
  ok "$out ($(du -h -- "$out" | cut -f1))"
  return 0
}

# ── main ─────────────────────────────────────────────────────────────────────

build() {
  if [ -f "$HOME/.cargo/env" ]; then
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
  fi
  command -v cargo >/dev/null 2>&1 || die "cargo not on PATH"
  say "building exilium (release)…"
  if (cd "$REPO_ROOT" && cargo build --release -p exilium); then
    ok "target/release/exilium"
  else
    die "cargo build failed"
  fi
}

main() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --skip-build) SKIP_BUILD=1 ;;
      --help | -h)
        usage
        exit 0
        ;;
      *) die "unknown option '$1' (try --help)" ;;
    esac
    shift
  done

  mkdir -p -- "$OUT_DIR"
  LOG_DIR=${LOG_DIR:-/tmp/exilium-screenshots.$$}
  mkdir -p -- "$LOG_DIR"

  [ "$SKIP_BUILD" -eq 1 ] || build
  check_deps

  export DISPLAY="$XDISPLAY"
  # Software rendering: no GPU on CI or on the owner's server.
  export LIBGL_ALWAYS_SOFTWARE=1
  export GALLIUM_DRIVER=llvmpipe
  export WINIT_UNIX_BACKEND=x11
  export RUST_BACKTRACE=1

  # Throwaway config/cache dirs: the overlay persists prefs (last method, last
  # requirement values) in $XDG_CONFIG_HOME, which would otherwise make every
  # capture depend on whatever the previous run left behind.
  export XDG_CONFIG_HOME="$LOG_DIR/xdg/config"
  export XDG_CACHE_HOME="$LOG_DIR/xdg/cache"
  mkdir -p -- "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"

  start_xvfb

  say ""
  say "capturing"
  capture_demo "$OUT_DIR/price-check.png" || FAILURES=$((FAILURES + 1))
  capture_demo "$OUT_DIR/crafting.png" --crafting || FAILURES=$((FAILURES + 1))
  capture_cli || FAILURES=$((FAILURES + 1))

  say ""
  say "── docs/screenshots ──────────────────────────────────────────────"
  local f
  for f in "$OUT_DIR"/price-check.png "$OUT_DIR"/crafting.png "$OUT_DIR"/cli.png; do
    if [ -s "$f" ]; then
      printf '  %-22s %8s  %s\n' "$(basename "$f")" "$(du -h -- "$f" | cut -f1)" "$(sha256sum "$f" | cut -c1-16)"
    else
      printf '  %-22s %8s\n' "$(basename "$f")" "MISSING"
    fi
  done
  say "──────────────────────────────────────────────────────────────────"

  if [ "$FAILURES" -gt 0 ]; then
    warn "$FAILURES capture(s) failed"
    exit 1
  fi
  ok "all screenshots captured"
}

main "$@"
