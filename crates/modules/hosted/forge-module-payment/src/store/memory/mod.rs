use super::{
    AttemptTransition, CreateAttemptResult, CreateNotificationResult, PaymentHealth, PaymentStore,
};
use crate::config_scope::PaymentConfigScope;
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

use super::refund_reserves_capacity;
use super::{
    PaymentAttempts, PaymentBindings, PaymentNotifications, PaymentRefunds, PaymentReporting,
};

mod attempts;
mod bindings;
mod notifications;
mod refunds;
mod reporting;

impl PaymentStore for MemoryPaymentStore {}

#[derive(Default)]
pub struct MemoryPaymentStore {
    bindings: Mutex<BTreeMap<String, (PaymentConfigScope, PaymentBindingRecord)>>,
    methods: Mutex<BTreeMap<(String, String), (PaymentConfigScope, PaymentMethodRecord)>>,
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
