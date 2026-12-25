//! # ibrief — Space Invader Telemetry Arbitration Simulation
//!
//! A single-process, fully deterministic simulation of a fleet of "space invaders"
//! that stream telemetry over several unreliable radio bearers. A seeded fault
//! injector drops, delays, duplicates, reorders, throttles, corrupts and
//! blackholes frames per bearer; the [`arbitrator::Arbitrator`] merges all
//! bearers into one clean per-invader state stream.
//!
//! Hard rules of this crate:
//! * `#![forbid(unsafe_code)]`, std only, zero dependencies.
//! * No wall-clock, no OS entropy: logical ticks + seeded [`rng::Rng`] only.
//! * Same seed + same schedule => bit-identical event log and metrics.
//!
//! Module map:
//! * [`rng`]         – portable seeded PRNG (mulberry32 + fmix32 stream derivation)
//! * [`wire`]        – 34-byte big-endian frame codec + simulated auth tag
//! * [`fault`]       – bearers, fault kinds, fault schedule (parse / generate)
//! * [`arbitrator`]  – per-stream state machine TRACKING/DEGRADED/PINNED/RESYNC
//! * [`sim`]         – invaders, scenario runner, metrics, score
//! * [`timeline`]    – terminal timeline renderer
#![forbid(unsafe_code)]

pub mod arbitrator;
pub mod fault;
pub mod rng;
pub mod sim;
pub mod timeline;
pub mod wire;

pub use arbitrator::{ArbConfig, Arbitrator, Event, EventKind, PinCause, StreamState};
pub use fault::{Action, Fault, FaultKind, Schedule};
pub use sim::{Metrics, Report, Sim, SimConfig};
pub use wire::{Frame, FrameType, KeyTable, Marker, WireError, FRAME_LEN};
