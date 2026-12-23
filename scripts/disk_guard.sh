#!/usr/bin/env bash
# scripts/disk_guard.sh — keep build artifacts inside the 14 GB disk budget.
#
# The owner's server has a hard 14 GB budget and builder agents keep leaving
# multi-GB `target/` trees behind. This guard measures every place a build can
# grow, fails when the total (or the filesystem) drifts past the budget, and
# knows how to reclaim the space again.
#
# usage:
#   scripts/disk_guard.sh              # default: --check
#   scripts/disk_guard.sh --check      # measure + report; exit 1 when over budget
#   scripts/disk_guard.sh --clean      # cargo clean, drop crates/*/target, prune stale worktrees
#   scripts/disk_guard.sh --enforce    # check, clean when over, exit 1 only if still over
#   scripts/disk_guard.sh --help
#
# env:
#   DISK_BUDGET_GB            artifact budget, GiB (default 14)
#   DISK_WARN_PCT             warn at this percentage of the budget (default 80)
#   DISK_FS_BUDGET_GB         filesystem budget, GiB (default: DISK_BUDGET_GB)
#   DISK_FS_CAPACITY_FACTOR   enforce the filesystem budget only when the mount is
#                             at most this many times the budget (default 4).
#                             Bigger shared mounts report it as INFO instead.
#   REPO_ROOT                 workspace to guard (default: parent of this script)
#   SCRATCH_DIR               where throwaway git worktrees live
#                             (default ${XDG_CACHE_HOME:-~/.cache}/x2-scratch)
#   STALE_WORKTREE_HOURS      age at which a scratch worktree counts as stale (default 24)
#   CARGO_HOME / RUSTUP_HOME  honoured if set (default ~/.cargo, ~/.rustup)
#
# exit codes: 0 within budget (or WARN), 1 over budget, 2 usage error.
set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=${REPO_ROOT:-$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)}
CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
SCRATCH_DIR=${SCRATCH_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/x2-scratch}
STALE_WORKTREE_HOURS=${STALE_WORKTREE_HOURS:-24}

DISK_BUDGET_GB=${DISK_BUDGET_GB:-14}
DISK_WARN_PCT=${DISK_WARN_PCT:-80}
DISK_FS_BUDGET_GB=${DISK_FS_BUDGET_GB:-$DISK_BUDGET_GB}
DISK_FS_CAPACITY_FACTOR=${DISK_FS_CAPACITY_FACTOR:-4}

# ── helpers ──────────────────────────────────────────────────────────────────

say() { printf '%s\n' "$*"; }
note() { printf '  · %s\n' "$*"; }
ok() { printf '  ✓ %s\n' "$*"; }
warn() { printf '  ! %s\n' "$*" >&2; }
die() {
  printf 'disk_guard: %s\n' "$*" >&2
  exit 2
}

