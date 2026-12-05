//! Module contribution slot for durable run kinds (Plan 5).

/// Run kinds a Module advertises; the Profile host wires matching executors.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RunKindContribution {
    pub kinds: Vec<String>,
}

impl RunKindContribution {
    pub fn single(kind: impl Into<String>) -> Self {
        Self {
            kinds: vec![kind.into()],
        }
    }

    pub fn merge(&mut self, other: Self) {
        for kind in other.kinds {
            if !self.kinds.iter().any(|existing| existing == &kind) {
                self.kinds.push(kind);
            }
        }
    }
}
