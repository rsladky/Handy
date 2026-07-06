//! Activation state machine: gates whether producers (fake, and later
//! gestures/voice) are allowed to emit intents that the input router would
//! act on. Every transition is logged so the gating behavior is observable.

use config::ActivationMode;
use tracing::info;

/// Whether the app is currently allowed to move the mouse / send input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    Idle,
    Active,
}

/// Owns the current [`AppState`] plus the configured [`ActivationMode`].
pub struct ActivationController {
    state: AppState,
    mode: ActivationMode,
}

impl ActivationController {
    pub fn new(mode: ActivationMode) -> Self {
        info!(?mode, "activation controller initialized (starting Idle)");
        Self {
            state: AppState::Idle,
            mode,
        }
    }

    pub fn state(&self) -> AppState {
        self.state
    }

    pub fn mode(&self) -> ActivationMode {
        self.mode
    }

    /// Flip Idle <-> Active, logging the transition.
    pub fn toggle(&mut self) {
        self.state = match self.state {
            AppState::Idle => AppState::Active,
            AppState::Active => AppState::Idle,
        };
        info!(new_state = ?self.state, "activation state changed");
    }

    /// Switch between toggle-hotkey and gesture-to-wake activation.
    pub fn set_mode(&mut self, mode: ActivationMode) {
        info!(?mode, "activation mode changed");
        self.mode = mode;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_idle_and_toggles() {
        let mut ctrl = ActivationController::new(ActivationMode::Toggle);
        assert_eq!(ctrl.state(), AppState::Idle);
        ctrl.toggle();
        assert_eq!(ctrl.state(), AppState::Active);
        ctrl.toggle();
        assert_eq!(ctrl.state(), AppState::Idle);
    }
}
