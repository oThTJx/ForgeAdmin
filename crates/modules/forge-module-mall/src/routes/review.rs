use super::*;

pub(super) async fn list_reviews(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.access")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let (page, size) = page_from_query(&params);
    let rows = state
        .service
        .review()
        .list_reviews(
            tenant_filter(&access).as_deref(),
            params.get("product_id").map(String::as_str),
            params.get("status").map(String::as_str),
            size as i64,
            (page - 1) as i64 * size as i64,
        )
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, 0, page, size)))
}

pub(super) async fn moderate_review(
    user: CurrentUser,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Json(body): Json<ModerateReviewBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "mall.review.manage")?;
    let access = mall_access(&user, state.tenant_scoped)?;
    let exists = state
        .service
        .review()
        .list_reviews(tenant_filter(&access).as_deref(), None, None, i64::MAX, 0)
        .await
        .map_err(map)?
        .into_iter()
        .any(|review| review.id == id);
    if !exists {
        return Err(WebError::NotFound);
    }
    let review = state
        .service
        .review()
        .moderate_review(&id, &body.status, body.reply.as_deref())
        .await
        .map_err(map)?;
    audit(
        &state.audit,
        &user,
        "review.moderate",
        &id,
        json!({ "status": review.status }),
    )
    .await?;
    Ok(Json(json!({ "data": review })))
}

pub(super) async fn member_create_review(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Json(body): Json<ReviewBody>,
) -> Result<Json<Value>, WebError> {
    let review = state
        .service
        .review()
        .create_review(
            &principal.tenant_id,
            &principal.member_id,
            &body.order_item_id,
            body.rating,
            &body.content,
            body.images,
        )
        .await
        .map_err(map)?;
    Ok(Json(json!({ "data": review })))
}

pub(super) async fn member_product_reviews(
    principal: MemberPrincipal,
    State(state): State<MallHttpState>,
    Path(id): Path<String>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let (page, size) = page_from_query(&params);
    let rows = state
        .service
        .review()
        .list_reviews(
            Some(principal.tenant_id.as_str()),
            Some(&id),
            Some("approved"),
            size as i64,
            (page - 1) as i64 * size as i64,
        )
        .await
        .map_err(map)?;
    Ok(Json(page_json_page(rows, 0, page, size)))
}
