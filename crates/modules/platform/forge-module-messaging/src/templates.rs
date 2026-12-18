//! Template store, seeds, and catalog-backed rendering.

use crate::render::render_template;
use forge_module_messaging_api::{
    ApiError, Channel, MessageCategory, MessageIntent, MessageLocale, MessageTemplate,
    RenderedMessage, SmsOptOut, SmsTemplateMapping, TemplateCatalog, TemplateFuture,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Mutex;

fn sql_lit(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "''"))
}

fn sql_json(value: &serde_json::Value) -> String {
    format!("{}::jsonb", sql_lit(&value.to_string()))
}

/// Idempotent built-in template seed appended to the schema baseline.
pub fn template_seed_sql() -> String {
    let mut sql = String::new();
    for row in seed_templates() {
        let subject = row
            .subject
            .as_deref()
            .map(sql_lit)
            .unwrap_or_else(|| "NULL".into());
        let html = row
            .html_body
            .as_deref()
            .map(sql_lit)
            .unwrap_or_else(|| "NULL".into());
        let variables = sql_json(&json!(row.variables));
        let sms_mapping = row
            .sms_mapping
            .as_ref()
            .and_then(|m| serde_json::to_value(m).ok())
            .map(|v| sql_json(&v))
            .unwrap_or_else(|| "NULL".into());
        sql.push_str(&format!(
            r#"
INSERT INTO messaging_templates
  (id, tenant_id, template_key, channel, locale, category, intent, subject, text_body,
   html_body, variables, sms_mapping, enabled, version, updated_at, created_at)
VALUES (
  {id}, {tenant}, {key}, {channel}, {locale}, {category}, {intent}, {subject}, {text},
  {html}, {variables}, {sms_mapping}, {enabled}, 1,
  EXTRACT(EPOCH FROM NOW())::BIGINT, EXTRACT(EPOCH FROM NOW())::BIGINT
)
ON CONFLICT (tenant_id, template_key, channel, locale) DO NOTHING;
"#,
            id = sql_lit(&row.id),
            tenant = sql_lit(&row.tenant_id),
            key = sql_lit(&row.template_key),
            channel = sql_lit(row.channel.as_str()),
            locale = sql_lit(row.locale.as_str()),
            category = sql_lit(row.category.as_str()),
            intent = sql_lit(row.intent.as_str()),
            subject = subject,
            text = sql_lit(&row.text_body),
            html = html,
            variables = variables,
            sms_mapping = sms_mapping,
            enabled = if row.enabled { "TRUE" } else { "FALSE" },
        ));
    }
    sql
}

pub type TemplateStoreFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'a>>;

pub trait TemplateStore: Send + Sync {
    fn get<'a>(
        &'a self,
        key: &'a str,
        channel: Channel,
        locale: MessageLocale,
        tenant_id: &'a str,
    ) -> TemplateStoreFuture<'a, Option<MessageTemplate>>;
    fn get_by_id<'a>(
        &'a self,
        id: &'a str,
        tenant_id: &'a str,
    ) -> TemplateStoreFuture<'a, Option<MessageTemplate>>;
    fn list<'a>(&'a self, tenant_id: &'a str) -> TemplateStoreFuture<'a, Vec<MessageTemplate>>;
    fn upsert<'a>(&'a self, row: MessageTemplate) -> TemplateStoreFuture<'a, MessageTemplate>;
    fn delete<'a>(&'a self, id: &'a str, tenant_id: &'a str) -> TemplateStoreFuture<'a, bool>;
}

#[derive(Default)]
pub struct MemoryTemplateStore {
    pub(crate) rows: Mutex<Vec<MessageTemplate>>,
}

impl MemoryTemplateStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seeded() -> Self {
        let store = Self::new();
        *store.rows.lock().unwrap_or_else(|e| e.into_inner()) = seed_templates();
        store
    }
}

