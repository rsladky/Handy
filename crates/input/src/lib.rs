//! Phase 3/7 — OS input injection behind a backend trait.
//!
//! Will define the `InputBackend` trait (`move_rel`, `click`, `key_chord`)
//! with an `enigo`-based default backend, isolating per-OS quirks (especially
//! Wayland, where a `ydotool`/`uinput` fallback may be needed) as described
//! in `DESIGN.md`. Empty until that phase begins.

/// Placeholder so the crate participates in workspace builds.
pub const PHASE: &str = "3: input (not implemented yet)";
