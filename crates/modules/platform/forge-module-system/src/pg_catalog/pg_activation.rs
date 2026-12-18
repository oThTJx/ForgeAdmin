use crate::platform_invite::{
    ActivationBackend, ActivationFuture, ActivationTicketInput, InviteOutboxEvent,
};
use forge_auth::InvitationToken;
use forge_data_postgres::PgDatabase;
use sqlx::Row;

/// Postgres-backed activation ticket + delivery outbox store.
pub struct PgActivationBackend {
    db: PgDatabase,
}

impl PgActivationBackend {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

impl ActivationBackend for PgActivationBackend {
    fn issue_and_enqueue<'a>(
        &'a self,
        ticket: ActivationTicketInput,
        event: InviteOutboxEvent,
        now: u64,
    ) -> ActivationFuture<'a, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(|e| e.to_string())?;
            sqlx::query(
                "UPDATE forge_activation_tickets
                 SET revoked_at_unix = $3
                 WHERE email = $1 AND user_id IS NOT DISTINCT FROM $2
                   AND accepted_at_unix IS NULL AND revoked_at_unix IS NULL",
            )
            .bind(&ticket.email)
            .bind(&ticket.user_id)
            .bind(now as i64)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            sqlx::query(
                "INSERT INTO forge_activation_tickets
                    (id, email, user_id, token_hash, expires_at_unix, created_at_unix)
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(&ticket.id)
            .bind(&ticket.email)
            .bind(&ticket.user_id)
            .bind(&ticket.token_hash)
            .bind(ticket.expires_at.map(|v| v as i64))
            .bind(ticket.created_at as i64)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            sqlx::query(
                "INSERT INTO forge_activation_outbox
                    (id, topic, email, user_id, invitation_id, payload, status, created_at_unix)
                 VALUES ($1, $2, $3, $4, $5, $6, 'pending', $7)",
            )
            .bind(&event.id)
            .bind(&event.topic)
            .bind(&event.email)
            .bind(&event.user_id)
            .bind(&event.invitation_id)
            .bind(&event.payload)
            .bind(now as i64)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            tx.commit().await.map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn redeem<'a>(
        &'a self,
        id: &'a str,
        token_hash: &'a str,
        now: u64,
    ) -> ActivationFuture<'a, InvitationToken> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(|e| e.to_string())?;
            let row = sqlx::query(
                "SELECT id, email, user_id, token_hash, expires_at_unix,
                        accepted_at_unix, revoked_at_unix
                 FROM forge_activation_tickets
                 WHERE id = $1
                 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "invalid invitation token".to_string())?;
            let stored_hash: String = row.get("token_hash");
            if !constant_time_eq(&stored_hash, token_hash) {
                return Err("invalid invitation token".into());
            }
            if row.get::<Option<i64>, _>("revoked_at_unix").is_some() {
                return Err("invitation revoked".into());
            }
            if row.get::<Option<i64>, _>("accepted_at_unix").is_some() {
                return Err("invitation already used".into());
            }
            if row
                .get::<Option<i64>, _>("expires_at_unix")
                .is_some_and(|exp| now as i64 >= exp)
            {
                return Err("invitation expired".into());
            }
            sqlx::query(
                "UPDATE forge_activation_tickets
                 SET accepted_at_unix = $2
                 WHERE id = $1 AND accepted_at_unix IS NULL AND revoked_at_unix IS NULL",
            )
            .bind(id)
            .bind(now as i64)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            tx.commit().await.map_err(|e| e.to_string())?;
            Ok(InvitationToken {
                id: row.get("id"),
                email: row.get("email"),
                user_id: row.get("user_id"),
                expires_at: row
                    .get::<Option<i64>, _>("expires_at_unix")
                    .map(|v| v as u64),
                accepted_at: Some(now),
                revoked: false,
            })
        })
    }

    fn claim_pending(&self, limit: usize) -> ActivationFuture<'_, Vec<InviteOutboxEvent>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "UPDATE forge_activation_outbox
                 SET status = 'claimed', attempts = attempts + 1
                 WHERE id IN (
                     SELECT id FROM forge_activation_outbox
                     WHERE status = 'pending'
                     ORDER BY created_at_unix ASC
                     LIMIT $1
                     FOR UPDATE SKIP LOCKED
                 )
                 RETURNING id, topic, email, user_id, invitation_id, payload",
            )
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(rows
                .into_iter()
                .map(|row| InviteOutboxEvent {
                    id: row.get("id"),
                    topic: row.get("topic"),
                    email: row.get("email"),
                    user_id: row.get("user_id"),
                    invitation_id: row.get("invitation_id"),
                    payload: row.get("payload"),
                })
                .collect())
        })
    }

    fn mark_delivered<'a>(&'a self, id: &'a str, now: u64) -> ActivationFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE forge_activation_outbox
                 SET status = 'delivered', delivered_at_unix = $2, last_error = NULL
                 WHERE id = $1",
            )
            .bind(id)
            .bind(now as i64)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn mark_failed<'a>(&'a self, id: &'a str, error: &'a str) -> ActivationFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE forge_activation_outbox
                 SET status = 'pending', last_error = $2
                 WHERE id = $1",
            )
            .bind(id)
            .bind(error)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}
