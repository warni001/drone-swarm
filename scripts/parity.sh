#!/usr/bin/env bash
# Cross-language determinism check: the Rust CLI and the TypeScript twin must produce
# bit-identical event logs (compared via log_hash + event count) for the same inputs.
#
#   ./scripts/parity.sh            (needs cargo + node; run `npm --prefix web ci` first)
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=$(mktemp -d)
web/node_modules/.bin/tsc --outDir "$OUT" --module commonjs --target es2020 --strict --skipLibCheck --types node --typeRoots web/node_modules/@types web/src/sim/*.ts

cat > "$OUT/run.js" <<'EOF'
const { Sim, newConfig } = require('./sim.js');
const { generateSchedule } = require('./fault.js');
const rows = [];
for (let k = 1; k <= 12; k++) {
  const seed = k * 977, inten = 1 + (k % 3), hyst = 2 + (k % 5), gw = 4 + (k % 7), bl = 1 + (k % 4), ticks = 300 + k * 20, inv = 3 + (k % 5);
  const cfg = newConfig(seed);
  cfg.ticks = ticks; cfg.invaders = inv;
  cfg.routes = Array.from({ length: inv }, () => cfg.bearers.map(() => true));
  cfg.arb.recoveryN = hyst; cfg.arb.gapWindow = gw; cfg.blockLen = bl;
  const sim = new Sim(cfg, generateSchedule(seed, ticks, 3, inv, inten)).runToEnd();
  rows.push(`${seed} ${inten} ${hyst} ${gw} ${bl} ${ticks} ${inv} ${sim.logHash().toString(16).padStart(8, '0')} ${sim.arb.events.length}`);
}
console.log(rows.join('\n'));
EOF
node "$OUT/run.js" > "$OUT/ts.txt"

cargo build -q --release
: > "$OUT/rs.txt"
while read -r seed inten hyst gw bl ticks inv _; do
  h=$(./target/release/ibrief run --seed "$seed" --intensity "$inten" --hysteresis "$hyst" --gap-window "$gw" \
      --block-len "$bl" --ticks "$ticks" --invaders "$inv" --no-timeline --no-metrics | awk '/log_hash/ {gsub(/\(/,"",$3); print $2, $3}')
  echo "$seed $inten $hyst $gw $bl $ticks $inv $h" >> "$OUT/rs.txt"
done < "$OUT/ts.txt"

if diff "$OUT/ts.txt" "$OUT/rs.txt"; then echo "PARITY OK: 12/12 scenarios bit-identical (Rust == TypeScript)"; else echo "PARITY FAILED"; exit 1; fi
