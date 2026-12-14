use super::*;

pub(super) async fn list_coupons(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows = state
        .service
        .marketing()
        .list_coupons(tenant_filter(&access).as_deref(), state.tenant_scoped)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn upsert_coupon(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<CouponBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        let existing = state
            .service
            .marketing()
            .list_coupons(tenant_filter(&access).as_deref(), state.tenant_scoped)
            .await
            .map_err(map)?
            .into_iter()
            .find(|coupon| coupon.id == id)
            .ok_or(WebError::NotFound)?;
        ensure_writable(&access, existing.tenant_id.as_deref())?;
        existing_tenant = existing.tenant_id;
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let coupon = state
        .service
        .marketing()
        .upsert_coupon(Coupon {
            id,
            code: body.code,
            name: body.name,
            kind: body.kind,
            value: body.value,
            min_spend_cents: body.min_spend_cents,
            max_discount_cents: body.max_discount_cents,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
            total_quota: body.total_quota,
            per_member_limit: body.per_member_limit,
            used_count: 0,
            status: body.status,
            currency: body.currency,
            tenant_id,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "coupon.write",
        &coupon.id,
        json!({ "code": coupon.code, "status": coupon.status }),
    )
    .await?;
    Ok(Json(json!({ "data": coupon })))
}

pub(super) async fn list_full_reductions(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<FullReduction> = state
        .service
        .marketing()
        .list_full_reductions()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn upsert_full_reduction(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<FullReductionBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .marketing()
            .list_full_reductions()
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
        .marketing()
        .upsert_full_reduction(FullReduction {
            id,
            name: body.name,
            threshold_cents: body.threshold_cents,
            discount_cents: body.discount_cents,
            currency: body.currency,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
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
        "full_reduction.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

pub(super) async fn list_flash_sales(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<FlashSale> = state
        .service
        .marketing()
        .list_flash_sales()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn upsert_flash_sale(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<FlashBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .marketing()
            .list_flash_sales()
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
    let sale = state
        .service
        .marketing()
        .upsert_flash_sale(
            FlashSale {
                id,
                name: body.name,
                starts_at_unix_ms: body.starts_at_unix_ms,
                ends_at_unix_ms: body.ends_at_unix_ms,
                status: body.status,
                tenant_id,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
                items: Vec::new(),
            },
            body.items
                .into_iter()
                .map(|item| FlashSaleItem {
                    id: item.id.unwrap_or_default(),
                    sale_id: String::new(),
                    sku_id: item.sku_id,
                    price_cents: item.price_cents,
                    quota: item.quota,
                    sold: 0,
                    limit_per_member: item.limit_per_member,
                })
                .collect(),
        )
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "flash_sale.write",
        &sale.id,
        json!({ "name": sale.name }),
    )
    .await?;
    Ok(Json(json!({ "data": sale })))
}

pub(super) async fn member_coupons(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .marketing()
        .list_member_coupons(&principal.tenant_id, &principal.member_id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows })))
}

pub(super) async fn member_claim_coupon(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<ClaimCouponBody>,
) -> Result<Json<Value>, WebError> {
    let claim = state
        .service
        .marketing()
        .claim_coupon(&principal.tenant_id, &principal.member_id, &body.code)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": claim })))
}

pub(super) async fn member_flash_sales(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    let rows: Vec<FlashSale> = state
        .service
        .marketing()
        .list_flash_sales()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|sale| {
            sale.status == "active"
                && (sale.starts_at_unix_ms == 0 || now >= sale.starts_at_unix_ms)
                && (sale.ends_at_unix_ms == 0 || now <= sale.ends_at_unix_ms)
                && (sale.tenant_id.as_deref() == Some(principal.tenant_id.as_str())
                    || sale.tenant_id.is_none())
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn list_group_activities(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<GroupActivity> = state
        .service
        .marketing()
        .list_group_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn upsert_group_activity(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<GroupActivityBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .marketing()
            .list_group_activities()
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
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let activity = state
        .service
        .marketing()
        .upsert_group_activity(GroupActivity {
            id,
            name: body.name,
            sku_id: body.sku_id,
            group_price_cents: body.group_price_cents,
            required_members: body.required_members,
            limit_per_member: body.limit_per_member,
            duration_hours: body.duration_hours,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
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
        "group_activity.upsert",
        &activity.id,
        json!({ "name": activity.name, "sku_id": activity.sku_id }),
    )
    .await?;
    Ok(Json(json!({ "data": activity })))
}

pub(super) async fn list_group_records(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<GroupRecordView> = state
        .service
        .marketing()
        .list_group_records(None, None)
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.activity.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn list_bargain_activities(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<BargainActivity> = state
        .service
        .marketing()
        .list_bargain_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn upsert_bargain_activity(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<BargainActivityBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .marketing()
            .list_bargain_activities()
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
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let activity = state
        .service
        .marketing()
        .upsert_bargain_activity(BargainActivity {
            id,
            name: body.name,
            sku_id: body.sku_id,
            first_price_cents: body.first_price_cents,
            floor_price_cents: body.floor_price_cents,
            min_reduce_cents: body.min_reduce_cents,
            max_reduce_cents: body.max_reduce_cents,
            help_max_count: body.help_max_count,
            duration_hours: body.duration_hours,
            starts_at_unix_ms: body.starts_at_unix_ms,
            ends_at_unix_ms: body.ends_at_unix_ms,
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
        "bargain_activity.upsert",
        &activity.id,
        json!({ "name": activity.name, "sku_id": activity.sku_id }),
    )
    .await?;
    Ok(Json(json!({ "data": activity })))
}

pub(super) async fn list_bargain_records(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<BargainRecordView> = state
        .service
        .marketing()
        .list_bargain_records(None, None)
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.activity.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn list_points_activities(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<PointsActivity> = state
        .service
        .marketing()
        .list_points_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn upsert_points_activity(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<PointsActivityBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.promotion.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .marketing()
            .list_points_activities()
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
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let activity = state
        .service
        .marketing()
        .upsert_points_activity(PointsActivity {
            id,
            name: body.name,
            sku_id: body.sku_id,
            points_cost: body.points_cost,
            stock: body.stock,
            total_stock: body.total_stock,
            per_member_limit: body.per_member_limit,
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
        "points_activity.upsert",
        &activity.id,
        json!({ "name": activity.name, "sku_id": activity.sku_id }),
    )
    .await?;
    Ok(Json(json!({ "data": activity })))
}

pub(super) async fn member_group_activities(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let now = now_ms();
    let rows: Vec<GroupActivity> = state
        .service
        .marketing()
        .list_group_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| {
            promotion_active(row.tenant_id.as_deref(), &principal.tenant_id, &row.status)
                && (row.starts_at_unix_ms == 0 || now >= row.starts_at_unix_ms)
                && (row.ends_at_unix_ms == 0 || now <= row.ends_at_unix_ms)
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn member_start_group(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .marketing()
        .start_group(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

pub(super) async fn member_join_group(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .marketing()
        .join_group(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

pub(super) async fn member_group_records(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .marketing()
        .list_group_records(Some(&principal.tenant_id), Some(&principal.member_id))
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn member_group_record(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state.service.marketing().group_record(&id).await.map_err(map)?;
    if !promotion_active(
        view.activity.tenant_id.as_deref(),
        &principal.tenant_id,
        &view.activity.status,
    ) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

pub(super) async fn member_claim_group(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PromotionClaimBody>,
) -> Result<Json<Value>, WebError> {
    let view = state.service.marketing().group_record(&id).await.map_err(map)?;
    if !promotion_active(
        view.activity.tenant_id.as_deref(),
        &principal.tenant_id,
        &view.activity.status,
    ) || !view
        .members
        .iter()
        .any(|member| member.member_id == principal.member_id)
    {
        return Err(WebError::NotFound);
    }
    if view.record.status != "success" {
        return Err(WebError::Conflict("group is not successful".into()));
    }
    if let Some(existing) = view
        .members
        .iter()
        .find(|member| member.member_id == principal.member_id)
        .and_then(|member| member.order_id.as_deref())
    {
        let order = state
            .service
            .ordering()
            .get_order(existing)
            .await
            .map_err(map)?
            .ok_or(WebError::NotFound)?;
        return Ok(Json(json!({ "data": order })));
    }
    let order = state
        .service
        .place_order(CheckoutRequest {
            checkout_no: body.checkout_no,
            buyer_id: principal.member_id.clone(),
            items: vec![CheckoutLine {
                sku_id: view.activity.sku_id.clone(),
                quantity: 1,
            }],
            address: body.address,
            remark: body.remark,
            tenant_id: Some(principal.tenant_id.clone()),
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: Some(CheckoutPromotion {
                kind: "group".into(),
                source_id: view.activity.id.clone(),
                sku_id: view.activity.sku_id.clone(),
                unit_price_cents: view.activity.group_price_cents,
                free_shipping: false,
            }),
        })
        .await
        .map_err(map)?
        .into_iter()
        .next()
        .ok_or(WebError::NotFound)?;
    if !promotion_order_matches(
        &order,
        &view.activity.sku_id,
        view.activity.group_price_cents,
    ) {
        return Err(WebError::Conflict(
            "checkout_no already belongs to another order".into(),
        ));
    }
    if let Err(error) = state
        .service
        .marketing()
        .claim_group_order(&id, &principal.member_id, &order.order.id)
        .await
    {
        let _ = state
            .service
            .ordering()
            .cancel_order(
                &order.order.id,
                &principal.member_id,
                Some("group claim failed"),
            )
            .await;
        return Err(map(error));
    }
    Ok(Json(json!({ "data": order })))
}

pub(super) async fn member_bargain_activities(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let now = now_ms();
    let rows: Vec<BargainActivity> = state
        .service
        .marketing()
        .list_bargain_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| {
            promotion_active(row.tenant_id.as_deref(), &principal.tenant_id, &row.status)
                && (row.starts_at_unix_ms == 0 || now >= row.starts_at_unix_ms)
                && (row.ends_at_unix_ms == 0 || now <= row.ends_at_unix_ms)
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn member_start_bargain(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .marketing()
        .start_bargain(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

pub(super) async fn member_help_bargain(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let record = state
        .service
        .marketing()
        .help_bargain(&principal.tenant_id, &principal.member_id, &id)
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": record })))
}

pub(super) async fn member_bargain_records(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows = state
        .service
        .marketing()
        .list_bargain_records(Some(&principal.tenant_id), Some(&principal.member_id))
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn member_bargain_record(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .marketing()
        .bargain_record(&id)
        .await
        .map_err(map)?;
    if !promotion_active(
        view.activity.tenant_id.as_deref(),
        &principal.tenant_id,
        &view.activity.status,
    ) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

pub(super) async fn member_claim_bargain(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PromotionClaimBody>,
) -> Result<Json<Value>, WebError> {
    let view = state
        .service
        .marketing()
        .bargain_record(&id)
        .await
        .map_err(map)?;
    if view.record.member_id != principal.member_id
        || !promotion_active(
            view.activity.tenant_id.as_deref(),
            &principal.tenant_id,
            &view.activity.status,
        )
    {
        return Err(WebError::NotFound);
    }
    if view.record.status != "success" {
        return Err(WebError::Conflict("bargain is not successful".into()));
    }
    if let Some(existing) = view.record.order_id.as_deref() {
        let order = state
            .service
            .ordering()
            .get_order(existing)
            .await
            .map_err(map)?
            .ok_or(WebError::NotFound)?;
        return Ok(Json(json!({ "data": order })));
    }
    let order = state
        .service
        .place_order(CheckoutRequest {
            checkout_no: body.checkout_no,
            buyer_id: principal.member_id.clone(),
            items: vec![CheckoutLine {
                sku_id: view.activity.sku_id.clone(),
                quantity: 1,
            }],
            address: body.address,
            remark: body.remark,
            tenant_id: Some(principal.tenant_id.clone()),
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: Some(CheckoutPromotion {
                kind: "bargain".into(),
                source_id: view.activity.id.clone(),
                sku_id: view.activity.sku_id.clone(),
                unit_price_cents: view.record.current_price_cents,
                free_shipping: false,
            }),
        })
        .await
        .map_err(map)?
        .into_iter()
        .next()
        .ok_or(WebError::NotFound)?;
    if !promotion_order_matches(
        &order,
        &view.activity.sku_id,
        view.record.current_price_cents,
    ) {
        return Err(WebError::Conflict(
            "checkout_no already belongs to another order".into(),
        ));
    }
    if let Err(error) = state
        .service
        .marketing()
        .claim_bargain_order(&id, &principal.member_id, &order.order.id)
        .await
    {
        let _ = state
            .service
            .ordering()
            .cancel_order(
                &order.order.id,
                &principal.member_id,
                Some("bargain claim failed"),
            )
            .await;
        return Err(map(error));
    }
    Ok(Json(json!({ "data": order })))
}

pub(super) async fn member_points_activities(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows: Vec<PointsActivity> = state
        .service
        .marketing()
        .list_points_activities()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| promotion_active(row.tenant_id.as_deref(), &principal.tenant_id, &row.status))
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn member_redeem_points(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<PromotionClaimBody>,
) -> Result<Json<Value>, WebError> {
    let order = state
        .service
        .marketing()
        .redeem_points(
            &principal.tenant_id,
            &principal.member_id,
            &id,
            &body.checkout_no,
            body.address,
            body.remark,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": order })))
}
