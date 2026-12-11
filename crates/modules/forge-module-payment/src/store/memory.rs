use super::{
    AttemptTransition, CreateAttemptResult, CreateNotificationResult, PaymentHealth, PaymentStore,
};
use crate::model::{
    PaymentAttemptRecord, PaymentBindingRecord, PaymentMethodRecord, PaymentNotificationRecord,
    PaymentRefundRecord,
};
use forge_events::EventEnvelope;
use forge_module_payment_api::{
    PaymentAction, PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId,
    PaymentNotificationId, PaymentRefundId, PaymentRefundStatus,
};
use std::collections::BTreeMap;
use tokio::sync::Mutex;

#[derive(Default)]
pub struct MemoryPaymentStore {
    bindings: Mutex<BTreeMap<String, PaymentBindingRecord>>,
    methods: Mutex<BTreeMap<(String, String), PaymentMethodRecord>>,
    attempts: Mutex<BTreeMap<(String, String), PaymentAttemptRecord>>,
    notifications: Mutex<BTreeMap<(String, String), PaymentNotificationRecord>>,
    notification_ids: Mutex<BTreeMap<(String, String), PaymentNotificationRecord>>,
    outbox: Mutex<Vec<EventEnvelope>>,
    refunds: Mutex<BTreeMap<(String, String), PaymentRefundRecord>>,
}

impl MemoryPaymentStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn outbox_events(&self) -> Vec<EventEnvelope> {
        self.outbox.lock().await.clone()
    }
}

#[async_trait::async_trait]
impl PaymentStore for MemoryPaymentStore {
    async fn upsert_binding(&self, binding: PaymentBindingRecord) -> Result<(), String> {
        let mut guard = self.bindings.lock().await;
        let existing = guard
            .iter()
            .find(|(_, existing)| existing.id == binding.id)
            .map(|(key, existing)| (key.clone(), existing.tenant_id.clone()));
        if let Some((key, tenant_id)) = existing {
            if tenant_id != binding.tenant_id {
                return Err("PAYMENT_TENANT_CONFLICT: binding id belongs to another tenant".into());
            }
            guard.remove(&key);
        }
        if guard
            .values()
            .any(|other| other.public_id == binding.public_id && other.id != binding.id)
        {
            return Err("PAYMENT_PUBLIC_ID_CONFLICT: public id is already in use".into());
        }
        guard.insert(binding.public_id.clone(), binding);
        Ok(())
    }