impl TemplateStore for MemoryTemplateStore {
    fn get<'a>(
        &'a self,
        key: &'a str,
        channel: Channel,
        locale: MessageLocale,
        tenant_id: &'a str,
    ) -> TemplateStoreFuture<'a, Option<MessageTemplate>> {
        let found = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|row| {
                row.tenant_id == tenant_id
                    && row.template_key == key
                    && row.channel == channel
                    && row.locale == locale
                    && row.enabled
            })
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn get_by_id<'a>(
        &'a self,
        id: &'a str,
        tenant_id: &'a str,
    ) -> TemplateStoreFuture<'a, Option<MessageTemplate>> {
        let found = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|row| row.id == id && row.tenant_id == tenant_id)
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn list<'a>(&'a self, tenant_id: &'a str) -> TemplateStoreFuture<'a, Vec<MessageTemplate>> {
        let rows: Vec<MessageTemplate> = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|row| row.tenant_id == tenant_id)
            .cloned()
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn upsert<'a>(&'a self, row: MessageTemplate) -> TemplateStoreFuture<'a, MessageTemplate> {
        let mut guard = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.iter_mut().find(|r| r.id == row.id) {
            *existing = row.clone();
        } else {
            guard.push(row.clone());
        }
        Box::pin(async move { Ok(row) })
    }

    fn delete<'a>(&'a self, id: &'a str, tenant_id: &'a str) -> TemplateStoreFuture<'a, bool> {
        let mut guard = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|r| !(r.id == id && r.tenant_id == tenant_id));
        let removed = guard.len() < before;
        Box::pin(async move { Ok(removed) })
    }
}

/// Catalog façade over a [`TemplateStore`] with locale fallback exact → zh.
pub struct TemplateService {
    store: std::sync::Arc<dyn TemplateStore>,
}

impl TemplateService {
    pub fn new(store: std::sync::Arc<dyn TemplateStore>) -> Self {
        Self { store }
    }

    pub fn seeded_memory() -> Self {
        Self::new(std::sync::Arc::new(MemoryTemplateStore::seeded()))
    }

    pub fn store(&self) -> &std::sync::Arc<dyn TemplateStore> {
        &self.store
    }
}

/// Structural checks before preview / test-send (and Admin write gates).
pub fn validate_template(template: &MessageTemplate) -> Result<(), ApiError> {
    if template
        .html_body
        .as_ref()
        .is_some_and(|h| !h.trim().is_empty())
        && template.text_body.trim().is_empty()
    {
        return Err(ApiError::Invalid(
            "html_body requires a non-empty text_body".into(),
        ));
    }
    if template.intent.is_marketing()
        && template.channel == Channel::Email
        && !template.variables.iter().any(|v| v == "unsubscribe_url")
    {
        return Err(ApiError::Invalid(
            "marketing email templates require unsubscribe_url variable".into(),
        ));
    }
    if template.intent.is_marketing() && template.channel == Channel::Sms {
        let Some(mapping) = template.sms_mapping.as_ref() else {
            return Err(ApiError::Invalid(
                "marketing SMS templates require sms_mapping".into(),
            ));
        };
        match &mapping.opt_out {
            None => {
                return Err(ApiError::Invalid(
                    "marketing SMS mapping requires opt_out (Link)".into(),
                ));
            }
            Some(SmsOptOut::CarrierKeyword) => {
                return Err(ApiError::Invalid(
                    "CarrierKeyword SMS opt-out is not supported yet (product gap); use Link"
                        .into(),
                ));
            }
            Some(SmsOptOut::Link { param_key }) => {
                if param_key.trim().is_empty() {
                    return Err(ApiError::Invalid(
                        "marketing SMS Link opt_out requires param_key".into(),
                    ));
                }
            }
        }
    }
    Ok(())
}

