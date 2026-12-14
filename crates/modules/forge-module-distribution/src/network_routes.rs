//! Distribution network HTTP: Admin console + member self-service.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{require_permission as require_perm, CurrentUser, MemberPrincipal};
use forge_kernel::core::{
    attrs_tenant, attrs_tenant_context, permissions_grant, validate_tenant_id,
};
use forge_module_distribution_api::{
    CommissionFilter, DistributionRule, DistributorFilter, MemberDistributionService,
    WithdrawalFilter,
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
) -> Result<(), WebError> {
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
    if rows.iter().any(|row| row.id == id) {
        Ok(())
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
    first_bps: i32,
    second_bps: i32,
    max_depth: i32,
    frozen_days: i64,
    min_withdraw_cents: i64,
    withdraw_fee_bps: i32,
}

async fn get_rule(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = tenant_of(&access(&user, state.tenant_scoped)?).unwrap_or_default();
    let rule = state.service.rule(&tenant).await.map_err(map)?;
    Ok(Json(json!({ "data": rule })))
}

async fn upsert_rule(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Json(body): Json<RuleBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.manage")?;
    let tenant = tenant_of(&access(&user, state.tenant_scoped)?);
    let rule = state
        .service
        .upsert_rule(DistributionRule {
            tenant_id: tenant,
            enabled: body.enabled,
            first_bps: body.first_bps,
            second_bps: body.second_bps,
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
    let tenant = tenant_of(&access(&user, state.tenant_scoped)?);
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
    let tenant = tenant_of(&access(&user, state.tenant_scoped)?);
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
            limit: Some(size),
            offset: Some((page - 1) * size),
        })
        .await
        .map_err(map)?;
    Ok(Json(
        json!({ "data": rows, "total": rows.len(), "page": page, "pageSize": size }),
    ))
}

async fn list_withdrawals(
    user: CurrentUser,
    State(state): State<DistributionHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "distribution.access")?;
    let tenant = tenant_of(&access(&user, state.tenant_scoped)?);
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
    require_withdrawal_visible(&user, &state, &id).await?;
    let withdrawal = state
        .service
        .decide_withdraw(&id, body.approve, &user.user.id, body.note.as_deref())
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
    require_withdrawal_visible(&user, &state, &id).await?;
    let withdrawal = state
        .service
        .mark_withdraw_paid(&id, &user.user.id, &body.external_ref)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": withdrawal })))
}

pub fn protected_routes(state: DistributionHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/distribution/rule")
        .route(Method::POST, "/admin/distribution/rule")
        .route(Method::GET, "/admin/distribution/distributors")
        .route(Method::GET, "/admin/distribution/commissions")
        .route(Method::GET, "/admin/distribution/withdrawals")
        .route(Method::POST, "/admin/distribution/withdrawals/{id}/decide")
        .route(Method::POST, "/admin/distribution/withdrawals/{id}/pay");
    let router = Router::new()
        .route("/admin/distribution/rule", get(get_rule).post(upsert_rule))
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
        .with_state(state);
    MemberRouterContribution::new(router, catalog)
}
