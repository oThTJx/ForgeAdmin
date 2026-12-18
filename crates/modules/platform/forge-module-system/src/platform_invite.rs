//! Platform-user invite / activation ledger (design §5.1 / Tasks 26 + 36).
//!
//! Tickets store only a keyed SHA-256 hash; the plaintext token is emitted once
//! into the activation outbox for delivery. Backends are pluggable: the host
//! uses the Postgres backend ([`crate::pg_catalog::PgActivationBackend`]) while
//! unit tests use the in-memory backend.

use forge_auth::{InvitationToken, IssuedInvitation};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

pub const ACTIVATION_TOPIC: &str = "platform.user.invite";

pub type ActivationFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Persisted ticket input (hash only, never plaintext).
#[derive(Debug, Clone)]
pub struct ActivationTicketInput {
    pub id: String,
    pub email: String,
    pub user_id: Option<String>,
    pub token_hash: String,
    pub expires_at: Option<u64>,
    pub created_at: u64,
}

/// One queued activation delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteOutboxEvent {
    pub id: String,
    pub topic: String,
    pub email: String,
    pub user_id: String,
    pub invitation_id: String,
    pub payload: Value,
}

/// Durable activation ticket + outbox backend.
pub trait ActivationBackend: Send + Sync {
    /// Revoke outstanding tickets for the same identity, store the new ticket
    /// and enqueue its delivery event in one atomic step.
    fn issue_and_enqueue<'a>(
        &'a self,
        ticket: ActivationTicketInput,
        event: InviteOutboxEvent,
        now: u64,
    ) -> ActivationFuture<'a, ()>;

    /// Atomically consume a ticket by id + keyed hash.
    fn redeem<'a>(
        &'a self,
        id: &'a str,
        token_hash: &'a str,
        now: u64,
    ) -> ActivationFuture<'a, InvitationToken>;

    fn claim_pending(&self, limit: usize) -> ActivationFuture<'_, Vec<InviteOutboxEvent>>;
    fn mark_delivered<'a>(&'a self, id: &'a str, now: u64) -> ActivationFuture<'a, ()>;
    fn mark_failed<'a>(&'a self, id: &'a str, error: &'a str) -> ActivationFuture<'a, ()>;
}

#[derive(Debug, Clone)]
struct StoredTicket {
    input: ActivationTicketInput,
    accepted_at: Option<u64>,
    revoked_at: Option<u64>,
}

#[derive(Debug, Clone)]
struct StoredOutbox {
    event: InviteOutboxEvent,
    status: String,
    attempts: i64,
    last_error: Option<String>,
}

/// In-memory backend for tests and non-postgres hosts.
#[derive(Default)]
pub struct MemoryActivationBackend {
    state: Mutex<MemoryActivationState>,
}

#[derive(Default)]
struct MemoryActivationState {
    tickets: HashMap<String, StoredTicket>,
    outbox: Vec<StoredOutbox>,
}

impl MemoryActivationBackend {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn ticket_count(&self) -> usize {
        self.state.lock().expect("poison").tickets.len()
    }

    pub fn pending_count(&self) -> usize {
        self.state
            .lock()
            .expect("poison")
            .outbox
            .iter()
            .filter(|row| row.status == "pending")
            .count()
    }
}

