use super::*;

pub(super) async fn list_member_levels(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<MemberLevel> = state
        .service
        .membership()
        .list_member_levels()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn upsert_member_level(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<LevelBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.member.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .membership()
            .list_member_levels()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let mut tenant_id = write_tenant(&user, state.tenant_scoped)?;
    if tenant_id.is_none() && state.tenant_scoped {
        tenant_id = existing_tenant;
    }
    let saved = state
        .service
        .membership()
        .upsert_member_level(MemberLevel {
            id,
            name: body.name,
            min_growth: body.min_growth,
            discount_bps: body.discount_bps,
            status: body.status,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "level.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

pub(super) async fn list_member_accounts(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .membership()
        .list_member_accounts(tenant_filter(&access).as_deref())
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn member_account_ledger(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(member_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let account = state
        .service
        .membership()
        .member_account(
            tenant_filter(&access)
                .as_deref()
                .ok_or_else(|| WebError::BadRequest("tenant required".into()))?,
            &member_id,
        )
        .await
        .map_err(map)?;
    let tenant = account.account.tenant_id.clone();
    let ledger = state
        .service
        .membership()
        .member_ledger(&tenant, &member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "account": account, "ledger": ledger })))
}

pub(super) async fn member_account(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let account = state
        .service
        .membership()
        .member_account(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": account })))
}

pub(super) async fn member_signin(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let result = state
        .service
        .membership()
        .sign_in(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": result })))
}

pub(super) async fn member_account_ledger_self(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let ledger = state
        .service
        .membership()
        .member_ledger(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": ledger })))
}
