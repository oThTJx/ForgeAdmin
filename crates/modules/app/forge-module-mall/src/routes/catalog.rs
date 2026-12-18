use super::*;

pub(super) async fn list_categories(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<Category> = state
        .service
        .catalog()
        .list_categories()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|c| mall_visible(&access, c.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn upsert_category(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<CategoryBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let categories = state
        .service
        .catalog()
        .list_categories()
        .await
        .map_err(map)?;
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        if let Some(existing) = categories.iter().find(|c| c.id == id) {
            if !mall_visible(&access, existing.tenant_id.as_deref()) {
                return Err(WebError::NotFound);
            }

            existing_tenant = existing.tenant_id.clone();
        }
    }
    let parent_id = body.parent_id.filter(|value| !value.is_empty());
    if let Some(parent) = parent_id.as_deref() {
        if parent == id {
            return Err(WebError::BadRequest(
                "category cannot be its own parent".into(),
            ));
        }
        let visible = categories
            .iter()
            .find(|row| row.id == parent && mall_visible(&access, row.tenant_id.as_deref()));
        if visible.is_none() {
            return Err(WebError::BadRequest("unknown parent category".into()));
        }
        let mut cursor = Some(parent.to_string());
        let mut depth = 0;
        while let Some(current) = cursor {
            if current == id {
                return Err(WebError::BadRequest("category cycle".into()));
            }
            depth += 1;
            if depth > categories.len() {
                return Err(WebError::BadRequest("category cycle".into()));
            }
            cursor = categories
                .iter()
                .find(|row| row.id == current)
                .and_then(|row| row.parent_id.clone());
        }
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let category = Category {
        id,
        parent_id,
        name: body.name,
        sort: body.sort,
        status: body.status,
        tenant_id,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let saved = state
        .service
        .catalog()
        .upsert_category(category)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "category.write",
        &saved.id,
        json!({ "name": saved.name, "status": saved.status }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

pub(super) async fn list_brands(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<Brand> = state
        .service
        .catalog()
        .list_brands()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn upsert_brand(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<BrandBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .catalog()
            .list_brands()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }

        existing_tenant = existing.tenant_id;
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let saved = state
        .service
        .catalog()
        .upsert_brand(Brand {
            id,
            name: body.name,
            logo_url: body.logo_url,
            sort: body.sort,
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
        "brand.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

pub(super) async fn list_freight_templates(
    user: CurrentUser,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let rows: Vec<FreightTemplate> = state
        .service
        .catalog()
        .list_freight_templates()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|row| mall_visible(&access, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows, "total": (rows_len(&rows)) })))
}

pub(super) async fn upsert_freight_template(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<FreightBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.clone().unwrap_or_default();
    let mut existing_tenant = None;
    if !id.is_empty() {
        let existing = state
            .service
            .catalog()
            .list_freight_templates()
            .await
            .map_err(map)?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(WebError::NotFound)?;
        if !mall_visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }

        existing_tenant = existing.tenant_id;
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let saved = state
        .service
        .catalog()
        .upsert_freight_template(FreightTemplate {
            id,
            name: body.name,
            base_cents: body.base_cents,
            free_over_cents: body.free_over_cents,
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
        "freight.write",
        &saved.id,
        json!({ "name": saved.name }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

pub(super) async fn list_products(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let (page, size) = page_from_query(&params);
    let filter = ProductFilter {
        merchant_id: params.get("merchant_id").cloned(),
        category_id: params.get("category_id").cloned(),
        status: params.get("status").cloned(),
        query: params.get("q").cloned(),
        tenant_id: tenant_filter(&access),
        // Platform rows (`tenant_id IS NULL`) belong to platform operators; a
        // tenant principal lists only its own catalog.
        include_global: matches!(access, MallAccess::All),
        on_sale_only: false,
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
    };
    let total = state
        .service
        .catalog()
        .count_products(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .catalog()
        .list_products(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

pub(super) async fn get_product(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .catalog()
        .get_product(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.product.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    Ok(Json(json!({ "data": view })))
}

pub(super) async fn upsert_product(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Json(body): Json<ProductBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let mut merchant_id = body.merchant_id.unwrap_or_default();
    let mut existing_tenant: Option<String> = None;
    if !id.is_empty() {
        if let Some(existing) = state
            .service
            .catalog()
            .get_product(&id)
            .await
            .map_err(map)?
        {
            if !mall_visible(&access, existing.product.tenant_id.as_deref()) {
                return Err(WebError::NotFound);
            }
            existing_tenant = existing.product.tenant_id;
            if merchant_id.is_empty() {
                merchant_id = existing.product.merchant_id;
            }
        }
    }
    let tenant_id = write_tenant_for(&user, state.tenant_scoped, existing_tenant.as_deref())?;
    let merchant = state
        .service
        .merchant()
        .get_merchant(&merchant_id)
        .await
        .map_err(map)?
        .ok_or_else(|| WebError::BadRequest("unknown merchant".into()))?;
    if !mall_visible(&access, merchant.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    let category_id = body.category_id.filter(|value| !value.is_empty());
    if let Some(category) = category_id.as_deref() {
        let exists = state
            .service
            .catalog()
            .list_categories()
            .await
            .map_err(map)?
            .into_iter()
            .any(|row| row.id == category && mall_visible(&access, row.tenant_id.as_deref()));
        if !exists {
            return Err(WebError::BadRequest("unknown category".into()));
        }
    }
    let brand_id = body.brand_id.filter(|value| !value.is_empty());
    if let Some(brand) = brand_id.as_deref() {
        let exists = state
            .service
            .catalog()
            .list_brands()
            .await
            .map_err(map)?
            .into_iter()
            .any(|row| row.id == brand && mall_visible(&access, row.tenant_id.as_deref()));
        if !exists {
            return Err(WebError::BadRequest("unknown brand".into()));
        }
    }
    let freight_template_id = body.freight_template_id.filter(|value| !value.is_empty());
    if let Some(template) = freight_template_id.as_deref() {
        let exists = state
            .service
            .catalog()
            .list_freight_templates()
            .await
            .map_err(map)?
            .into_iter()
            .any(|row| row.id == template && mall_visible(&access, row.tenant_id.as_deref()));
        if !exists {
            return Err(WebError::BadRequest("unknown freight template".into()));
        }
    }
    let product = Product {
        id,
        merchant_id,
        category_id,
        brand_id,
        freight_template_id,
        title: body.title,
        subtitle: body.subtitle,
        description: body.description,
        images: body.images,
        status: body.status,
        sort: body.sort,
        sales: 0,
        tax_bps: body.tax_bps,
        tenant_id,
        deleted: false,
        version: 0,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let skus = body
        .skus
        .into_iter()
        .map(|sku| Sku {
            id: sku.id.unwrap_or_default(),
            product_id: String::new(),
            merchant_id: String::new(),
            code: sku.code,
            spec: sku.spec,
            price_cents: sku.price_cents,
            compare_at_cents: sku.compare_at_cents,
            cost_cents: sku.cost_cents,
            stock: sku.stock,
            reserved: 0,
            status: sku.status,
            version: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        })
        .collect();
    let saved = state
        .service
        .upsert_product(product, skus, &user.user.id)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "product.write",
        &saved.product.id,
        json!({ "title": saved.product.title, "status": saved.product.status }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

pub(super) async fn set_product_status(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<StatusBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.product.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let view = state
        .service
        .catalog()
        .get_product(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !mall_visible(&access, view.product.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    if !matches!(
        body.status.as_str(),
        "draft" | "on_sale" | "off_sale" | "archived"
    ) {
        return Err(WebError::BadRequest("invalid product status".into()));
    }
    let mut product = view.product;
    product.status = body.status;
    let saved = state
        .service
        .upsert_product(product, view.skus, &user.user.id)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "product.status",
        &saved.product.id,
        json!({ "status": saved.product.status }),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

pub(super) async fn adjust_stock(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(sku_id): Path<String>,
    Json(body): Json<StockBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.inventory.adjust")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let products = state
        .service
        .catalog()
        .list_products(ProductFilter {
            tenant_id: tenant_filter(&access),
            include_global: matches!(access, MallAccess::All),
            ..ProductFilter::default()
        })
        .await
        .map_err(map)?;
    let visible = products.iter().any(|p| {
        p.skus.iter().any(|s| s.id == sku_id)
            && mall_visible(&access, p.product.tenant_id.as_deref())
    });
    if !visible {
        return Err(WebError::NotFound);
    }
    let sku = state
        .service
        .catalog()
        .adjust_stock(&sku_id, body.delta, &body.reason, &user.user.id)
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "inventory.adjust",
        &sku_id,
        json!({ "delta": body.delta, "reason": body.reason }),
    )
    .await?;
    Ok(Json(json!({ "data": sku })))
}

/// Storefront row ownership: a member reads its own tenant's rows plus the
/// shared platform catalog (`tenant_id IS NULL`, see `docs/COMMERCE.md`).
///
/// This is deliberately wider than the operator rule in [`mall_visible`] and is
/// keyed on the member's own tenant claim, never on "no tenant".
fn member_visible(principal_tenant: &str, row_tenant: Option<&str>) -> bool {
    row_tenant.is_none() || row_tenant == Some(principal_tenant)
}

pub(super) async fn member_categories(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
) -> Result<Json<Value>, WebError> {
    let rows: Vec<Category> = state
        .service
        .catalog()
        .list_categories()
        .await
        .map_err(map)?
        .into_iter()
        .filter(|c| c.status == "active")
        .filter(|c| member_visible(&principal.tenant_id, c.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "data": rows })))
}

pub(super) async fn member_products(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let (page, size) = page_from_query(&params);
    let filter = ProductFilter {
        merchant_id: params.get("merchant_id").cloned(),
        category_id: params.get("category_id").cloned(),
        status: None,
        query: params.get("q").cloned(),
        tenant_id: Some(principal.tenant_id.clone()),
        include_global: true,
        on_sale_only: true,
        limit: Some(size as i64),
        offset: Some(((page - 1) * size) as i64),
    };
    let total = state
        .service
        .catalog()
        .count_products(&filter)
        .await
        .map_err(map)?;
    let rows = state
        .service
        .catalog()
        .list_products(filter)
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, total, page, size)))
}

pub(super) async fn member_product(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let mut view = state
        .service
        .catalog()
        .get_product(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if view.product.status != "on_sale"
        || !member_visible(&principal.tenant_id, view.product.tenant_id.as_deref())
    {
        return Err(WebError::NotFound);
    }
    let merchant = state
        .service
        .merchant()
        .get_merchant(&view.product.merchant_id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if merchant.status != "active" {
        return Err(WebError::NotFound);
    }
    view.skus.retain(|sku| sku.status == "active");
    Ok(Json(json!({ "data": view })))
}
