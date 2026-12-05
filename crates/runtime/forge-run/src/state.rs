//! Transition helpers re-exported for runtime callers.

pub use forge_contracts::run::RunStatus;

pub fn assert_transition(
    from: RunStatus,
    to: RunStatus,
) -> Result<(), forge_contracts::run::RunError> {
    if from.can_transition(to) {
        Ok(())
    } else {
        Err(forge_contracts::run::RunError::IllegalTransition { from, to })
    }
}
