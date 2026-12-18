//! Host bridge from commerce order events to the messaging inbox.

use async_trait::async_trait;
use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext, ModuleId};
use forge_module_mall::MallNotifier;
use forge_module_messaging::MessagingPublisherSlot;
use forge_module_messaging_api::{
    Channel, MessagePublisher, Recipient, RecipientKind, RecipientNotifyRequest,
};

pub struct HostMallNotifier {
    publisher: MessagingPublisherSlot,
}

impl HostMallNotifier {
    pub fn new(publisher: MessagingPublisherSlot) -> Self {
        Self { publisher }
    }
}

#[async_trait]
impl MallNotifier for HostMallNotifier {
    async fn notify_order(
        &self,
        tenant_id: &str,
        member_id: &str,
        title: &str,
        body: &str,
        link: Option<&str>,
    ) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let key = IdempotencyKey::new(format!("mall-notify-{tenant_id}-{member_id}-{now}"))
            .map_err(|error| error.to_string())?;
        let ctx = ModuleContext {
            identity: Identity::default(),
            tenant: forge_kernel::core::TenantId::new(tenant_id).ok(),
            trace_id: format!("mall-notify-{now}"),
            actor: ActorKind::System {
                module: ModuleId::new("forge.module.mall"),
            },
        };
        let request = RecipientNotifyRequest {
            recipient: Recipient {
                kind: RecipientKind::Member,
                id: member_id.to_string(),
                data_scope: forge_module_messaging_api::InboxDataScope::Tenant,
                tenant_id: tenant_id.to_string(),
            },
            title: title.to_string(),
            body: body.to_string(),
            level: "info".into(),
            link: link.map(str::to_string),
            category: None,
            source_module: Some(ModuleId::new("forge.module.mall").as_str().to_string()),
            channels: vec![Channel::InApp],
        };
        self.publisher
            .0
            .notify_recipient(&ctx, &key, request)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}