impl ActivationBackend for MemoryActivationBackend {
    fn issue_and_enqueue<'a>(
        &'a self,
        ticket: ActivationTicketInput,
        event: InviteOutboxEvent,
        now: u64,
    ) -> ActivationFuture<'a, ()> {
        Box::pin(async move {
            let mut state = self.state.lock().expect("poison");
            for existing in state.tickets.values_mut() {
                if existing.input.email == ticket.email
                    && existing.input.user_id == ticket.user_id
                    && existing.accepted_at.is_none()
                    && existing.revoked_at.is_none()
                {
                    existing.revoked_at = Some(now);
                }
            }
            state.tickets.insert(
                ticket.id.clone(),
                StoredTicket {
                    input: ticket,
                    accepted_at: None,
                    revoked_at: None,
                },
            );
            state.outbox.push(StoredOutbox {
                event,
                status: "pending".into(),
                attempts: 0,
                last_error: None,
            });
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
            let mut state = self.state.lock().expect("poison");
            let ticket = state
                .tickets
                .get_mut(id)
                .ok_or_else(|| "invalid invitation token".to_string())?;
            if !constant_time_eq(&ticket.input.token_hash, token_hash) {
                return Err("invalid invitation token".into());
            }
            if ticket.revoked_at.is_some() {
                return Err("invitation revoked".into());
            }
            if ticket.accepted_at.is_some() {
                return Err("invitation already used".into());
            }
            if ticket.input.expires_at.is_some_and(|exp| now >= exp) {
                return Err("invitation expired".into());
            }
            ticket.accepted_at = Some(now);
            Ok(InvitationToken {
                id: ticket.input.id.clone(),
                email: ticket.input.email.clone(),
                user_id: ticket.input.user_id.clone(),
                expires_at: ticket.input.expires_at,
                accepted_at: Some(now),
                revoked: false,
            })
        })
    }

    fn claim_pending(&self, limit: usize) -> ActivationFuture<'_, Vec<InviteOutboxEvent>> {
        Box::pin(async move {
            let mut state = self.state.lock().expect("poison");
            let mut out = Vec::new();
            for row in state.outbox.iter_mut() {
                if out.len() >= limit {
                    break;
                }
                if row.status == "pending" {
                    row.status = "claimed".into();
                    row.attempts += 1;
                    out.push(row.event.clone());
                }
            }
            Ok(out)
        })
    }

    fn mark_delivered<'a>(&'a self, id: &'a str, _now: u64) -> ActivationFuture<'a, ()> {
        Box::pin(async move {
            let mut state = self.state.lock().expect("poison");
            if let Some(row) = state.outbox.iter_mut().find(|row| row.event.id == id) {
                row.status = "delivered".into();
                row.last_error = None;
            }
            Ok(())
        })
    }

    fn mark_failed<'a>(&'a self, id: &'a str, error: &'a str) -> ActivationFuture<'a, ()> {
        Box::pin(async move {
            let mut state = self.state.lock().expect("poison");
            if let Some(row) = state.outbox.iter_mut().find(|row| row.event.id == id) {
                // Failed deliveries remain retryable.
                row.status = "pending".into();
                row.last_error = Some(error.to_string());
            }
            Ok(())
        })
    }
}

/// Activation ticket issuer + redemption ledger.
#[derive(Clone)]
pub struct PlatformInviteLedger {
    backend: Arc<dyn ActivationBackend>,
    pepper: Arc<Vec<u8>>,
}

impl PlatformInviteLedger {
    pub fn new(pepper: impl AsRef<[u8]>) -> Self {
        Self::with_backend(MemoryActivationBackend::shared(), pepper)
    }

    pub fn with_backend(backend: Arc<dyn ActivationBackend>, pepper: impl AsRef<[u8]>) -> Self {
        let pepper = pepper.as_ref().to_vec();
        assert!(!pepper.is_empty(), "activation ledger requires a pepper");
        Self {
            backend,
            pepper: Arc::new(pepper),
        }
    }

    pub fn shared(pepper: impl AsRef<[u8]>) -> Arc<Self> {
        Arc::new(Self::new(pepper))
    }

    pub fn shared_with_backend(
        backend: Arc<dyn ActivationBackend>,
        pepper: impl AsRef<[u8]>,
    ) -> Arc<Self> {
        Arc::new(Self::with_backend(backend, pepper))
    }

    fn issue_ticket(
        &self,
        email: &str,
        user_id: &str,
        expires_at: Option<u64>,
        now: u64,
    ) -> Result<(IssuedInvitation, ActivationTicketInput, String), String> {
        let email = normalize_email(email);
        if email.is_empty() || !email.contains('@') {
            return Err("invalid email".into());
        }
        let id = Uuid::new_v4().to_string();
        let plaintext = format!("inv_{id}_{}", random_hex(24));
        let token_hash = keyed_hash(&self.pepper, &plaintext)?;
        let token = InvitationToken {
            id: id.clone(),
            email: email.clone(),
            user_id: Some(user_id.to_string()),
            expires_at,
            accepted_at: None,
            revoked: false,
        };
        let input = ActivationTicketInput {
            id,
            email,
            user_id: Some(user_id.to_string()),
            token_hash,
            expires_at,
            created_at: now,
        };
        Ok((IssuedInvitation { plaintext, token }, input, String::new()))
    }