impl TemplateCatalog for TemplateService {
    fn render<'a>(
        &'a self,
        key: &'a str,
        channel: Channel,
        locale: MessageLocale,
        tenant_id: &'a str,
        vars: &'a BTreeMap<String, String>,
    ) -> TemplateFuture<'a, RenderedMessage> {
        Box::pin(async move {
            let template = match self
                .store
                .get(key, channel, locale, tenant_id)
                .await
                .map_err(ApiError::Internal)?
            {
                Some(t) => t,
                None if locale != MessageLocale::Zh => self
                    .store
                    .get(key, channel, MessageLocale::Zh, tenant_id)
                    .await
                    .map_err(ApiError::Internal)?
                    .ok_or_else(|| {
                        ApiError::Invalid(format!(
                            "template '{key}' / {} / {} not found",
                            match channel {
                                Channel::Email => "email",
                                Channel::Sms => "sms",
                                Channel::InApp => "in_app",
                            },
                            locale.as_str()
                        ))
                    })?,
                None => {
                    return Err(ApiError::Invalid(format!(
                        "template '{key}' / {} / {} not found",
                        match channel {
                            Channel::Email => "email",
                            Channel::Sms => "sms",
                            Channel::InApp => "in_app",
                        },
                        locale.as_str()
                    )));
                }
            };
            render_template(&template, vars)
        })
    }
}

/// Built-in seed set (zh + en for each key/channel in the design table).
pub fn seed_templates() -> Vec<MessageTemplate> {
    let mut rows = Vec::new();
    for locale in [MessageLocale::Zh, MessageLocale::En] {
        let (subj_v, text_v, html_v) = match locale {
            MessageLocale::Zh => (
                "验证码 {{code}}",
                "您的验证码是 {{code}}，{{ttl_minutes}} 分钟内有效。",
                "<p>您的验证码是 <strong>{{code}}</strong>，{{ttl_minutes}} 分钟内有效。</p>",
            ),
            MessageLocale::En => (
                "Your Forge verification code",
                "Your Forge verification code is {{code}}. It expires in {{ttl_minutes}} minutes.",
                "<p>Your Forge verification code is <strong>{{code}}</strong>. It expires in {{ttl_minutes}} minutes.</p>",
            ),
        };
        rows.push(tpl(
            "verification.code",
            Channel::Email,
            locale,
            MessageCategory::Security,
            MessageIntent::Transactional,
            Some(subj_v),
            text_v,
            Some(html_v),
            &["code", "ttl_minutes"],
        ));
        rows.push(tpl(
            "verification.code",
            Channel::Sms,
            locale,
            MessageCategory::Security,
            MessageIntent::Transactional,
            None,
            text_v,
            None,
            &["code", "ttl_minutes"],
        ));

        let (subj_g, text_g, html_g) = match locale {
            MessageLocale::Zh => ("{{title}}", "{{body}}", "<p>{{body}}</p>"),
            MessageLocale::En => ("{{title}}", "{{body}}", "<p>{{body}}</p>"),
        };
        rows.push(tpl(
            "notification.generic",
            Channel::Email,
            locale,
            MessageCategory::Ops,
            MessageIntent::Transactional,
            Some(subj_g),
            text_g,
            Some(html_g),
            &["title", "body"],
        ));

        let (subj_b, text_b, html_b) = match locale {
            MessageLocale::Zh => (
                "{{title}}",
                "{{body}}\n\n取消订阅: {{unsubscribe_url}}",
                "<p>{{body}}</p><p><a href=\"{{unsubscribe_url}}\">取消订阅</a></p>",
            ),
            MessageLocale::En => (
                "{{title}}",
                "{{body}}\n\nUnsubscribe: {{unsubscribe_url}}",
                "<p>{{body}}</p><p><a href=\"{{unsubscribe_url}}\">Unsubscribe</a></p>",
            ),
        };
        rows.push(tpl(
            "notification.broadcast",
            Channel::Email,
            locale,
            MessageCategory::Announce,
            MessageIntent::Marketing,
            Some(subj_b),
            text_b,
            Some(html_b),
            &["title", "body", "unsubscribe_url"],
        ));

        rows.push(tpl(
            "notification.transactional",
            Channel::Sms,
            locale,
            MessageCategory::Ops,
            MessageIntent::Transactional,
            None,
            "{{body}}",
            None,
            &["body"],
        ));
        rows.push(tpl(
            "notification.broadcast",
            Channel::Sms,
            locale,
            MessageCategory::Announce,
            MessageIntent::Marketing,
            None,
            "{{body}}",
            None,
            &["body"],
        ));
    }
    rows
}

