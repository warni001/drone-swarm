#!/usr/bin/env bash
# Cross-language determinism check: the Rust CLI and the TypeScript twin must produce
# matching event hashes, event counts, mean position errors and oracle cells for the same inputs.
#
#   ./scripts/parity.sh            (needs cargo + node; run `npm --prefix web ci` first)
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
web/node_modules/.bin/tsc --outDir "$OUT" --module commonjs --target es2020 --strict --skipLibCheck --types node --typeRoots web/node_modules/@types web/src/sim/*.ts

cat > "$OUT/run.js" <<'EOF'
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { Sim, newConfig, dec } = require('./sim.js');
const { generateSchedule, parseSchedule } = require('./fault.js');

function record(sim, option, input) {
  const { cfg } = sim;
  const m = sim.metrics();
  assert(!('score' in m || 'grade' in m));
  const cells = [m.oracle.correct, m.oracle.incorrect, m.oracle.noEstimate].flatMap(row => [row.available, row.unavailable]);
  assert.equal(cells.reduce((a, b) => a + b), m.ticks * m.invaders);
  const hash = sim.logHash().toString(16).padStart(8, '0');
  console.log(cfg.seed, option, input, cfg.arb.recoveryN, cfg.arb.gapWindow, cfg.blockLen, cfg.ticks, cfg.invaders,
              hash, sim.arb.events.length, dec(m.meanPosErrorX100, 100), ...cells);
}

for (let k = 1; k <= 12; k++) {
  const seed = k * 977, inten = 1 + (k % 3), hyst = 2 + (k % 5), gw = 4 + (k % 7), bl = 1 + (k % 4), ticks = 300 + k * 20, inv = 3 + (k % 5);
  const cfg = newConfig(seed);
  cfg.ticks = ticks; cfg.invaders = inv;
  cfg.routes = Array.from({ length: inv }, () => cfg.bearers.map(() => true));
  cfg.arb.recoveryN = hyst; cfg.arb.gapWindow = gw; cfg.blockLen = bl;
  const sim = new Sim(cfg, generateSchedule(seed, ticks, 3, inv, inten)).runToEnd();
  record(sim, '--intensity', inten);
}

const campaign = 'examples/campaign.faults';
record(new Sim(newConfig(1), parseSchedule(readFileSync(campaign, 'utf8'))).runToEnd(), '--faults', campaign);

const file = 'examples/total-outage.faults';
const outage = new Sim(newConfig(1), parseSchedule(readFileSync(file, 'utf8'))).runToEnd();
assert.equal(outage.arb.log.trace.length, 0);
assert.equal(outage.metrics().meanPosErrorX100, null);
assert.equal(dec(outage.metrics().meanPosErrorX100, 100), 'unavailable');
record(outage, '--faults', file);
EOF
node "$OUT/run.js" > "$OUT/ts.txt"

cargo build -q --release
: > "$OUT/rs.txt"
while read -r seed option input hyst gw bl ticks inv _; do
  result=$(./target/release/ibrief run --seed "$seed" "$option" "$input" --hysteresis "$hyst" --gap-window "$gw" \
      --block-len "$bl" --ticks "$ticks" --invaders "$inv" --no-timeline | awk '
        $1 == "mean_pos_error" {mean = $2}
        $1 == "correct" {ca = $2; cu = $3}
        $1 == "incorrect" {ia = $2; iu = $3}
        $1 == "no_estimate" {na = $2; nu = $3}
        $1 == "log_hash" {sub(/\(/,"",$3); print $2, $3, mean, ca, cu, ia, iu, na, nu}')
  echo "$seed $option $input $hyst $gw $bl $ticks $inv $result" >> "$OUT/rs.txt"
done < "$OUT/ts.txt"

if diff "$OUT/ts.txt" "$OUT/rs.txt"; then echo "PARITY OK: 14/14 scenarios matched (Rust == TypeScript)"; else echo "PARITY FAILED"; exit 1; fi
