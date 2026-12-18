//! System transactional channel delivery worker (design §5.4 / Task 36).
//!
//! Reads only `system_channel.*` deployment settings (or `FORGE_SYSTEM_*` env
//! fallback) — never tenant business connection config.

use forge_module_messaging_api::{EmailMessage, EmailTransport, TemplateCatalog};
use forge_module_settings::SettingsService;
use forge_module_system::PlatformInviteLedger;
use forge_messaging_smtp::{SmtpConfig, SmtpEmailTransport, SmtpTls};
use serde_json::Value as JsonValue;
use std::sync::Arc;
use std::time::Duration;

const ACTIVATION_BATCH: usize = 20;

async fn setting_string(settings: &SettingsService, key: &str) -> Result<String, String> {
    match settings.deployment_or_env(key).await {
        Ok(JsonValue::String(value)) => Ok(value),
        Ok(_) => Err(format!("settings key `{key}` is not a string")),
        Err(error) => Err(format!("settings key `{key}`: {error}")),
    }
}

async fn setting_i64(settings: &SettingsService, key: &str) -> Result<i64, String> {
    match settings.deployment_or_env(key).await {
        Ok(JsonValue::Number(value)) => value
            .as_i64()
            .ok_or_else(|| format!("settings key `{key}` is not an integer")),
        Ok(_) => Err(format!("settings key `{key}` is not an integer")),
        Err(error) => Err(format!("settings key `{key}`: {error}")),
    }
}

async fn setting_bool(settings: &SettingsService, key: &str) -> Result<bool, String> {
    match settings.deployment_or_env(key).await {
        Ok(JsonValue::Bool(value)) => Ok(value),
        Ok(_) => Err(format!("settings key `{key}` is not a boolean")),
        Err(error) => Err(format!("settings key `{key}`: {error}")),
    }
}

/// Build the SMTP transport from `system_channel.*` deployment settings. Returns
/// `Ok(None)` when no host is configured.
pub async fn build_transport(
    settings: &SettingsService,
    templates: Arc<dyn TemplateCatalog>,
) -> Result<Option<Arc<dyn EmailTransport>>, String> {
    let host = setting_string(settings, "system_channel.smtp.host")
        .await?
        .trim()
        .to_string();
    if host.is_empty() {
        return Ok(None);
    }
    let port = setting_i64(settings, "system_channel.smtp.port").await?;
    let port = u16::try_from(port).map_err(|_| "system_channel.smtp.port out of range".to_string())?;
    let secure = setting_bool(settings, "system_channel.smtp.secure").await?;
    let username = setting_string(settings, "system_channel.smtp.username")
        .await?
        .trim()
        .to_string();
    let password = setting_string(settings, "system_channel.smtp.password").await?;
    let from = setting_string(settings, "system_channel.smtp.from")
        .await?
        .trim()
        .to_string();
    if from.is_empty() {
        return Err("system_channel.smtp.from is required".into());
    }
    let username = (!username.is_empty()).then_some(username);
    let password = (!password.trim().is_empty()).then_some(password);
    if username.is_some() != password.is_some() {
        return Err("system_channel smtp username/password must be set together".into());
    }
    let cfg = SmtpConfig {
        host,
        port,
        username,
        password,
        from,
        from_name: None,
        tls: if secure {
            SmtpTls::Wrapper
        } else {
            SmtpTls::StartTls
        },
        reply_to: None,
        connection_timeout: Duration::from_secs(10),
        timeout: Duration::from_secs(20),
    };
    let transport = SmtpEmailTransport::shared(&cfg, templates)
        .map_err(|error| format!("smtp transport: {error}"))?;
    Ok(Some(transport))
}

async fn deliver_event(
    transport: &dyn EmailTransport,
    event: &forge_module_system::InviteOutboxEvent,
    public_url: Option<&str>,
) -> Result<(), String> {
    let token = event
        .payload
        .get("token")
        .and_then(|value| value.as_str())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "activation event has no token".to_string())?;
    let link = public_url.map(|base| {
        format!(
            "{}/set-password?token={}",
            base.trim_end_matches('/'),
            urlencode(token)
        )
    });
    let mut text = format!("Your Forge account activation token: {token}");
    if let Some(link) = link {
        text.push_str(&format!("\nSet your password: {link}"));
    }
    let message = EmailMessage {
        to: event.email.clone(),
        subject: "Activate your Forge account".into(),
        text,
        html: None,
        reply_to: None,
        list_unsubscribe: None,
        auto_submitted: true,
        message_id: None,
    };
    transport
        .send(&message)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn urlencode(raw: &str) -> String {
    raw.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// Deliver one batch of pending activation emails. Returns how many were sent.
pub async fn deliver_once(
    ledger: &PlatformInviteLedger,
    settings: &SettingsService,
    templates: Arc<dyn TemplateCatalog>,
    public_url: Option<&str>,
) -> Result<usize, String> {
    let events = ledger.claim_pending_events(ACTIVATION_BATCH).await?;
    if events.is_empty() {
        return Ok(0);
    }
    let transport = match build_transport(settings, templates).await {
        Ok(Some(transport)) => transport,
        Ok(None) => {
            let error = "system_channel.smtp.host is not configured";
            for event in &events {
                let _ = ledger.mark_failed(&event.id, error).await;
            }
            return Err(error.into());
        }
        Err(error) => {
            for event in &events {
                let _ = ledger.mark_failed(&event.id, &error).await;
            }
            return Err(error);
        }
    };
    let mut delivered = 0;
    for event in &events {
        match deliver_event(transport.as_ref(), event, public_url).await {
            Ok(()) => {
                ledger.mark_delivered(&event.id).await?;
                delivered += 1;
            }
            Err(error) => {
                tracing::warn!(event_id = %event.id, error = %error, "activation delivery failed");
                ledger.mark_failed(&event.id, &error).await?;
            }
        }
    }
    Ok(delivered)
}

/// Spawn the activation worker loop when the process role includes workers.
pub fn start(
    plan: &forge_kernel::runtime::RuntimeRolePlan,
    ledger: Arc<PlatformInviteLedger>,
    settings: Arc<SettingsService>,
    templates: Arc<dyn TemplateCatalog>,
    public_url: Option<String>,
    roles: &mut crate::runtime::RoleRuntime,
) {
    if !plan.workers {
        tracing::info!("process role: activation worker disabled");
        return;
    }
    let cancel = forge_kernel::core::Cancellation::new();
    let cancel_loop = cancel.clone();
    let handle = tokio::spawn(async move {
        let idle = Duration::from_secs(1);
        while !cancel_loop.is_cancelled() {
            match deliver_once(&ledger, &settings, templates.clone(), public_url.as_deref()).await {
                Ok(n) if n == 0 => {
                    tokio::select! {
                        _ = cancel_loop.cancelled() => break,
                        _ = tokio::time::sleep(idle) => {}
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(error = %error, "activation worker delivery failed");
                    tokio::select! {
                        _ = cancel_loop.cancelled() => break,
                        _ = tokio::time::sleep(idle) => {}
                    }
                }
            }
        }
    });
    roles.activation = Some((cancel, handle));
    tracing::info!("process role: activation worker started");
}