    /// Issue a ticket and enqueue its delivery (revoking prior active tickets
    /// for the same identity).
    pub async fn enqueue_activation(
        &self,
        email: &str,
        user_id: &str,
        expires_at: Option<u64>,
    ) -> Result<IssuedInvitation, String> {
        let now = forge_auth::unix_now();
        let (issued, ticket, _) = self.issue_ticket(email, user_id, expires_at, now)?;
        let event = InviteOutboxEvent {
            id: Uuid::new_v4().to_string(),
            topic: ACTIVATION_TOPIC.into(),
            email: ticket.email.clone(),
            user_id: user_id.to_string(),
            invitation_id: ticket.id.clone(),
            payload: json!({
                "topic": ACTIVATION_TOPIC,
                "email": ticket.email,
                "user_id": user_id,
                "invitation_id": ticket.id,
                "token": issued.plaintext,
            }),
        };
        self.backend.issue_and_enqueue(ticket, event, now).await?;
        Ok(issued)
    }

    /// Issue a fresh token for an account; prior active tickets are revoked in
    /// the same transaction as the new ticket is stored.
    pub async fn resend_activation(
        &self,
        email: &str,
        user_id: &str,
        expires_at: Option<u64>,
    ) -> Result<IssuedInvitation, String> {
        self.enqueue_activation(email, user_id, expires_at).await
    }

    /// Redeem an activation ticket; one-time, TTL and revocation enforced.
    pub async fn redeem_activation(&self, plaintext: &str) -> Result<InvitationToken, String> {
        let id =
            parse_invitation_id(plaintext).ok_or_else(|| "invalid invitation token".to_string())?;
        let expected = keyed_hash(&self.pepper, plaintext)?;
        let now = forge_auth::unix_now();
        self.backend.redeem(&id, &expected, now).await
    }

    pub async fn claim_pending_events(
        &self,
        limit: usize,
    ) -> Result<Vec<InviteOutboxEvent>, String> {
        self.backend.claim_pending(limit).await
    }

    pub async fn mark_delivered(&self, id: &str) -> Result<(), String> {
        self.backend
            .mark_delivered(id, forge_auth::unix_now())
            .await
    }

    pub async fn mark_failed(&self, id: &str, error: &str) -> Result<(), String> {
        self.backend.mark_failed(id, error).await
    }
}

pub type SharedPlatformInviteLedger = Arc<PlatformInviteLedger>;

fn parse_invitation_id(plaintext: &str) -> Option<String> {
    let mut parts = plaintext.splitn(3, '_');
    let kind = parts.next()?;
    let id = parts.next()?;
    let secret = parts.next()?;
    if kind != "inv" || id.is_empty() || secret.is_empty() {
        return None;
    }
    Some(id.to_string())
}

fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

fn keyed_hash(pepper: &[u8], value: &str) -> Result<String, String> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(pepper).map_err(|e| e.to_string())?;
    mac.update(value.as_bytes());
    Ok(hex_encode(&mac.finalize().into_bytes()))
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

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    hex_encode(&buf)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tickets_are_hashed_one_time_and_resend_revokes_prior() {
        let ledger = PlatformInviteLedger::new(b"test-pepper");
        let first = ledger
            .enqueue_activation("User@Example.com", "u1", Some(forge_auth::unix_now() + 60))
            .await
            .unwrap();
        assert_eq!(first.token.email, "user@example.com");
        let second = ledger
            .resend_activation("user@example.com", "u1", Some(forge_auth::unix_now() + 60))
            .await
            .unwrap();
        assert!(ledger.redeem_activation(&first.plaintext).await.is_err());
        let redeemed = ledger.redeem_activation(&second.plaintext).await.unwrap();
        assert_eq!(redeemed.user_id.as_deref(), Some("u1"));
        assert!(ledger.redeem_activation(&second.plaintext).await.is_err());
    }

    #[tokio::test]
    async fn expired_ticket_rejects_and_outbox_claims_pending() {
        let ledger = PlatformInviteLedger::new(b"test-pepper");
        let issued = ledger
            .enqueue_activation("a@example.com", "u2", Some(forge_auth::unix_now() - 1))
            .await
            .unwrap();
        assert!(ledger
            .redeem_activation(&issued.plaintext)
            .await
            .unwrap_err()
            .contains("expired"));
        let events = ledger.claim_pending_events(10).await.unwrap();
        assert_eq!(events.len(), 1);
        ledger.mark_delivered(&events[0].id).await.unwrap();
        assert!(ledger.claim_pending_events(10).await.unwrap().is_empty());
    }
}
