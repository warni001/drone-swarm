# AGENTS.md

Follow `ponytail.md` in full for all coding work.

- Rust, standard Cargo layout: `src/`, `tests/`, `Cargo.toml`.
- Gate: `cargo check --message-format=short && cargo clippy --all-targets -- -D warnings && cargo test`.
- Convention first: framework/stdlib default before inventing a pattern; deviation states reason in a comment next to the value.
- Swarm control without assuming adaptive adversaries is not just buggy, it is deadly. Design for adversarial conditions.
