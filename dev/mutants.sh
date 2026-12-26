#!/usr/bin/env bash
# Plant known bugs in the broker, one at a time, and check that the test suite
# notices each one. Works on a copy; the source tree is not touched.
#   dev/run.sh bash dev/mutants.sh
set -uo pipefail
copy=$(mktemp -d)
cp -r Cargo.toml Cargo.lock crates "$copy"
cd "$copy"
# Never share a target directory with the real tree: cargo gives both copies
# the same fingerprint, and would hand a mutant's build to the next real test.
export CARGO_TARGET_DIR="$copy/target"
file=crates/core/src/broker.rs
cp $file /tmp/broker.rs
missed=0

mutant() { # description, exact text, replacement
  cp /tmp/broker.rs $file
  python3 - "$file" "$2" "$3" <<'PY' || { echo "STALE   $1"; missed=1; return; }
import sys
path, old, new = sys.argv[1:]
text = open(path).read()
if text.count(old) < 1:
    sys.exit(1)
open(path, "w").write(text.replace(old, new, 1))
PY
  for suite in hand_computed properties; do
    if cargo test -q -p fillbar-core --test $suite >/tmp/out 2>&1; then
      echo "missed  $suite  $1"
      [ $suite = properties ] && missed=1
    elif grep -q "test result: FAILED" /tmp/out; then
      echo "caught  $suite  $1"
    else
      echo "BROKEN  $suite  $1"; missed=1
    fi
  done
}

mutant "exits start on the bar after the fill" \
  "self.rules.fill_bar_stops && self.try_exit" "false && self.try_exit"
mutant "limit fill bar trusts the high" \
  "Since::LimitTouch => bar.close >= target" "Since::LimitTouch => target_possible"
mutant "stop entry fill bar trusts nothing" \
  "Since::StopTouch => bar.close <= stop" "Since::StopTouch => false"
mutant "stops fill at their own price through a gap" \
  "if rules.gap_fills { bar.open } else { stop }" "stop"
mutant "stop needs to be traded through, not touched" \
  "let stop_possible = bar.low <= stop" "let stop_possible = bar.low < stop"
mutant "split leaves the stop behind" "adjust(&mut lot.stop);" ""
mutant "slippage in your favour" "1.0 + side.sign()" "1.0 - side.sign()"
mutant "exit cash uses the quoted price" \
  "side.sign() * qty * price;" "side.sign() * qty * quoted;"
exit $missed