usage() {
  cat <<'EOF'
disk_guard — build-artifact budget guard for Exiled Exchange RS

usage:
  scripts/disk_guard.sh              # default: --check
  scripts/disk_guard.sh --check      # measure + report; exit 1 when over budget
  scripts/disk_guard.sh --clean      # cargo clean, drop crates/*/target, prune stale worktrees
  scripts/disk_guard.sh --enforce    # check, clean when over, exit 1 only if still over
  scripts/disk_guard.sh --help

tracked: target/, crates/*/target/, $CARGO_HOME, $RUSTUP_HOME
budget : $DISK_BUDGET_GB GiB (default 14), warn at $DISK_WARN_PCT %

env:
  DISK_BUDGET_GB, DISK_WARN_PCT, DISK_FS_BUDGET_GB, DISK_FS_CAPACITY_FACTOR,
  REPO_ROOT, SCRATCH_DIR, STALE_WORKTREE_HOURS, CARGO_HOME, RUSTUP_HOME

exit codes: 0 within budget (or WARN), 1 over budget, 2 usage error.
EOF
}

# Rows of the measurement table: label + bytes.
row_labels=()
row_bytes=()

push_row() {
  row_labels+=("$1")
  row_bytes+=("$2")
}

# du -sb, but 0 for anything that does not exist and 0 for any failure.
bytes_of() {
  local path=$1 n=""
  if [ -n "$path" ] && [ -e "$path" ]; then
    n=$(du -sb -- "$path" 2>/dev/null | awk 'NR == 1 { print $1; exit }' || true)
  fi
  case "$n" in
    '' | *[!0-9]*) n=0 ;;
  esac
  printf '%s' "$n"
}

# GiB/MiB/KiB with two decimals for GiB so numbers line up.
human() {
  awk -v b="${1:-0}" 'BEGIN {
    if (b >= 1073741824)   printf "%.2f GB", b / 1073741824;
    else if (b >= 1048576) printf "%.1f MB", b / 1048576;
    else if (b >= 1024)    printf "%.0f KB", b / 1024;
    else                   printf "%d B", b;
  }'
}

pct_of() { # bytes, budget -> percentage with one decimal
  awk -v a="${1:-0}" -v b="${2:-0}" 'BEGIN {
    if (b <= 0) { print "0.0"; exit }
    printf "%.1f", (100 * a) / b
  }'
}

to_bytes() { # "14.5" GiB -> bytes
  awk -v g="${1:-0}" 'BEGIN { printf "%.0f", g * 1073741824 }'
}

# df -P of the repo mount: "<total> <used> <avail> <pct>" in bytes.
fs_info() {
  local out
  out=$(df -Pk -- "$REPO_ROOT" 2>/dev/null |
    awk 'NR == 2 { pct = $5; gsub(/%/, "", pct); printf "%s %s %s %s", $2 * 1024, $3 * 1024, $4 * 1024, pct }')
  [ -n "$out" ] || out="0 0 0 0"
  printf '%s\n' "$out"
}

fs_avail() { fs_info | awk '{ print $3 }'; }

# Sum of every artifact store the guard tracks.
artifacts_total() {
  local total=0 d
  total=$((total + $(bytes_of "$REPO_ROOT/target")))
  for d in "$REPO_ROOT"/crates/*/target; do
    [ -d "$d" ] || continue
    total=$((total + $(bytes_of "$d")))
  done
  total=$((total + $(bytes_of "$CARGO_HOME")))
  total=$((total + $(bytes_of "$RUSTUP_HOME")))
  printf '%s' "$total"
}

# ── check ────────────────────────────────────────────────────────────────────

STATUS=PASS
EXIT_CODE=0
TOTAL_BYTES=0
FS_TOTAL_BYTES=0
FS_USED_BYTES=0
FS_AVAIL_BYTES=0
FS_PCT=0

