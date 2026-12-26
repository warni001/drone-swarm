# drone-swarm

Swarm telemetry arbitration, deterministic by construction. Same seed + same
fault schedule ⇒ bit-identical event log, in both implementations.

| | where | what |
|---|---|---|
| **Rust core** | `src/` | `#![forbid(unsafe_code)]`, std only, zero deps. Wire codec + arbitrator state machine + CLI runner |
| **Presentation layer** | `web/` | React + Vite + Tailwind UI over `web/src/sim/*.ts`, a TypeScript twin of the Rust core |

The arbitrator/wire core is the part that would flash to an airframe SOC and
stays resource-constrained; simulation, fault injection, and presentation are
ground-side.

Runs report individual metrics, not an aggregate score or grade. `mean_pos_error`
uses only stream-ticks with an arbitrated position, including a last known
position during a later outage. With no observations it reads `unavailable`
(`None` in Rust, `null` in TypeScript). A measured zero reads `0.00`.

```bash
# Rust core: gate + CLI
cargo check --message-format=short && cargo clippy --all-targets -- -D warnings && cargo test
cargo run -- run --seed 1 --color
cargo run -- run --faults examples/campaign.faults --events
cargo run -- run --faults examples/total-outage.faults --no-timeline
cargo run -- gen --seed 7 --intensity 2

# Preserve full CLI output (golden/e2e capture): file == stdout, byte for byte
cargo run -- run --seed 1 --out capture.txt

# Web presentation layer
npm --prefix web ci
npm --prefix web run dev        # or: npm --prefix web run build → web/dist/index.html

# Compare event hashes, counts and mean position error (12 seeded runs + total outage)
./scripts/parity.sh
```

CLI stdout is pinned by golden files in `tests/golden/` (`tests/e2e_cli.rs`).
After an intentional output change, regenerate and review the diff:

```bash
UPDATE_GOLDEN=1 cargo test --test e2e_cli
```
