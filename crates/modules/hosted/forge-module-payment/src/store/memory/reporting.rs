use super::*;

#[async_trait::async_trait]
impl PaymentReporting for MemoryPaymentStore {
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