fn tpl(
    key: &str,
    channel: Channel,
    locale: MessageLocale,
    category: MessageCategory,
    intent: MessageIntent,
    subject: Option<&str>,
    text: &str,
    html: Option<&str>,
    variables: &[&str],
) -> MessageTemplate {
    MessageTemplate {
        id: format!("tpl:{key}:{}:{}", channel.as_str(), locale.as_str()),
        tenant_id: forge_kernel::core::SINGLE_TENANT_ID.to_string(),
        template_key: key.into(),
        channel,
        locale,
        category,
        intent,
        subject: subject.map(str::to_string),
        text_body: text.into(),
        html_body: html.map(str::to_string),
        variables: variables.iter().map(|s| (*s).to_string()).collect(),
        sms_mapping: None,
        enabled: true,
        version: 1,
    }
}

fn campaign_email_vars(
    campaign: &crate::campaign::CampaignRecord,
    unsubscribe_url: Option<&str>,
) -> (
    MessageIntent,
    MessageLocale,
    &'static str,
    BTreeMap<String, String>,
) {
    let category = MessageCategory::parse(&campaign.category);
    let intent = category.intent();
    let locale = MessageLocale::parse(&campaign.locale).unwrap_or_default();
    let key = match intent {
        MessageIntent::Marketing => "notification.broadcast",
        MessageIntent::Transactional => "notification.generic",
    };
    let mut vars = BTreeMap::new();
    vars.insert("title".into(), campaign.title.clone());
    vars.insert("body".into(), campaign.body.clone());
    if intent.is_marketing() {
        vars.insert(
            "unsubscribe_url".into(),
            unsubscribe_url
                .unwrap_or("https://example.invalid/unsubscribe")
                .to_string(),
        );
    }
    (intent, locale, key, vars)
}

/// Sync helper for unit tests (uses seeded store lookup + render).
pub fn campaign_email_payload(
    campaign: &crate::campaign::CampaignRecord,
    store: &MemoryTemplateStore,
) -> Result<RenderedMessage, ApiError> {
    let (_intent, locale, key, vars) = campaign_email_vars(campaign, None);
    let rows = store.rows.lock().unwrap_or_else(|e| e.into_inner());
    let template = rows
        .iter()
        .find(|row| {
            row.tenant_id == campaign.tenant_id
                && row.template_key == key
                && row.channel == Channel::Email
                && (row.locale == locale || row.locale == MessageLocale::Zh)
                && row.enabled
        })
        .cloned()
        .ok_or_else(|| ApiError::Invalid(format!("template '{key}' not found")))?;
    // Prefer exact locale when both matched; re-find exact first.
    let template = rows
        .iter()
        .find(|row| {
            row.tenant_id == campaign.tenant_id
                && row.template_key == key
                && row.channel == Channel::Email
                && row.locale == locale
                && row.enabled
        })
        .cloned()
        .unwrap_or(template);
    render_template(&template, &vars)
}

/// Async variant used by fan-out.
pub async fn campaign_email_payload_async(
    campaign: &crate::campaign::CampaignRecord,
    catalog: &dyn TemplateCatalog,
    unsubscribe_url: Option<&str>,
) -> Result<RenderedMessage, ApiError> {
    let (_intent, locale, key, vars) = campaign_email_vars(campaign, unsubscribe_url);
    catalog
        .render(key, Channel::Email, locale, &campaign.tenant_id, &vars)
        .await
}

pub fn rendered_email_json(
    rendered: &RenderedMessage,
    address: Option<&str>,
    unsubscribe_url: Option<&str>,
) -> serde_json::Value {
    json!({
        "email": {
            "subject": rendered.subject,
            "text": rendered.text,
            "html": rendered.html,
            "list_unsubscribe": unsubscribe_url,
        },
        "address": address,
        "unsubscribe_url": unsubscribe_url,
    })
}

