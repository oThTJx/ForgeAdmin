//! Distribution network HTTP: Admin console + member self-service.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{require_permission as require_perm, CurrentUser, MemberPrincipal};
use forge_kernel::core::{
    attrs_tenant, attrs_tenant_context, permissions_grant, validate_tenant_id,
};
use forge_module_distribution_api::{
    CatalogRuleFilter, CatalogSubjectKind, CommissionFilter, CommissionKind, CommissionMode,
    DistributionCatalogRule, DistributionLevel, DistributionRule, DistributorFilter,
    MemberDistributionService, RegionAgent, RegionAgentFilter, RegionLevel, WithdrawalFilter,
};
use forge_web_axum::{MemberRouterContribution, RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone)]
pub struct DistributionHttpState {
    pub service: Arc<dyn MemberDistributionService>,
    pub audit: SharedAudit,
    pub tenant_scoped: bool,
    pub feature_gate: Option<forge_admin_runtime::SharedFeatureGate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Access {
    Off,
    All,
    Tenant(String),
}

fn access(user: &CurrentUser, tenant_scoped: bool) -> Result<Access, WebError> {
    if !tenant_scoped {
        return Ok(Access::Off);
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        return Ok(match attrs_tenant_context(&user.user.attrs) {
            Some(tenant) => Access::Tenant(tenant.to_string()),
            None => Access::All,
        });
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    validate_tenant_id(raw)
        .map(Access::Tenant)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
}

fn tenant_of(access: &Access) -> Option<String> {
    match access {
        Access::Tenant(tenant) => Some(tenant.clone()),
        _ => None,
    }
}

async fn require_withdrawal_visible(
    user: &CurrentUser,
    state: &DistributionHttpState,
    id: &str,
) -> Result<String, WebError> {
    let access = access(user, state.tenant_scoped)?;
    let rows = state
        .service
        .withdrawals(WithdrawalFilter {
            tenant_id: tenant_of(&access),
            member_id: None,
            status: None,
            limit: Some(10_000),
            offset: Some(0),
        })
        .await
        .map_err(map)?;
    if let Some(row) = rows.into_iter().find(|row| row.id == id) {
        Ok(row.tenant_id)
    } else {
        Err(WebError::NotFound)
    }
}

fn map(error: forge_module_distribution_api::ApiError) -> WebError {
    use forge_module_distribution_api::ApiError;
    match error {
        ApiError::Forbidden => WebError::Forbidden("distribution forbidden".into()),
        ApiError::NotFound => WebError::NotFound,
        ApiError::Invalid(message) => WebError::BadRequest(message),
        ApiError::Conflict(message) => WebError::Conflict(message),
        ApiError::Internal(message) => {
            tracing::error!(error = %message, "distribution failure");
            WebError::Internal("distribution error".into())
        }
    }
}

#[derive(Debug, Deserialize)]
struct RuleBody {
    enabled: bool,
    #[serde(default)]
    commission_mode: Option<String>,
    first_bps: i32,
    second_bps: i32,
    #[serde(default)]
    first_cents: i64,
    #[serde(default)]
    second_cents: i64,
    #[serde(default)]
    self_purchase_enabled: bool,
    #[serde(default)]
    self_bps: i32,
    #[serde(default)]
    self_cents: i64,
    #[serde(default)]
    invite_reward_cents: i64,
    #[serde(default)]
    region_bps: i32,
    #[serde(default)]
    region_cents: i64,
    max_depth: i32,
    frozen_days: i64,
    min_withdraw_cents: i64,
    withdraw_fee_bps: i32,
}

fn require_tenant(user: &CurrentUser, tenant_scoped: bool) -> Result<String, WebError> {
    match access(user, tenant_scoped)? {
        Access::Tenant(tenant) => Ok(tenant),
        Access::Off => Ok("default".into()),
        Access::All => Err(WebError::Forbidden("tenant_required".into())),
    }
}

async fn get_rule(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let rule = state.service.rule(&tenant).await.map_err(map)?;
    Ok(Json(json!({ "data": rule })))
}

async fn upsert_rule(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Json(body): Json<RuleBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let rule = state
        .service
        .upsert_rule(DistributionRule {
            tenant_id: Some(tenant),
            enabled: body.enabled,
            commission_mode: body
                .commission_mode
                .as_deref()
                .map(CommissionMode::parse)
                .transpose()
                .map_err(map)?
                .unwrap_or_default(),
            first_bps: body.first_bps,
            second_bps: body.second_bps,
            first_cents: body.first_cents,
            second_cents: body.second_cents,
            self_purchase_enabled: body.self_purchase_enabled,
            self_bps: body.self_bps,
            self_cents: body.self_cents,
            invite_reward_cents: body.invite_reward_cents,
            region_bps: body.region_bps,
            region_cents: body.region_cents,
            max_depth: body.max_depth,
            frozen_days: body.frozen_days,
            min_withdraw_cents: body.min_withdraw_cents,
            withdraw_fee_bps: body.withdraw_fee_bps,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        None,
        "rule.write",
        None,
        Some(json!({ "enabled": rule.enabled })),
    )
    .await?;
    Ok(Json(json!({ "data": rule })))
}

async fn list_distributors(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = Some(require_tenant(&user, state.tenant_scoped)?);
    let page = params
        .get("pagination[page]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let size = params
        .get("pagination[pageSize]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let rows = state
        .service
        .distributors(DistributorFilter {
            tenant_id: tenant,
            query: params.get("q").cloned(),
            status: params.get("status").cloned(),
            member_ids: params
                .get("member_ids")
                .map(|raw| {
                    raw.split(',')
                        .map(|value| value.trim().to_string())
                        .filter(|value| !value.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
            limit: Some(size),
            offset: Some((page - 1) * size),
        })
        .await
        .map_err(map)?;
    Ok(Json(
        json!({ "data": rows, "total": rows.len(), "page": page, "pageSize": size }),
    ))
}

async fn list_commissions(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = Some(require_tenant(&user, state.tenant_scoped)?);
    let page = params
        .get("pagination[page]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let size = params
        .get("pagination[pageSize]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(500)
        .clamp(1, 5000);
    let rows = state
        .service
        .commissions(CommissionFilter {
            tenant_id: tenant,
            receiver_id: params.get("receiver_id").cloned(),
            status: params.get("status").cloned(),
            kind: params
                .get("kind")
                .map(|raw| CommissionKind::parse(raw))
                .transpose()
                .map_err(map)?,
            source_module: params.get("source_module").cloned(),
            source_id_prefix: params.get("source_id_prefix").cloned(),
            limit: Some(size),
            offset: Some((page - 1) * size),
        })
        .await
        .map_err(map)?;
    Ok(Json(
        json!({ "data": rows, "total": rows.len(), "page": page, "pageSize": size }),
    ))
}

#[derive(Debug, Deserialize)]
struct CatalogBody {
    source_module: String,
    subject_kind: String,
    subject_id: String,
    #[serde(default)]
    level_id: Option<String>,
    enabled: bool,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    first_bps: Option<i32>,
    #[serde(default)]
    second_bps: Option<i32>,
    #[serde(default)]
    first_cents: Option<i64>,
    #[serde(default)]
    second_cents: Option<i64>,
}

async fn list_catalog(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = Some(require_tenant(&user, state.tenant_scoped)?);
    let page = params
        .get("pagination[page]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let size = params
        .get("pagination[pageSize]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    let kind = match params.get("subject_kind").map(String::as_str) {
        Some(raw) => Some(CatalogSubjectKind::parse(raw).map_err(map)?),
        None => None,
    };
    let rows = state
        .service
        .list_catalog_rules(CatalogRuleFilter {
            tenant_id: tenant,
            source_module: params.get("source_module").cloned(),
            subject_kind: kind,
            subject_id: params.get("subject_id").cloned(),
            level_id: params.get("level_id").cloned(),
            limit: Some(size),
            offset: Some((page - 1) * size),
        })
        .await
        .map_err(map)?;
    Ok(Json(
        json!({ "data": rows, "total": rows.len(), "page": page, "pageSize": size }),
    ))
}

async fn upsert_catalog(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Json(body): Json<CatalogBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let kind = CatalogSubjectKind::parse(&body.subject_kind).map_err(map)?;
    let rule = state
        .service
        .upsert_catalog_rule(DistributionCatalogRule {
            id: String::new(),
            tenant_id: tenant,
            source_module: body.source_module,
            subject_kind: kind,
            subject_id: body.subject_id,
            level_id: body.level_id,
            enabled: body.enabled,
            mode: body
                .mode
                .as_deref()
                .map(forge_module_distribution_api::CatalogRuleMode::parse)
                .transpose()
                .map_err(map)?
                .unwrap_or_default(),
            first_bps: body.first_bps,
            second_bps: body.second_bps,
            first_cents: body.first_cents,
            second_cents: body.second_cents,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&rule.id),
        "catalog.write",
        None,
        Some(json!({
            "source_module": rule.source_module,
            "subject_kind": rule.subject_kind.as_str(),
            "subject_id": rule.subject_id,
            "level_id": rule.level_id,
            "mode": rule.mode.as_str(),
            "enabled": rule.enabled,
        })),
    )
    .await?;
    Ok(Json(json!({ "data": rule })))
}

async fn delete_catalog(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let source_module = params
        .get("source_module")
        .cloned()
        .ok_or_else(|| WebError::BadRequest("source_module required".into()))?;
    let subject_id = params
        .get("subject_id")
        .cloned()
        .ok_or_else(|| WebError::BadRequest("subject_id required".into()))?;
    let kind =
        CatalogSubjectKind::parse(params.get("subject_kind").map(String::as_str).unwrap_or(""))
            .map_err(map)?;
    state
        .service
        .delete_catalog_rule(
            &tenant,
            &source_module,
            kind,
            &subject_id,
            params.get("level_id").map(String::as_str),
        )
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        None,
        "catalog.delete",
        None,
        Some(json!({
            "source_module": source_module,
            "subject_kind": kind.as_str(),
            "subject_id": subject_id,
        })),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn list_withdrawals(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = Some(require_tenant(&user, state.tenant_scoped)?);
    let page = params
        .get("pagination[page]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let size = params
        .get("pagination[pageSize]")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(500)
        .clamp(1, 5000);
    let rows = state
        .service
        .withdrawals(WithdrawalFilter {
            tenant_id: tenant,
            member_id: params.get("member_id").cloned(),
            status: params.get("status").cloned(),
            limit: Some(size),
            offset: Some((page - 1) * size),
        })
        .await
        .map_err(map)?;
    Ok(Json(
        json!({ "data": rows, "total": rows.len(), "page": page, "pageSize": size }),
    ))
}

#[derive(Debug, Deserialize)]
struct DecideBody {
    approve: bool,
    #[serde(default)]
    note: Option<String>,
}

async fn decide_withdrawal(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Path(id): Path<String>,
    Json(body): Json<DecideBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_withdrawal_visible(&user, &state, &id).await?;
    let withdrawal = state
        .service
        .decide_withdraw(
            &tenant,
            &id,
            body.approve,
            &user.user.id,
            body.note.as_deref(),
        )
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&id),
        "withdraw.decide",
        None,
        Some(json!({ "approve": body.approve })),
    )
    .await?;
    Ok(Json(json!({ "data": withdrawal })))
}

#[derive(Debug, Deserialize)]
struct PaidBody {
    external_ref: String,
}

async fn mark_withdrawal_paid(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PaidBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_withdrawal_visible(&user, &state, &id).await?;
    let withdrawal = state
        .service
        .mark_withdraw_paid(&tenant, &id, &user.user.id, &body.external_ref)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": withdrawal })))
}

#[derive(Debug, Deserialize)]
struct LevelBody {
    #[serde(default)]
    id: String,
    name: String,
    rank: i32,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    is_default: bool,
    #[serde(default)]
    first_bps: Option<i32>,
    #[serde(default)]
    second_bps: Option<i32>,
    #[serde(default)]
    first_cents: Option<i64>,
    #[serde(default)]
    second_cents: Option<i64>,
    #[serde(default)]
    self_bps: Option<i32>,
    #[serde(default)]
    self_cents: Option<i64>,
    #[serde(default)]
    invite_reward_cents: Option<i64>,
    #[serde(default)]
    min_commission_cents: Option<i64>,
    #[serde(default)]
    min_team_sales_cents: Option<i64>,
    #[serde(default)]
    min_direct_invites: Option<i32>,
    #[serde(default)]
    min_team_size: Option<i32>,
}

async fn list_levels(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let rows = state.service.list_levels(&tenant).await.map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn upsert_level(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Json(body): Json<LevelBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let level = state
        .service
        .upsert_level(DistributionLevel {
            id: body.id,
            tenant_id: tenant,
            name: body.name,
            rank: body.rank,
            enabled: body.enabled.unwrap_or(true),
            is_default: body.is_default,
            first_bps: body.first_bps,
            second_bps: body.second_bps,
            first_cents: body.first_cents,
            second_cents: body.second_cents,
            self_bps: body.self_bps,
            self_cents: body.self_cents,
            invite_reward_cents: body.invite_reward_cents,
            min_commission_cents: body.min_commission_cents,
            min_team_sales_cents: body.min_team_sales_cents,
            min_direct_invites: body.min_direct_invites,
            min_team_size: body.min_team_size,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&level.id),
        "level.write",
        None,
        Some(json!({ "rank": level.rank, "default": level.is_default })),
    )
    .await?;
    Ok(Json(json!({ "data": level })))
}

async fn delete_level_route(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    state
        .service
        .delete_level(&tenant, &id)
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&id),
        "level.delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct SetLevelBody {
    #[serde(default)]
    level_id: Option<String>,
}

async fn set_distributor_level(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Path(member_id): Path<String>,
    Json(body): Json<SetLevelBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let distributor = state
        .service
        .set_member_level(&tenant, &member_id, body.level_id.as_deref())
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&member_id),
        "member.level",
        None,
        Some(json!({ "level_id": distributor.level_id })),
    )
    .await?;
    Ok(Json(json!({ "data": distributor })))
}

async fn clear_distributor_level(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Path(member_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let distributor = state
        .service
        .clear_manual_level(&tenant, &member_id)
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&member_id),
        "member.level_auto",
        None,
        Some(json!({ "level_id": distributor.level_id })),
    )
    .await?;
    Ok(Json(json!({ "data": distributor })))
}

#[derive(Debug, Deserialize)]
struct RegionAgentBody {
    #[serde(default)]
    id: String,
    region_level: String,
    region_code: String,
    member_id: String,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    bps: Option<i32>,
    #[serde(default)]
    cents: Option<i64>,
}

async fn list_region_agents(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let region_level = match params.get("region_level").map(String::as_str) {
        Some(raw) => Some(RegionLevel::parse(raw).map_err(map)?),
        None => None,
    };
    let rows = state
        .service
        .list_region_agents(RegionAgentFilter {
            tenant_id: Some(tenant),
            region_level,
            region_code: params.get("region_code").cloned(),
            member_id: params.get("member_id").cloned(),
            limit: Some(500),
            offset: Some(0),
        })
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn upsert_region_agent(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Json(body): Json<RegionAgentBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let agent = state
        .service
        .upsert_region_agent(RegionAgent {
            id: body.id,
            tenant_id: tenant,
            region_level: RegionLevel::parse(&body.region_level).map_err(map)?,
            region_code: body.region_code,
            member_id: body.member_id,
            enabled: body.enabled.unwrap_or(true),
            mode: body
                .mode
                .as_deref()
                .map(CommissionMode::parse)
                .transpose()
                .map_err(map)?,
            bps: body.bps,
            cents: body.cents,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&agent.id),
        "region.write",
        None,
        Some(json!({
            "region_level": agent.region_level.as_str(),
            "region_code": agent.region_code,
            "member_id": agent.member_id,
        })),
    )
    .await?;
    Ok(Json(json!({ "data": agent })))
}

async fn delete_region_agent(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let id = params
        .get("id")
        .cloned()
        .ok_or_else(|| WebError::BadRequest("id required".into()))?;
    state
        .service
        .delete_region_agent(&tenant, &id)
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&id),
        "region.delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn reevaluate_distributor_level(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Path(member_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = require_tenant(&user, state.tenant_scoped)?;
    let distributor = state
        .service
        .evaluate_member(&tenant, &member_id)
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "distribution",
        Some(&member_id),
        "member.level_reevaluate",
        None,
        Some(json!({ "level_id": distributor.level_id })),
    )
    .await?;
    Ok(Json(json!({ "data": distributor })))
}

pub fn protected_routes(state: DistributionHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/distribution/rule")
        .route(Method::POST, "/admin/distribution/rule")
        .route(Method::GET, "/admin/distribution/catalog")
        .route(Method::POST, "/admin/distribution/catalog")
        .route(Method::DELETE, "/admin/distribution/catalog")
        .route(Method::GET, "/admin/distribution/levels")
        .route(Method::POST, "/admin/distribution/levels")
        .route(Method::DELETE, "/admin/distribution/levels/{id}")
        .route(
            Method::POST,
            "/admin/distribution/distributors/{member_id}/level",
        )
        .route(
            Method::POST,
            "/admin/distribution/distributors/{member_id}/level/auto",
        )
        .route(
            Method::POST,
            "/admin/distribution/distributors/{member_id}/level/reevaluate",
        )
        .route(Method::GET, "/admin/distribution/region-agents")
        .route(Method::POST, "/admin/distribution/region-agents")
        .route(Method::DELETE, "/admin/distribution/region-agents")
        .route(Method::GET, "/admin/distribution/distributors")
        .route(Method::GET, "/admin/distribution/commissions")
        .route(Method::GET, "/admin/distribution/withdrawals")
        .route(Method::POST, "/admin/distribution/withdrawals/{id}/decide")
        .route(Method::POST, "/admin/distribution/withdrawals/{id}/pay");
    let router = Router::new()
        .route("/admin/distribution/rule", get(get_rule).post(upsert_rule))
        .route(
            "/admin/distribution/catalog",
            get(list_catalog)
                .post(upsert_catalog)
                .delete(delete_catalog),
        )
        .route(
            "/admin/distribution/levels",
            get(list_levels).post(upsert_level),
        )
        .route(
            "/admin/distribution/levels/{id}",
            delete(delete_level_route),
        )
        .route(
            "/admin/distribution/distributors/{member_id}/level",
            post(set_distributor_level),
        )
        .route(
            "/admin/distribution/distributors/{member_id}/level/auto",
            post(clear_distributor_level),
        )
        .route(
            "/admin/distribution/distributors/{member_id}/level/reevaluate",
            post(reevaluate_distributor_level),
        )
        .route(
            "/admin/distribution/region-agents",
            get(list_region_agents)
                .post(upsert_region_agent)
                .delete(delete_region_agent),
        )
        .route("/admin/distribution/distributors", get(list_distributors))
        .route("/admin/distribution/commissions", get(list_commissions))
        .route("/admin/distribution/withdrawals", get(list_withdrawals))
        .route(
            "/admin/distribution/withdrawals/{id}/decide",
            post(decide_withdrawal),
        )
        .route(
            "/admin/distribution/withdrawals/{id}/pay",
            post(mark_withdrawal_paid),
        )
        .with_state(state);
    RouterContribution::new(router, catalog)
}

// ---------------- Member ----------------

async fn member_overview(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    let overview = state
        .service
        .overview(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": overview })))
}

async fn member_join(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    let distributor = state
        .service
        .ensure_distributor(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": distributor })))
}

#[derive(Debug, Deserialize)]
struct BindBody {
    invite_code: String,
}

async fn member_bind(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
    Json(body): Json<BindBody>,
) -> Result<Json<Value>, WebError> {
    let distributor = state
        .service
        .bind(
            &principal.tenant_id,
            &principal.member_id,
            &body.invite_code,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": distributor })))
}

async fn member_team(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    let rule = state
        .service
        .rule(&principal.tenant_id)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .team(&principal.tenant_id, &principal.member_id, rule.max_depth)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_commissions(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .commissions(CommissionFilter {
            tenant_id: Some(principal.tenant_id.clone()),
            receiver_id: Some(principal.member_id.clone()),
            status: None,
            kind: None,
            source_module: None,
            source_id_prefix: None,
            limit: Some(100),
            offset: Some(0),
        })
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_ledger(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .ledger(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

#[derive(Debug, Deserialize)]
struct WithdrawBody {
    amount_cents: i64,
    channel: String,
    account_name: String,
    account_no: String,
}

async fn member_withdrawals(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .withdrawals(WithdrawalFilter {
            tenant_id: Some(principal.tenant_id.clone()),
            member_id: Some(principal.member_id.clone()),
            status: None,
            limit: Some(100),
            offset: Some(0),
        })
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn member_request_withdraw(
    principal: MemberPrincipal,
    State(state): State<DistributionHttpState>,
    Json(body): Json<WithdrawBody>,
) -> Result<Json<Value>, WebError> {
    let row = state
        .service
        .request_withdraw(
            &principal.tenant_id,
            &principal.member_id,
            body.amount_cents,
            &body.channel,
            &body.account_name,
            &body.account_no,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": row })))
}

async fn distribution_feature_layer(
    State(gate): State<forge_admin_runtime::SharedFeatureGate>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use forge_auth::MemberPrincipal;
    let Some(principal) = request.extensions().get::<MemberPrincipal>().cloned() else {
        return WebError::Unauthorized("missing member session".into()).into_response();
    };
    if !gate.enabled(&principal.tenant_id, crate::MODULE_ID).await {
        return WebError::Forbidden("feature_disabled".into()).into_response();
    }
    next.run(request).await
}

pub fn member_routes(state: DistributionHttpState) -> MemberRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/member/distribution")
        .route(Method::POST, "/member/distribution/join")
        .route(Method::POST, "/member/distribution/bind")
        .route(Method::GET, "/member/distribution/team")
        .route(Method::GET, "/member/distribution/commissions")
        .route(Method::GET, "/member/distribution/ledger")
        .route(Method::GET, "/member/distribution/withdrawals")
        .route(Method::POST, "/member/distribution/withdrawals");
    let router = Router::new()
        .route("/member/distribution", get(member_overview))
        .route("/member/distribution/join", post(member_join))
        .route("/member/distribution/bind", post(member_bind))
        .route("/member/distribution/team", get(member_team))
        .route("/member/distribution/commissions", get(member_commissions))
        .route("/member/distribution/ledger", get(member_ledger))
        .route(
            "/member/distribution/withdrawals",
            get(member_withdrawals).post(member_request_withdraw),
        )
        .with_state(state.clone());
    let router = if let Some(gate) = state.feature_gate.clone() {
        router.layer(axum::middleware::from_fn_with_state(
            gate,
            distribution_feature_layer,
        ))
    } else {
        router
    };
    MemberRouterContribution::new(router, catalog)
}
