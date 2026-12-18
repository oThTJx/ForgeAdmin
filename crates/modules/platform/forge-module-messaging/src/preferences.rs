//! Category × channel product preferences (beside compliance opt-out).

use forge_module_messaging_api::{Channel, MessageCategory, PreferenceState, Recipient};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

pub type PreferenceFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreferenceRecord {
    pub tenant_id: String,
    pub recipient_kind: String,
    pub recipient_id: String,
    pub category: String,
    pub channel: String,
    pub state: PreferenceState,
    pub updated_at: u64,
}

/// Reject denying `security` / `system` (maps to HTTP 422 upstream).
pub fn validate_preference_set(
    category: MessageCategory,
    state: PreferenceState,
) -> Result<(), String> {
    if state == PreferenceState::Denied
        && matches!(
            category,
            MessageCategory::Security | MessageCategory::System
        )
    {
        return Err("security/system preferences cannot be denied".into());
    }
    Ok(())
}

pub trait PreferenceStore: Send + Sync {
    /// Preferences are keyed by
    /// `(tenant_id, recipient_kind, recipient_id, category, channel)`: the tenant
    /// is part of the explicit [`Recipient`] scope handed to every method, so two
    /// tenants that reuse one recipient id never share a preference row.
    fn get<'a>(
        &'a self,
        recipient: &'a Recipient,
        category: MessageCategory,
        channel: Channel,
    ) -> PreferenceFuture<'a, Option<PreferenceState>>;

    fn set<'a>(
        &'a self,
        recipient: &'a Recipient,
        category: MessageCategory,
        channel: Channel,
        state: PreferenceState,
        now: u64,
    ) -> PreferenceFuture<'a, ()>;

    fn list<'a>(&'a self, recipient: &'a Recipient) -> PreferenceFuture<'a, Vec<PreferenceRecord>>;

    /// True when an explicit deny blocks this (category, channel). Missing → allowed.
    fn is_denied<'a>(
        &'a self,
        recipient: &'a Recipient,
        category: MessageCategory,
        channel: Channel,
    ) -> PreferenceFuture<'a, bool> {
        Box::pin(async move {
            Ok(matches!(
                self.get(recipient, category, channel).await?,
                Some(PreferenceState::Denied)
            ))
        })
    }
}

type PrefKey = (String, String, String, String, String);

#[derive(Default)]
pub struct MemoryPreferenceStore {
    inner: Mutex<HashMap<PrefKey, (PreferenceState, u64)>>,
}

impl MemoryPreferenceStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl PreferenceStore for MemoryPreferenceStore {
    fn get<'a>(
        &'a self,
        recipient: &'a Recipient,
        category: MessageCategory,
        channel: Channel,
    ) -> PreferenceFuture<'a, Option<PreferenceState>> {
        let key = (
            recipient.tenant_id.clone(),
            recipient.kind.as_str().to_string(),
            recipient.id.clone(),
            category.as_str().to_string(),
            channel.as_str().to_string(),
        );
        let found = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .copied();
        Box::pin(async move { Ok(found.map(|(state, _)| state)) })
    }

    fn set<'a>(
        &'a self,
        recipient: &'a Recipient,
        category: MessageCategory,
        channel: Channel,
        state: PreferenceState,
        now: u64,
    ) -> PreferenceFuture<'a, ()> {
        Box::pin(async move {
            validate_preference_set(category, state)?;
            let key = (
                recipient.tenant_id.clone(),
                recipient.kind.as_str().to_string(),
                recipient.id.clone(),
                category.as_str().to_string(),
                channel.as_str().to_string(),
            );
            self.inner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key, (state, now));
            Ok(())
        })
    }

    fn list<'a>(&'a self, recipient: &'a Recipient) -> PreferenceFuture<'a, Vec<PreferenceRecord>> {
        let tenant = recipient.tenant_id.clone();
        let kind = recipient.kind.as_str().to_string();
        let id = recipient.id.clone();
        let rows: Vec<PreferenceRecord> = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|((t, k, uid, _, _), _)| *t == tenant && *k == kind && *uid == id)
            .map(
                |((t, k, uid, cat, ch), (state, updated_at))| PreferenceRecord {
                    tenant_id: t.clone(),
                    recipient_kind: k.clone(),
                    recipient_id: uid.clone(),
                    category: cat.clone(),
                    channel: ch.clone(),
                    state: *state,
                    updated_at: *updated_at,
                },
            )
            .collect();
        Box::pin(async move { Ok(rows) })
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgPreferenceStore;

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;

    pub struct PgPreferenceStore {
        db: PgDatabase,
    }

    impl PgPreferenceStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl PreferenceStore for PgPreferenceStore {
        fn get<'a>(
            &'a self,
            recipient: &'a Recipient,
            category: MessageCategory,
            channel: Channel,
        ) -> PreferenceFuture<'a, Option<PreferenceState>> {
            Box::pin(async move {
                let row: Option<(String,)> = sqlx::query_as(
                    "SELECT state FROM messaging_preferences
                     WHERE tenant_id = $1 AND recipient_kind = $2 AND recipient_id = $3
                       AND category = $4 AND channel = $5",
                )
                .bind(&recipient.tenant_id)
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(category.as_str())
                .bind(channel.as_str())
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.and_then(|(s,)| PreferenceState::parse(&s)))
            })
        }

        fn set<'a>(
            &'a self,
            recipient: &'a Recipient,
            category: MessageCategory,
            channel: Channel,
            state: PreferenceState,
            now: u64,
        ) -> PreferenceFuture<'a, ()> {
            Box::pin(async move {
                validate_preference_set(category, state)?;
                sqlx::query(
                    "INSERT INTO messaging_preferences
                       (tenant_id, recipient_kind, recipient_id, category, channel, state,
                        updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)
                     ON CONFLICT (tenant_id, recipient_kind, recipient_id, category, channel)
                     DO UPDATE
                     SET state = EXCLUDED.state, updated_at = EXCLUDED.updated_at",
                )
                .bind(&recipient.tenant_id)
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(category.as_str())
                .bind(channel.as_str())
                .bind(state.as_str())
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn list<'a>(
            &'a self,
            recipient: &'a Recipient,
        ) -> PreferenceFuture<'a, Vec<PreferenceRecord>> {
            Box::pin(async move {
                let rows: Vec<(String, String, String, String, String, i64, String)> =
                    sqlx::query_as(
                        "SELECT recipient_kind, recipient_id, category, channel, state, updated_at,
                            tenant_id
                     FROM messaging_preferences
                     WHERE tenant_id = $1 AND recipient_kind = $2 AND recipient_id = $3
                     ORDER BY category, channel",
                    )
                    .bind(&recipient.tenant_id)
                    .bind(recipient.kind.as_str())
                    .bind(&recipient.id)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(rows
                    .into_iter()
                    .filter_map(|(k, id, cat, ch, state, updated, tenant)| {
                        PreferenceState::parse(&state).map(|state| PreferenceRecord {
                            tenant_id: tenant,
                            recipient_kind: k,
                            recipient_id: id,
                            category: cat,
                            channel: ch,
                            state,
                            updated_at: updated.max(0) as u64,
                        })
                    })
                    .collect())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_security_system_deny() {
        assert!(
            validate_preference_set(MessageCategory::Security, PreferenceState::Denied).is_err()
        );
        assert!(validate_preference_set(MessageCategory::System, PreferenceState::Denied).is_err());
        assert!(
            validate_preference_set(MessageCategory::Announce, PreferenceState::Denied).is_ok()
        );
    }
}
