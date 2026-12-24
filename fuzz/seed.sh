#!/bin/sh
# Seeds fuzz/corpus from the example programs and settings.
# Run from the repository root: sh fuzz/seed.sh
set -e
mkdir -p fuzz/corpus/program fuzz/corpus/settings
for p in tests/data/sample.nc tests/reference/drilling.nc demo/programs/*.nc; do
  name=$(basename "$p" .nc)
  # Too long to mutate well; sample.nc has TCP moves.
  [ "$name" = impeller ] && continue
  case "$name" in shaft) machines="4 5" ;; *) machines="0 1 2 3" ;; esac
  for m in $machines; do
    for dogleg in 0 1; do
      # The choices of the `program` target: machine, tol, angle_step,
      # max_poses (2 bytes), dogleg, tcp, start known, drilling (on for
      # drilling.nc), digits (Some, 4).
      case "$name" in drilling) drill=1 ;; *) drill=0 ;; esac
      printf "\\$(printf '%03o' "$m")\\001\\001\\377\\017\\$(printf '%03o' "$dogleg")\\000\\001\\$(printf '%03o' "$drill")\\001\\004" \
        > "fuzz/corpus/program/$name-$m-$dogleg"
      cat "$p" >> "fuzz/corpus/program/$name-$m-$dogleg"
    done
  done
done
for s in demo/settings.json demo/programs/*.settings.json; do
  name=$(basename "$s" .json)
  for w in 0 1 2 3; do
    printf "\\$(printf '%03o' "$w")" > "fuzz/corpus/settings/$name-$w"
    cat "$s" >> "fuzz/corpus/settings/$name-$w"
  done
done