check() {
  [ -d "$REPO_ROOT" ] || die "repo root not found: $REPO_ROOT"

  row_labels=()
  row_bytes=()

  local budget_bytes fs_budget_bytes warn_bytes
  budget_bytes=$(to_bytes "$DISK_BUDGET_GB")
  fs_budget_bytes=$(to_bytes "$DISK_FS_BUDGET_GB")
  warn_bytes=$(awk -v b="$budget_bytes" -v p="$DISK_WARN_PCT" 'BEGIN { printf "%.0f", b * p / 100 }')

  # ── artifact stores ──
  push_row "target/ (workspace)" "$(bytes_of "$REPO_ROOT/target")"

  local crate_dirs=0 crate_total=0 d
  for d in "$REPO_ROOT"/crates/*/target; do
    [ -d "$d" ] || continue
    crate_dirs=$((crate_dirs + 1))
    crate_total=$((crate_total + $(bytes_of "$d")))
  done
  push_row "crates/*/target (${crate_dirs} dirs)" "$crate_total"

  push_row "\$CARGO_HOME ($CARGO_HOME)" "$(bytes_of "$CARGO_HOME")"
  push_row "\$RUSTUP_HOME ($RUSTUP_HOME)" "$(bytes_of "$RUSTUP_HOME")"

  TOTAL_BYTES=0
  local b
  for b in "${row_bytes[@]}"; do
    TOTAL_BYTES=$((TOTAL_BYTES + b))
  done

  # ── filesystem ──
  read -r FS_TOTAL_BYTES FS_USED_BYTES FS_AVAIL_BYTES FS_PCT <<<"$(fs_info)" || true
  : "${FS_TOTAL_BYTES:=0}" "${FS_USED_BYTES:=0}" "${FS_AVAIL_BYTES:=0}" "${FS_PCT:=0}"

  local fs_enforced=0 warn_fs_bytes
  warn_fs_bytes=$(awk -v b="$fs_budget_bytes" -v p="$DISK_WARN_PCT" 'BEGIN { printf "%.0f", b * p / 100 }')
  if [ "$FS_TOTAL_BYTES" -gt 0 ]; then
    local cap_limit
    cap_limit=$(awk -v b="$fs_budget_bytes" -v f="$DISK_FS_CAPACITY_FACTOR" 'BEGIN { printf "%.0f", b * f }')
    if [ "$FS_TOTAL_BYTES" -le "$cap_limit" ]; then
      fs_enforced=1
    fi
  fi

  # ── verdict ──
  local reason=""
  STATUS=PASS
  EXIT_CODE=0

  if [ "$TOTAL_BYTES" -gt "$budget_bytes" ]; then
    STATUS=FAIL
    reason="artifact total $(human "$TOTAL_BYTES") > budget $(human "$budget_bytes")"
  fi
  if [ "$fs_enforced" -eq 1 ] && [ "$FS_USED_BYTES" -gt "$fs_budget_bytes" ]; then
    STATUS=FAIL
    if [ -n "$reason" ]; then reason="$reason; "; fi
    reason="${reason}filesystem used $(human "$FS_USED_BYTES") > budget $(human "$fs_budget_bytes")"
  fi
  if [ "$STATUS" = PASS ]; then
    if [ "$TOTAL_BYTES" -ge "$warn_bytes" ]; then
      STATUS=WARN
      reason="artifact total is above ${DISK_WARN_PCT}% of the budget"
    elif [ "$fs_enforced" -eq 1 ] && [ "$FS_USED_BYTES" -ge "$warn_fs_bytes" ]; then
      STATUS=WARN
      reason="filesystem use is above ${DISK_WARN_PCT}% of the budget"
    fi
  fi
  if [ "$STATUS" = FAIL ]; then
    EXIT_CODE=1
  fi

  # ── report ──
  local line="──────────────────────────────────────────────────────────────────────"
  say "$line"
  say " disk_guard — Exiled Exchange RS build-artifact budget"
  say "$line"
  say " repo   : $REPO_ROOT"
  say " budget : $(human "$budget_bytes") of artifacts (warn at ${DISK_WARN_PCT}%)"
  say " mount  :"
  df -h -- "$REPO_ROOT" 2>/dev/null | sed 's/^/   /' || say "   (df failed)"
  say "$line"
  printf ' %-40s %12s %9s\n' "component" "size" "of budget"
  local i label val
  for i in "${!row_labels[@]}"; do
    label=${row_labels[$i]}
    val=${row_bytes[$i]}
    printf ' %-40s %12s %9s%%\n' "$label" "$(human "$val")" "$(pct_of "$val" "$budget_bytes")"
  done
  printf ' %-40s %12s %9s%%\n' "TOTAL ARTIFACTS" "$(human "$TOTAL_BYTES")" "$(pct_of "$TOTAL_BYTES" "$budget_bytes")"
  say "$line"
  printf ' %-40s %12s %9s%%\n' "filesystem used" "$(human "$FS_USED_BYTES")" "$FS_PCT"
  if [ "$fs_enforced" -eq 1 ]; then
    printf ' %-40s %12s\n' "filesystem budget" "$(human "$fs_budget_bytes") (enforced)"
  else
    printf ' %-40s %12s\n' "filesystem budget" "(informational: mount is $(human "$FS_TOTAL_BYTES"))"
  fi
  say "$line"

  case "$STATUS" in
    PASS)
      say " VERDICT: PASS — $(human $((budget_bytes - TOTAL_BYTES))) of artifact headroom left"
      ;;
    WARN)
      say " VERDICT: WARN — $reason"
      say "          $(human $((budget_bytes - TOTAL_BYTES))) left; run scripts/disk_guard.sh --clean when done"
      ;;
    FAIL)
      say " VERDICT: FAIL — $reason"
      say "          over by $(human $((TOTAL_BYTES - budget_bytes))) — run scripts/disk_guard.sh --clean"
      ;;
  esac
  say "$line"
}

# ── clean ────────────────────────────────────────────────────────────────────

