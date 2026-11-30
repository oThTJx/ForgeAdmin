//! Bridge: [`UserDirectory`] → [`forge_jobs::JobActorValidator`] (optional feature `jobs`).
//!
//! Keeps forge-jobs free of forge-auth (ADR-001); apps enable `forge-auth/jobs`.

use crate::user::{require_active, UserDirectory};
use forge_jobs::{JobActor, JobActorValidator, JobError};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Re-validates the enqueuer snapshot against a live [`UserDirectory`].
///
/// Rejects when the user is missing / inactive, or `perm_version` no longer matches
/// (same contract as Session invalidation).
pub struct DirectoryJobActorValidator {
    users: Arc<dyn UserDirectory>,
}

impl DirectoryJobActorValidator {
    pub fn new(users: Arc<dyn UserDirectory>) -> Self {
        Self { users }
    }

    pub fn shared(users: Arc<dyn UserDirectory>) -> Arc<Self> {
        Arc::new(Self::new(users))
    }
}

impl JobActorValidator for DirectoryJobActorValidator {
    fn validate<'a>(
        &'a self,
        actor: &'a JobActor,
    ) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'a>> {
        Box::pin(async move {
            let Some(user_id) = actor.user_id.as_deref() else {
                return Err(JobError::Denied("actor_anonymous"));
            };
            let user = self
                .users
                .find_by_id(user_id)
                .await
                .map_err(|e| JobError::Message(e.to_string()))?
                .ok_or(JobError::Denied("actor_not_found"))?;
            require_active(&user).map_err(|_| JobError::Denied("actor_inactive"))?;
            if user.perm_version != actor.perm_version {
                return Err(JobError::Denied("actor_stale"));
            }
            Ok(())
        })
    }
}