    async fn list_bindings(&self, tenant_id: &str) -> Result<Vec<PaymentBindingRecord>, String> {
        Ok(self
            .bindings
            .lock()
            .await
            .values()
            .filter(|binding| binding.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn list_tenant_ids(&self) -> Result<Vec<String>, String> {
        let tenants: std::collections::BTreeSet<_> = self
            .bindings
            .lock()
            .await
            .values()
            .map(|binding| binding.tenant_id.clone())
            .collect();
        Ok(tenants.into_iter().collect())
    }

    async fn upsert_method(&self, method: PaymentMethodRecord) -> Result<(), String> {
        let mut guard = self.methods.lock().await;
        if let Some((_, existing)) = guard.iter().find(|((_, id), _)| id == method.id.as_str()) {
            if existing.tenant_id != method.tenant_id {
                return Err("PAYMENT_TENANT_CONFLICT: method id belongs to another tenant".into());
            }
        }
        if guard.values().any(|existing| {
            existing.binding_id == method.binding_id
                && existing.scene == method.scene
                && existing.id != method.id
        }) {
            return Err("PAYMENT_METHOD_SCENE_DUPLICATE".into());
        }
        guard.insert(
            (method.tenant_id.clone(), method.id.as_str().to_string()),
            method,
        );
        Ok(())
    }

    async fn get_method(
        &self,
        tenant_id: &str,
        method_id: &PaymentMethodId,
    ) -> Result<Option<PaymentMethodRecord>, String> {
        Ok(self
            .methods
            .lock()
            .await
            .get(&(tenant_id.to_string(), method_id.as_str().to_string()))
            .cloned())
    }

    async fn list_methods(&self, tenant_id: &str) -> Result<Vec<PaymentMethodRecord>, String> {
        Ok(self
            .methods
            .lock()
            .await
            .values()
            .filter(|method| method.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn get_binding_by_public_id(
        &self,
        public_id: &str,
    ) -> Result<Option<PaymentBindingRecord>, String> {
        Ok(self.bindings.lock().await.get(public_id).cloned())
    }

    async fn get_binding(
        &self,
        tenant_id: &str,
        binding_id: &PaymentBindingId,
    ) -> Result<Option<PaymentBindingRecord>, String> {
        Ok(self
            .bindings
            .lock()
            .await
            .values()
            .find(|binding| binding.tenant_id == tenant_id && &binding.id == binding_id)
            .cloned())
    }

    async fn create_attempt(
        &self,
        attempt: PaymentAttemptRecord,
    ) -> Result<CreateAttemptResult, String> {
        let mut guard = self.attempts.lock().await;
        if let Some(existing) = guard.values().find(|existing| {
            existing.tenant_id == attempt.tenant_id && existing.out_trade_no == attempt.out_trade_no
        }) {
            return if existing.request_sha256 == attempt.request_sha256 {
                Ok(CreateAttemptResult::Existing(existing.clone()))
            } else {
                Err("PAYMENT_IDEMPOTENCY_CONFLICT: merchant order number reused".into())
            };
        }
        let idem = guard.values().find(|existing| {
            existing.tenant_id == attempt.tenant_id
                && existing.source == attempt.source
                && existing.payable_id == attempt.payable_id
                && existing.idempotency_key == attempt.idempotency_key
        });
        if let Some(existing) = idem {
            return if existing.request_sha256 == attempt.request_sha256 {
                Ok(CreateAttemptResult::Existing(existing.clone()))
            } else {
                Err("PAYMENT_IDEMPOTENCY_CONFLICT: key reused with different request".into())
            };
        }
        // A different idempotency key for a payable that already has a live
        // attempt reuses that attempt instead of creating a second charge.
        if let Some(existing) = guard.values().find(|existing| {
            existing.tenant_id == attempt.tenant_id
                && existing.source == attempt.source
                && existing.payable_id == attempt.payable_id
                && matches!(
                    existing.status,
                    PaymentAttemptStatus::Created
                        | PaymentAttemptStatus::Submitting
                        | PaymentAttemptStatus::Pending
                        | PaymentAttemptStatus::Unknown
                )
        }) {
            return Ok(CreateAttemptResult::Existing(existing.clone()));
        }
        guard.insert(
            (attempt.tenant_id.clone(), attempt.id.as_str().to_string()),
            attempt.clone(),
        );
        Ok(CreateAttemptResult::Created(attempt))
    }

    async fn get_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        Ok(self
            .attempts
            .lock()
            .await
            .get(&(tenant_id.to_string(), attempt_id.as_str().to_string()))
            .cloned())
    }

    async fn list_attempts(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentAttemptRecord>, u64), String> {
        let mut rows: Vec<_> = self
            .attempts
            .lock()
            .await
            .values()
            .filter(|attempt| attempt.tenant_id == tenant_id)
            .cloned()
            .collect();
        rows.sort_by_key(|attempt| std::cmp::Reverse(attempt.created_at_unix));
        let total = rows.len() as u64;
        Ok((
            rows.into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect(),
            total,
        ))
    }

    async fn list_stale_submitting_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let mut rows: Vec<_> = self
            .attempts
            .lock()
            .await
            .values()
            .filter(|attempt| {
                matches!(
                    attempt.status,
                    PaymentAttemptStatus::Submitting | PaymentAttemptStatus::Unknown
                ) && attempt.updated_at_unix <= cutoff_unix
            })
            .cloned()
            .collect();
        rows.sort_by_key(|attempt| attempt.updated_at_unix);
        rows.truncate(limit as usize);
        Ok(rows)
    }

    async fn list_expirable_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let mut rows: Vec<_> = self
            .attempts
            .lock()
            .await
            .values()
            .filter(|attempt| {
                matches!(
                    attempt.status,
                    PaymentAttemptStatus::Submitting
                        | PaymentAttemptStatus::Pending
                        | PaymentAttemptStatus::Unknown
                ) && attempt
                    .expires_at_unix
                    .is_some_and(|expires| expires <= cutoff_unix)
            })
            .cloned()
            .collect();
        rows.sort_by(|left, right| {
            left.expires_at_unix
                .cmp(&right.expires_at_unix)
                .then_with(|| left.id.as_str().cmp(right.id.as_str()))
        });
        rows.truncate(limit as usize);
        Ok(rows)
    }

    async fn get_attempt_by_out_trade_no(
        &self,
        tenant_id: &str,
        out_trade_no: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        Ok(self
            .attempts
            .lock()
            .await
            .values()
            .find(|attempt| attempt.tenant_id == tenant_id && attempt.out_trade_no == out_trade_no)
            .cloned())
    }

    async fn get_attempt_by_idempotency(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
        idempotency_key: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        Ok(self
            .attempts
            .lock()
            .await
            .values()
            .find(|attempt| {
                attempt.tenant_id == tenant_id
                    && attempt.source == source
                    && attempt.payable_id == payable_id
                    && attempt.idempotency_key == idempotency_key
            })
            .cloned())
    }

    async fn find_attempt_by_payable(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        Ok(self
            .attempts
            .lock()
            .await
            .values()
            .filter(|attempt| {
                attempt.tenant_id == tenant_id
                    && attempt.source == source
                    && attempt.payable_id == payable_id
            })
            .max_by_key(|attempt| attempt.created_at_unix)
            .cloned())
    }

    async fn transition_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String> {
        let mut guard = self.attempts.lock().await;
        let attempt = guard
            .get_mut(&(tenant_id.to_string(), attempt_id.as_str().to_string()))
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        if attempt.status != expected {
            return Err(format!(
                "PAYMENT_STATE_CONFLICT: expected {:?}, found {:?}",
                expected, attempt.status
            ));
        }
        attempt.status = next;
        attempt.updated_at_unix = updated_at_unix;
        Ok(attempt.clone())
    }

    async fn terminate_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String> {
        let mut guard = self.attempts.lock().await;
        let attempt = guard
            .get_mut(&(tenant_id.to_string(), attempt_id.as_str().to_string()))
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        if attempt.status != expected {
            return Err(format!(
                "PAYMENT_STATE_CONFLICT: expected {:?}, found {:?}",
                expected, attempt.status
            ));
        }
        attempt.status = next;
        attempt.failure_code = failure_code.map(str::to_string);
        attempt.failure_message = failure_message.map(str::to_string);
        attempt.updated_at_unix = updated_at_unix;
        Ok(attempt.clone())
    }

    async fn settle_attempt_from_query(
        &self,
        tenant_id: &str,
        transition: AttemptTransition,
        provider_trade_no: &str,
        settlement_event: EventEnvelope,
        enqueue_event: EventEnvelope,
    ) -> Result<PaymentAttemptRecord, String> {
        let mut attempts = self.attempts.lock().await;
        let attempt = attempts
            .get_mut(&(
                tenant_id.to_string(),
                transition.attempt_id.as_str().to_string(),
            ))
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        if attempt.status != transition.expected {
            return Err("PAYMENT_STATE_CONFLICT: reconcile expected state mismatch".into());
        }
        attempt.status = transition.next;
        attempt.updated_at_unix = transition.updated_at_unix;
        attempt.paid_at_unix = transition.paid_at_unix;
        attempt.provider_trade_no = Some(provider_trade_no.to_string());
        let updated = attempt.clone();
        drop(attempts);
        let mut outbox = self.outbox.lock().await;
        if !outbox.iter().any(|event| event.id == settlement_event.id) {
            outbox.push(settlement_event);
        }
        if !outbox.iter().any(|event| event.id == enqueue_event.id) {
            outbox.push(enqueue_event);
        }
        Ok(updated)
    }

    async fn finish_attempt_submission(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        next: PaymentAttemptStatus,
        provider_trade_no: Option<&str>,
        action: Option<&PaymentAction>,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentAttemptRecord, String> {
        let mut guard = self.attempts.lock().await;
        let attempt = guard
            .get_mut(&(tenant_id.to_string(), attempt_id.as_str().to_string()))
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        if attempt.status != PaymentAttemptStatus::Submitting {
            return Err(format!(
                "PAYMENT_STATE_CONFLICT: expected submitting, found {:?}",
                attempt.status
            ));
        }
        attempt.status = next;
        attempt.provider_trade_no = provider_trade_no.map(str::to_string);
        attempt.client_action_json = action.and_then(|action| serde_json::to_value(action).ok());
        attempt.failure_code = failure_code.map(str::to_string);
        attempt.failure_message = failure_message.map(str::to_string);
        attempt.updated_at_unix = updated_at_unix;
        let updated = attempt.clone();
        drop(guard);
        if let Some(event) = enqueue_event {
            let mut outbox = self.outbox.lock().await;
            if !outbox.iter().any(|existing| existing.id == event.id) {
                outbox.push(event);
            }
        }
        Ok(updated)
    }

    async fn create_notification(
        &self,
        notification: PaymentNotificationRecord,
    ) -> Result<CreateNotificationResult, String> {
        let mut by_event = self.notifications.lock().await;
        let event_key = (
            notification.binding_id.as_str().to_string(),
            notification.provider_event_id.clone(),
        );
        if let Some(existing) = by_event.get(&event_key) {
            return Ok(CreateNotificationResult::Duplicate(existing.clone()));
        }
        by_event.insert(event_key, notification.clone());
        self.notification_ids.lock().await.insert(
            (
                notification.tenant_id.clone(),
                notification.id.as_str().to_string(),
            ),
            notification.clone(),
        );
        Ok(CreateNotificationResult::Created(notification))
    }

    async fn get_notification(
        &self,
        binding_id: &PaymentBindingId,
        provider_event_id: &str,
    ) -> Result<Option<PaymentNotificationRecord>, String> {
        Ok(self
            .notifications
            .lock()
            .await
            .get(&(
                binding_id.as_str().to_string(),
                provider_event_id.to_string(),
            ))
            .cloned())
    }

    async fn get_notification_by_id(
        &self,
        tenant_id: &str,
        notification_id: &PaymentNotificationId,
    ) -> Result<Option<PaymentNotificationRecord>, String> {
        Ok(self
            .notification_ids
            .lock()
            .await
            .get(&(tenant_id.to_string(), notification_id.as_str().to_string()))
            .cloned())
    }

    async fn list_notifications(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentNotificationRecord>, u64), String> {
        let mut rows: Vec<_> = self
            .notification_ids
            .lock()
            .await
            .values()
            .filter(|notification| notification.tenant_id == tenant_id)
            .cloned()
            .collect();
        rows.sort_by_key(|notification| std::cmp::Reverse(notification.created_at_unix));
        let total = rows.len() as u64;
        Ok((
            rows.into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect(),
            total,
        ))
    }

    async fn apply_notification(
        &self,
        notification: PaymentNotificationRecord,
        transition: Option<AttemptTransition>,
        settlement_event: Option<EventEnvelope>,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<CreateNotificationResult, String> {
        let mut by_event = self.notifications.lock().await;
        let event_key = (
            notification.binding_id.as_str().to_string(),
            notification.provider_event_id.clone(),
        );
        if let Some(existing) = by_event.get(&event_key) {
            return Ok(CreateNotificationResult::Duplicate(existing.clone()));
        }
        if let Some(transition) = transition {
            let mut attempts = self.attempts.lock().await;
            let attempt = attempts
                .get_mut(&(
                    notification.tenant_id.clone(),
                    transition.attempt_id.as_str().to_string(),
                ))
                .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
            if attempt.status != transition.expected {
                return Err("PAYMENT_STATE_CONFLICT: callback expected state mismatch".into());
            }
            attempt.status = transition.next;
            attempt.updated_at_unix = transition.updated_at_unix;
            if transition.paid_at_unix.is_some() {
                attempt.paid_at_unix = transition.paid_at_unix;
            }
        }
        by_event.insert(event_key, notification.clone());
        self.notification_ids.lock().await.insert(
            (
                notification.tenant_id.clone(),
                notification.id.as_str().to_string(),
            ),
            notification.clone(),
        );
        let mut outbox = self.outbox.lock().await;
        if let Some(event) = settlement_event {
            if !outbox.iter().any(|existing| existing.id == event.id) {
                outbox.push(event);
            }
        }
        if let Some(event) = enqueue_event {
            if !outbox.iter().any(|existing| existing.id == event.id) {
                outbox.push(event);
            }
        }
        Ok(CreateNotificationResult::Created(notification))
    }

    async fn create_refund(
        &self,
        refund: PaymentRefundRecord,
    ) -> Result<PaymentRefundRecord, String> {
        let mut guard = self.refunds.lock().await;
        if let Some(existing) = guard.values().find(|existing| {
            existing.attempt_id == refund.attempt_id
                && existing.idempotency_key == refund.idempotency_key
        }) {
            return if existing.request_sha256 == refund.request_sha256 {
                Ok(existing.clone())
            } else {
                Err("PAYMENT_IDEMPOTENCY_CONFLICT: refund key reused".into())
            };
        }
        let mut attempts = self.attempts.lock().await;
        let attempt = attempts
            .get(&(
                refund.tenant_id.clone(),
                refund.attempt_id.as_str().to_string(),
            ))
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        if !matches!(
            attempt.status,
            PaymentAttemptStatus::Paid
                | PaymentAttemptStatus::Refunding
                | PaymentAttemptStatus::PartiallyRefunded
        ) {
            return Err("PAYMENT_STATE_CONFLICT: attempt is not refundable".into());
        }
        let reserved: i64 = guard
            .values()
            .filter(|row| {
                row.tenant_id == refund.tenant_id
                    && row.attempt_id == refund.attempt_id
                    && super::refund_reserves_capacity(row)
            })
            .map(|row| row.amount_minor)
            .sum();
        if refund.amount_minor > attempt.amount_minor.saturating_sub(reserved) {
            return Err("PAYMENT_AMOUNT_MISMATCH: refund exceeds remaining amount".into());
        }
        guard.insert(
            (refund.tenant_id.clone(), refund.id.as_str().to_string()),
            refund.clone(),
        );
        let attempt = attempts
            .get_mut(&(
                refund.tenant_id.clone(),
                refund.attempt_id.as_str().to_string(),
            ))
            .expect("attempt locked above");
        attempt.status = PaymentAttemptStatus::Refunding;
        attempt.updated_at_unix = refund.updated_at_unix;
        Ok(refund)
    }

    async fn get_refund(
        &self,
        tenant_id: &str,
        refund_id: &PaymentRefundId,
    ) -> Result<Option<PaymentRefundRecord>, String> {
        Ok(self
            .refunds
            .lock()
            .await
            .get(&(tenant_id.to_string(), refund_id.as_str().to_string()))
            .cloned())
    }

    async fn get_refund_by_out_refund_no(
        &self,
        tenant_id: &str,
        out_refund_no: &str,
    ) -> Result<Option<PaymentRefundRecord>, String> {
        Ok(self
            .refunds
            .lock()
            .await
            .values()
            .find(|refund| refund.tenant_id == tenant_id && refund.out_refund_no == out_refund_no)
            .cloned())
    }

    async fn list_refunds_for_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        Ok(self
            .refunds
            .lock()
            .await
            .values()
            .filter(|refund| refund.tenant_id == tenant_id && &refund.attempt_id == attempt_id)
            .cloned()
            .collect())
    }

    async fn list_refunds(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentRefundRecord>, u64), String> {
        let mut rows: Vec<_> = self
            .refunds
            .lock()
            .await
            .values()
            .filter(|refund| refund.tenant_id == tenant_id)
            .cloned()
            .collect();
        rows.sort_by_key(|refund| std::cmp::Reverse(refund.created_at_unix));
        let total = rows.len() as u64;
        Ok((
            rows.into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect(),
            total,
        ))
    }

    async fn list_stale_submitting_refunds(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let mut rows: Vec<_> = self
            .refunds
            .lock()
            .await
            .values()
            .filter(|refund| {
                matches!(
                    refund.status,
                    PaymentRefundStatus::Submitting
                        | PaymentRefundStatus::Pending
                        | PaymentRefundStatus::Unknown
                ) && refund.updated_at_unix <= cutoff_unix
            })
            .cloned()
            .collect();
        rows.sort_by_key(|refund| refund.updated_at_unix);
        rows.truncate(limit as usize);
        Ok(rows)
    }

    async fn update_refund(
        &self,
        refund: PaymentRefundRecord,
        expected_status: PaymentRefundStatus,
    ) -> Result<PaymentRefundRecord, String> {
        let mut guard = self.refunds.lock().await;
        let key = (refund.tenant_id.clone(), refund.id.as_str().to_string());
        let existing = guard
            .get(&key)
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        if existing.status != expected_status {
            return Err("PAYMENT_STATE_CONFLICT: refund state mismatch".into());
        }
        guard.insert(key, refund.clone());
        Ok(refund)
    }

    async fn apply_refund_result(
        &self,
        refund: PaymentRefundRecord,
        expected_status: PaymentRefundStatus,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentRefundRecord, String> {
        let attempt_amount = {
            let attempts = self.attempts.lock().await;
            attempts
                .get(&(
                    refund.tenant_id.clone(),
                    refund.attempt_id.as_str().to_string(),
                ))
                .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?
                .amount_minor
        };
        let mut refunds = self.refunds.lock().await;
        let key = (refund.tenant_id.clone(), refund.id.as_str().to_string());
        let existing = refunds
            .get(&key)
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        if existing.status != expected_status {
            return Err("PAYMENT_STATE_CONFLICT: refund state mismatch".into());
        }
        if refund.status == PaymentRefundStatus::Succeeded {
            let succeeded_others: i64 = refunds
                .values()
                .filter(|row| {
                    row.tenant_id == refund.tenant_id
                        && row.attempt_id == refund.attempt_id
                        && row.id != refund.id
                        && row.status == PaymentRefundStatus::Succeeded
                })
                .map(|row| row.amount_minor)
                .sum();
            if succeeded_others.saturating_add(refund.amount_minor) > attempt_amount {
                return Err(format!(
                    "PAYMENT_AMOUNT_MISMATCH: refund total {} exceeds paid amount {attempt_amount}",
                    succeeded_others.saturating_add(refund.amount_minor)
                ));
            }
        }
        refunds.insert(key, refund.clone());
        let succeeded: i64 = refunds
            .values()
            .filter(|row| {
                row.tenant_id == refund.tenant_id
                    && row.attempt_id == refund.attempt_id
                    && row.status == PaymentRefundStatus::Succeeded
            })
            .map(|row| row.amount_minor)
            .sum();
        let has_active = refunds.values().any(|row| {
            row.tenant_id == refund.tenant_id
                && row.attempt_id == refund.attempt_id
                && matches!(
                    row.status,
                    PaymentRefundStatus::Submitting
                        | PaymentRefundStatus::Pending
                        | PaymentRefundStatus::Unknown
                )
        });
        drop(refunds);
        let mut attempts = self.attempts.lock().await;
        let attempt = attempts
            .get_mut(&(
                refund.tenant_id.clone(),
                refund.attempt_id.as_str().to_string(),
            ))
            .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        attempt.status = if succeeded >= attempt.amount_minor {
            PaymentAttemptStatus::Refunded
        } else if has_active {
            PaymentAttemptStatus::Refunding
        } else if succeeded > 0 {
            PaymentAttemptStatus::PartiallyRefunded
        } else {
            PaymentAttemptStatus::Paid
        };
        attempt.updated_at_unix = refund.updated_at_unix;
        drop(attempts);
        if let Some(event) = enqueue_event {
            let mut outbox = self.outbox.lock().await;
            if !outbox.iter().any(|existing| existing.id == event.id) {
                outbox.push(event);
            }
        }
        Ok(refund)
    }

    async fn append_outbox(&self, event: EventEnvelope) -> Result<(), String> {
        let mut outbox = self.outbox.lock().await;
        if !outbox.iter().any(|existing| existing.id == event.id) {
            outbox.push(event);
        }
        Ok(())
    }

    async fn payment_health(
        &self,
        tenant_id: &str,
        now_unix: u64,
    ) -> Result<PaymentHealth, String> {
        let pending_cutoff = now_unix.saturating_sub(2_100);
        let unknown_cutoff = now_unix.saturating_sub(900);
        let refund_cutoff = now_unix.saturating_sub(1_800);
        let notification_cutoff = now_unix.saturating_sub(3_600);
        let pending_over_35m = self
            .attempts
            .lock()
            .await
            .values()
            .filter(|attempt| {
                attempt.tenant_id == tenant_id
                    && attempt.status == PaymentAttemptStatus::Pending
                    && attempt.created_at_unix <= pending_cutoff
            })
            .count() as u64;
        let unknown_over_15m = self
            .attempts
            .lock()
            .await
            .values()
            .filter(|attempt| {
                attempt.tenant_id == tenant_id
                    && attempt.status == PaymentAttemptStatus::Unknown
                    && attempt.created_at_unix <= unknown_cutoff
            })
            .count() as u64;
        let refund_pending_over_30m = self
            .refunds
            .lock()
            .await
            .values()
            .filter(|refund| {
                refund.tenant_id == tenant_id
                    && matches!(
                        refund.status,
                        PaymentRefundStatus::Submitting
                            | PaymentRefundStatus::Pending
                            | PaymentRefundStatus::Unknown
                    )
                    && refund.created_at_unix <= refund_cutoff
            })
            .count() as u64;
        let notifications_last_hour = self
            .notifications
            .lock()
            .await
            .values()
            .filter(|notification| {
                notification.tenant_id == tenant_id
                    && notification.created_at_unix >= notification_cutoff
            })
            .count() as u64;
        Ok(PaymentHealth {
            pending_over_35m,
            unknown_over_15m,
            refund_pending_over_30m,
            notifications_last_hour,
        })
    }

    async fn list_attempts_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let mut rows: Vec<_> = self
            .attempts
            .lock()
            .await
            .values()
            .filter(|attempt| {
                attempt.tenant_id == tenant_id
                    && attempt.created_at_unix >= from_unix
                    && attempt.created_at_unix < to_unix
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            a.created_at_unix
                .cmp(&b.created_at_unix)
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });
        rows.truncate(limit as usize);
        Ok(rows)
    }

    async fn list_refunds_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let mut rows: Vec<_> = self
            .refunds
            .lock()
            .await
            .values()
            .filter(|refund| {
                refund.tenant_id == tenant_id
                    && refund.created_at_unix >= from_unix
                    && refund.created_at_unix < to_unix
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            a.created_at_unix
                .cmp(&b.created_at_unix)
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });
        rows.truncate(limit as usize);
        Ok(rows)
    }
}
