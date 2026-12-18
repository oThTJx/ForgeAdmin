use super::*;

#[async_trait::async_trait]
impl PaymentNotifications for MemoryPaymentStore {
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
}
