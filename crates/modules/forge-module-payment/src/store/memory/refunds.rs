use super::*;

#[async_trait::async_trait]
impl PaymentRefunds for MemoryPaymentStore {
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
}
