//! Message type flowing from future input producers (vision/gestures, voice)
//! toward the control plane's (future) input router.
//!
//! Phase 1 only defines the shape and a demo producer thread in `main.rs` —
//! nothing here is emitted by real gesture or voice code yet. See the
//! roadmap in `DESIGN.md` for when each variant gets a real producer.

/// A single actionable intent, as it will eventually be emitted by the
/// gesture FSM (`crates/gestures`) or the voice engine (`crates/voice`).
// Most variants have no producer until the gesture/voice phases land; they
// are kept now so the channel type doesn't churn every phase.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum Intent {
    CursorMove { dx: f32, dy: f32 },
    LeftClick,
    RightClick,
    MiddleClick,
    DragStart,
    DragEnd,
    ModifierClick { modifier: Modifier },
    Voice(String),
}

/// Keyboard modifier held during a modifier-click (e.g. Ctrl+click to
/// multi-select in a 3D viewport).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Ctrl,
    Shift,
    Alt,
}
