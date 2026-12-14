use super::*;

#[async_trait::async_trait]
impl PaymentAttempts for MemoryPaymentStore {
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
}