/// Validate marketing SMS mapping/opt-out and return the mapping for delivery.
pub fn require_sms_mapping(
    template: &MessageTemplate,
    intent: MessageIntent,
) -> Result<SmsTemplateMapping, ApiError> {
    let Some(mapping) = template.sms_mapping.clone() else {
        return Err(ApiError::Invalid(
            "SMS template requires provider mapping".into(),
        ));
    };
    if intent.is_marketing() {
        match &mapping.opt_out {
            None => {
                return Err(ApiError::Invalid(
                    "marketing SMS mapping requires opt_out (Link)".into(),
                ));
            }
            Some(SmsOptOut::CarrierKeyword) => {
                return Err(ApiError::Invalid(
                    "CarrierKeyword SMS opt-out is not supported yet (product gap); use Link"
                        .into(),
                ));
            }
            Some(SmsOptOut::Link { param_key }) => {
                if param_key.trim().is_empty() {
                    return Err(ApiError::Invalid(
                        "marketing SMS Link opt_out requires param_key".into(),
                    ));
                }
            }
        }
    }
    Ok(mapping)
}

/// Build ordered SMS provider params, injecting a per-recipient unsubscribe URL for Link mode.
pub fn sms_delivery_params(
    mapping: &SmsTemplateMapping,
    sms_params: &BTreeMap<String, String>,
    unsubscribe_url: Option<&str>,
) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = mapping
        .param_keys
        .iter()
        .map(|key| {
            (
                key.clone(),
                sms_params.get(key).cloned().unwrap_or_default(),
            )
        })
        .collect();
    if let (Some(SmsOptOut::Link { param_key }), Some(url)) = (&mapping.opt_out, unsubscribe_url) {
        if let Some(slot) = pairs.iter_mut().find(|(k, _)| k == param_key) {
            slot.1 = url.to_string();
        } else {
            pairs.push((param_key.clone(), url.to_string()));
        }
    }
    pairs
}

