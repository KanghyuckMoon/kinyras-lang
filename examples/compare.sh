#!/usr/bin/env bash
# Times the same three edits to examples/terrain.kin in Kinyras and in Rust:
# from saving the file until every check has finished.
#     cargo build --release && examples/compare.sh [rounds, 5 by default]
#
# The Rust side is the same program, exported with `kin rust`, as one file without
# dependencies, built with rustc directly. That is a good case for Rust: in a real crate
# the build also goes through cargo and links whatever the crate depends on.
# Exporting is not counted in the time.
set -euo pipefail
cd "$(dirname "$0")/.."
kin=$PWD/target/release/kin
rounds=${1:-5}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export KIN_STORE=$work/store

cp examples/terrain.kin "$work/before.kin"
edit() { # <number>: writes the edited program to after.kin
  case $1 in
    1) sed 's/evening + 0.2/evening + 0.1/' ;;            # the limit in a check
    2) sed 's/\[1.0, 0.2, 0.1\]/[1.0, 0.3, 0.1]/' ;;      # the last stage: a lower sun
    3) sed 's/SIZE, 0.35, 400/SIZE, 0.36, 400/' ;;        # the slow stage: erosion
  esac < "$work/before.kin" > "$work/after.kin"
  ! cmp -s "$work/before.kin" "$work/after.kin" || { echo "edit $1 changed nothing" >&2; exit 1; }
}
now() { date +%s%N; }
median() { sort -n | awk '{ v[NR] = $1 } END { print v[int((NR + 1) / 2)] }'; }

names=("" "a limit in a check" "the last stage" "the slow stage")
printf '%-20s %12s %12s   (median of %s, ms)\n' "edit" "Kinyras" "Rust" "$rounds"
for e in 1 2 3; do
  edit "$e"
  { echo 'mod outside {} mod terrain {'; "$kin" rust "$work/after.kin" -- tests | sed 's/^#!\[/#[/'; echo '}'; } > "$work/terrain.rs"
  : > "$work/kin.ms"; : > "$work/rust.ms"
  for _ in $(seq "$rounds"); do
    rm -rf "$KIN_STORE"
    cp "$work/before.kin" "$work/terrain.kin"; "$kin" check "$work/terrain.kin" > /dev/null
    cp "$work/after.kin" "$work/terrain.kin"
    t=$(now); "$kin" check "$work/terrain.kin" > /dev/null; echo $((($(now) - t) / 1000000)) >> "$work/kin.ms"
    t=$(now)
    rustc -O --edition 2024 --test -A warnings "$work/terrain.rs" -o "$work/terrain" && "$work/terrain" > /dev/null
    echo $((($(now) - t) / 1000000)) >> "$work/rust.ms"
  done
  printf '%-20s %12s %12s\n' "${names[$e]}" "$(median < "$work/kin.ms")" "$(median < "$work/rust.ms")"
done