clean() {
  local before_total before_avail after_total after_avail
  before_total=$(artifacts_total)
  before_avail=$(fs_avail)

  say "──────────────────────────────────────────────────────────────────────"
  say " disk_guard — cleaning build artifacts"
  say "──────────────────────────────────────────────────────────────────────"
  say " before: $(human "$before_total") of artifacts, $(human "$before_avail") free on the mount"

  # 1. workspace target/ via cargo clean (falls back to rm -rf).
  if [ -f "$REPO_ROOT/Cargo.toml" ]; then
    if [ -f "$CARGO_HOME/env" ]; then
      # shellcheck disable=SC1090
      . "$CARGO_HOME/env"
    fi
    if command -v cargo >/dev/null 2>&1; then
      if (cd "$REPO_ROOT" && cargo clean); then
        ok "cargo clean in $REPO_ROOT"
      else
        warn "cargo clean failed; removing target/ directly"
        rm -rf -- "$REPO_ROOT/target"
      fi
    else
      warn "cargo not on PATH; removing target/ directly"
      rm -rf -- "$REPO_ROOT/target"
    fi
  else
    rm -rf -- "$REPO_ROOT/target"
  fi

  # 2. crate-local target dirs (left behind by builds run from inside a crate).
  local d n=0
  for d in "$REPO_ROOT"/crates/*/target; do
    [ -d "$d" ] || continue
    rm -rf -- "$d"
    n=$((n + 1))
    ok "removed ${d#"$REPO_ROOT"/}"
  done
  if [ "$n" -eq 0 ]; then
    note "no crates/*/target dirs to remove"
  fi

  # 3. stale git worktrees under the scratch dir.
  prune_worktrees

  after_total=$(artifacts_total)
  after_avail=$(fs_avail)

  say "──────────────────────────────────────────────────────────────────────"
  say " after : $(human "$after_total") of artifacts, $(human "$after_avail") free on the mount"
  say " freed : $(human $((before_total > after_total ? before_total - after_total : 0))) of artifacts" \
    "($(human $((after_avail > before_avail ? after_avail - before_avail : 0))) more free space)"
  say "──────────────────────────────────────────────────────────────────────"
}

prune_worktrees() {
  # Drop registry entries whose directory is already gone.
  if command -v git >/dev/null 2>&1 && [ -e "$REPO_ROOT/.git" ]; then
    (cd "$REPO_ROOT" && git worktree prune) 2>/dev/null || true
  fi

  if [ ! -d "$SCRATCH_DIR" ]; then
    note "scratch dir $SCRATCH_DIR: absent, nothing to prune"
    return 0
  fi

  local cut=$((STALE_WORKTREE_HOURS * 60))
  local removed=0 freed=0 d size
  while IFS= read -r -d '' d; do
    size=$(bytes_of "$d")
    if ! rm -rf -- "$d"; then
      warn "could not remove $d"
      continue
    fi
    removed=$((removed + 1))
    freed=$((freed + size))
    ok "removed stale worktree $d ($(human "$size"))"
  done < <(find "$SCRATCH_DIR" -mindepth 1 -maxdepth 1 -type d -mmin +"$cut" -print0 2>/dev/null || true)

  if [ "$removed" -eq 0 ]; then
    note "no stale worktrees under $SCRATCH_DIR (older than ${STALE_WORKTREE_HOURS}h)"
  else
    note "pruned $removed stale worktree(s), $(human "$freed")"
    if command -v git >/dev/null 2>&1 && [ -e "$REPO_ROOT/.git" ]; then
      (cd "$REPO_ROOT" && git worktree prune) 2>/dev/null || true
    fi
  fi
}

# ── entry points ─────────────────────────────────────────────────────────────

do_enforce() {
  check
  if [ "$STATUS" = FAIL ]; then
    say ""
    say " over budget — cleaning"
    say ""
    clean
    check
    if [ "$STATUS" = FAIL ]; then
      say "disk_guard: still over budget after cleaning" >&2
      exit 1
    fi
  else
    say " within budget — nothing to clean"
  fi
  exit 0
}

case "${1:-}" in
  "" | --check | -c)
    check
    exit "$EXIT_CODE"
    ;;
  --clean)
    clean
    exit 0
    ;;
  --enforce)
    do_enforce
    ;;
  --help | -h)
    usage
    exit 0
    ;;
  *)
    die "unknown option '$1' (try --help)"
    ;;
esac