pub fn rendered_sms_json(
    mapping: &SmsTemplateMapping,
    params: &[(String, String)],
    text: &str,
    address: Option<&str>,
) -> serde_json::Value {
    json!({
        "sms": {
            "template_code": mapping.template_code,
            "provider_key": mapping.provider_key,
            "params": params.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>(),
            "param_pairs": params.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        },
        "address": address,
        "text": text,
    })
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;

    pub struct PgTemplateStore {
        db: PgDatabase,
    }

    impl PgTemplateStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    fn channel_str(ch: Channel) -> &'static str {
        match ch {
            Channel::Email => "email",
            Channel::Sms => "sms",
            Channel::InApp => "in_app",
        }
    }

    fn parse_channel(raw: &str) -> Option<Channel> {
        match raw {
            "email" => Some(Channel::Email),
            "sms" => Some(Channel::Sms),
            _ => None,
        }
    }

    #[derive(sqlx::FromRow)]
    struct Row {
        id: String,
        tenant_id: String,
        template_key: String,
        channel: String,
        locale: String,
        category: String,
        intent: String,
        subject: Option<String>,
        text_body: String,
        html_body: Option<String>,
        variables: serde_json::Value,
        sms_mapping: Option<serde_json::Value>,
        enabled: bool,
        version: i32,
    }

    fn map_row(r: Row) -> Option<MessageTemplate> {
        Some(MessageTemplate {
            id: r.id,
            tenant_id: r.tenant_id,
            template_key: r.template_key,
            channel: parse_channel(&r.channel)?,
            locale: MessageLocale::parse(&r.locale)?,
            category: MessageCategory::parse(&r.category),
            intent: MessageIntent::parse(&r.intent),
            subject: r.subject,
            text_body: r.text_body,
            html_body: r.html_body,
            variables: r
                .variables
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            sms_mapping: r.sms_mapping.and_then(|v| serde_json::from_value(v).ok()),
            enabled: r.enabled,
            version: r.version as i64,
        })
    }

    impl TemplateStore for PgTemplateStore {
        fn get<'a>(
            &'a self,
            key: &'a str,
            channel: Channel,
            locale: MessageLocale,
            tenant_id: &'a str,
        ) -> TemplateStoreFuture<'a, Option<MessageTemplate>> {
            Box::pin(async move {
                let row = sqlx::query_as::<_, Row>(
                    "SELECT id, tenant_id, template_key, channel, locale, category, intent, subject,
                            text_body, html_body, variables, sms_mapping, enabled, version
                     FROM messaging_templates
                     WHERE template_key = $1 AND channel = $2 AND locale = $3 AND enabled = TRUE
                       AND tenant_id = $4",
                )
                .bind(key)
                .bind(channel_str(channel))
                .bind(locale.as_str())
                .bind(tenant_id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.and_then(map_row))
            })
        }

        fn get_by_id<'a>(
            &'a self,
            id: &'a str,
            tenant_id: &'a str,
        ) -> TemplateStoreFuture<'a, Option<MessageTemplate>> {
            Box::pin(async move {
                let row = sqlx::query_as::<_, Row>(
                    "SELECT id, tenant_id, template_key, channel, locale, category, intent, subject,
                            text_body, html_body, variables, sms_mapping, enabled, version
                     FROM messaging_templates WHERE id = $1 AND tenant_id = $2",
                )
                .bind(id)
                .bind(tenant_id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.and_then(map_row))
            })
        }

        fn list<'a>(&'a self, tenant_id: &'a str) -> TemplateStoreFuture<'a, Vec<MessageTemplate>> {
            Box::pin(async move {
                let rows = sqlx::query_as::<_, Row>(
                    "SELECT id, tenant_id, template_key, channel, locale, category, intent, subject,
                            text_body, html_body, variables, sms_mapping, enabled, version
                     FROM messaging_templates
                     WHERE tenant_id = $1
                     ORDER BY template_key, channel, locale",
                )
                .bind(tenant_id)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(rows.into_iter().filter_map(map_row).collect())
            })
        }

        fn upsert<'a>(&'a self, row: MessageTemplate) -> TemplateStoreFuture<'a, MessageTemplate> {
            Box::pin(async move {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0) as i64;
                let variables = serde_json::to_value(&row.variables).unwrap_or_else(|_| json!([]));
                let sms_mapping = row
                    .sms_mapping
                    .as_ref()
                    .and_then(|m| serde_json::to_value(m).ok());
                sqlx::query(
                    "INSERT INTO messaging_templates
                       (id, tenant_id, template_key, channel, locale, category, intent, subject,
                        text_body, html_body, variables, sms_mapping, enabled, version,
                        updated_at, created_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$15)
                     ON CONFLICT (tenant_id, template_key, channel, locale) DO UPDATE SET
                       subject = EXCLUDED.subject,
                       text_body = EXCLUDED.text_body,
                       html_body = EXCLUDED.html_body,
                       variables = EXCLUDED.variables,
                       sms_mapping = EXCLUDED.sms_mapping,
                       enabled = EXCLUDED.enabled,
                       version = messaging_templates.version + 1,
                       updated_at = EXCLUDED.updated_at",
                )
                .bind(&row.id)
                .bind(&row.tenant_id)
                .bind(&row.template_key)
                .bind(channel_str(row.channel))
                .bind(row.locale.as_str())
                .bind(row.category.as_str())
                .bind(row.intent.as_str())
                .bind(&row.subject)
                .bind(&row.text_body)
                .bind(&row.html_body)
                .bind(variables)
                .bind(sms_mapping)
                .bind(row.enabled)
                .bind(row.version as i32)
                .bind(now)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row)
            })
        }

        fn delete<'a>(&'a self, id: &'a str, tenant_id: &'a str) -> TemplateStoreFuture<'a, bool> {
            Box::pin(async move {
                let result =
                    sqlx::query("DELETE FROM messaging_templates WHERE id = $1 AND tenant_id = $2")
                        .bind(id)
                        .bind(tenant_id)
                        .execute(self.db.pool())
                        .await
                        .map_err(map_sqlx)?;
                Ok(result.rows_affected() > 0)
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgTemplateStore;
