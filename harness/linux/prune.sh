#!/usr/bin/env bash
# The Linux check's cargo target, on a Docker volume, pruned the way the guard prunes a
# worktree's on the Mac. Nothing pruned it, and on 2026-12-20 it held 68 GB: 1395 stale
# build/<crate>/<hash> folders and every incremental session. OrbStack's disk image on the Mac
# grows with what's written into it, so the Mac ran short (claude-2).
#
#   prune.sh <target>     (in the check's container, under its lock on the target, before
#                          any build, so nothing it removes is being read or written)
#
# Only when the Mac is under the guard's floor (CELLIX_CHECK_HOST_FREE_GB, as check.sh read
# it, under CELLIX_GUARD_PRUNE_GB, 30) or the target holds more than CELLIX_CHECK_TARGET_GB
# (40). Then, in each of cargo's own profiles (a folder with cargo's .cargo-lock, never through
# a link), a crate's build/<crate>/<hash> unit folders with nothing written in 12 hours, when a
# build wrote another of that crate's in those 12 hours, and the incremental sessions left alone
# for an hour. A unit cargo still uses gets nothing written when it's fresh, so one with no
# newer sibling stays however old: Desktop's dependencies were 918 of its 996 units, and the
# check would rebuild them all after every prune. Prints one line, starting "pruned N", that
# check.sh reads to give OrbStack's disk back to the Mac.
set -u
target=${1:?usage: prune.sh <target>}
host_free=${CELLIX_CHECK_HOST_FREE_GB:-}
floor=${CELLIX_GUARD_PRUNE_GB:-30}
cap=${CELLIX_CHECK_TARGET_GB:-40}
size=$(( $(du -sk "$target" 2>/dev/null | cut -f1) / 1048576 ))
why=""
case $host_free in
  ''|*[!0-9]*) ;;
  *) [ "$host_free" -ge "$floor" ] || why="the Mac has $host_free GB free, under $floor" ;;
esac
[ "$size" -le "$cap" ] || why="${why:+$why; }the target holds $size GB, over $cap"
if [ -z "$why" ]; then
  echo "pruned 0: the Mac has ${host_free:-?} GB free and the target holds $size GB"
  exit 0
fi
real=$(cd "$target" && pwd -P) || exit 2
builds=0
sessions=0
for profile in "$target"/debug "$target"/release "$target"/*/debug "$target"/*/release; do
  [ -d "$profile" ] && [ -e "$profile/.cargo-lock" ] || continue
  case $(cd "$profile" && pwd -P) in "$real"/*/debug|"$real"/*/release|"$real"/debug|"$real"/release) ;; *) continue ;; esac
  [ -L "$profile" ] || [ -L "$(dirname "$profile")" ] && continue
  if [ -d "$profile/build" ] && [ ! -L "$profile/build" ]; then
    for crate in "$profile"/build/*/; do
      crate=${crate%/}
      [ -L "$crate" ] && continue
      fresh=0
      stale=()
      for unit in "$crate"/????????????????; do
        [ -d "$unit" ] && [ ! -L "$unit" ] || continue
        case ${unit##*/} in *[!0-9a-f]*) continue ;; esac
        if [ -n "$(find -P "$unit" -mmin -720 -print -quit 2>/dev/null)" ]; then
          fresh=1
        else
          stale+=("$unit")
        fi
      done
      [ "$fresh" = 1 ] || continue
      for unit in ${stale[@]+"${stale[@]}"}; do rm -rf "$unit" && builds=$((builds + 1)); done
    done
  fi
  if [ -d "$profile/incremental" ] && [ ! -L "$profile/incremental" ]; then
    n=$(find -P "$profile/incremental" -mindepth 2 -maxdepth 2 -type d -name 's-*' -mmin +60 \
      -exec sh -c 'for d; do rm -rf "$d" && printf x; done' sh {} + 2>/dev/null | wc -c)
    sessions=$((sessions + n))
  fi
done
after=$(( $(du -sk "$target" 2>/dev/null | cut -f1) / 1048576 ))
echo "pruned $((builds + sessions)): $builds unit folders and $sessions incremental sessions, as $why; the target now holds $after GB"
