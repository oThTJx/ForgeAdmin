use super::*;

pub(crate) async fn list_users(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.access")?;
    let access = actor_access(&user, &scope)?;
    let page = crate::paging::parse(&params, LIST_PAGE)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let (list, total) = match access_filter(access.as_ref()) {
        // Isolate **before** paging: slicing first and filtering afterwards would
        // report a deployment-wide `total` and shift the page window per tenant.
        Some(tenant) => {
            let needle = page.q.as_ref().map(|q| q.to_lowercase());
            let mut all: Vec<_> = users
                .list()
                .await
                .map_err(WebError::from)?
                .into_iter()
                .filter(|u| u.attrs.get("tenant") == Some(tenant))
                .filter(|u| {
                    needle
                        .as_ref()
                        .map(|n| u.username.to_lowercase().contains(n))
                        .unwrap_or(true)
                })
                .collect();
            all.sort_by(|a, b| a.username.cmp(&b.username));
            let total = all.len() as u64;
            let list = all
                .into_iter()
                .skip(page.start as usize)
                .take(page.limit as usize)
                .collect();
            (list, total)
        }
        None => users
            .list_page(page.q.clone(), page.start, page.limit)
            .await
            .map_err(WebError::from)?,
    };
    // One assignment-table read for the whole page instead of a per-user lookup.
    let extras: BTreeMap<String, UserProfileExtra> = catalog
        .list_user_extras()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .collect();
    let mut data = Vec::with_capacity(list.len());
    for u in &list {
        let extra = extras.get(&u.id).cloned().unwrap_or_default();
        data.push(public_user(u, &extra));
    }
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(crate) async fn create_user(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(catalog): State<SharedCatalog>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
    State(tenant_scope): State<SharedTenantScope>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.create")?;
    let requested_tenant = input
        .attrs
        .as_ref()
        .and_then(|map| map.get("tenant"))
        .cloned();
    let tenant = resolve_write_tenant(&user, &tenant_scope, requested_tenant.as_deref())?;
    if let Some(tenant) = &tenant {
        match catalog
            .get_tenant(tenant.clone())
            .await
            .map_err(WebError::Internal)?
        {
            Some(record) if record.status == crate::catalog::TenantStatus::Disabled => {
                return Err(WebError::Forbidden("tenant_disabled".into()));
            }
            Some(_) => {}
            None => catalog
                .ensure_tenant(tenant.clone())
                .await
                .map_err(WebError::Internal)?,
        }
    }
    if users
        .find_by_username(&input.username)
        .await
        .map_err(WebError::from)?
        .is_some()
    {
        return Err(WebError::Conflict("username already exists".into()));
    }
    let id = Uuid::new_v4().to_string();
    let password = input
        .password
        .filter(|p| !p.is_empty())
        .ok_or_else(|| WebError::BadRequest("password required".into()))?;
    forge_auth::validate_password(&password).map_err(WebError::BadRequest)?;
    let locale = input
        .locale
        .clone()
        .filter(|l| l == "zh-CN" || l == "en-US")
        .unwrap_or_else(|| "zh-CN".into());
    let role_ids = input.role_ids.unwrap_or_default();
    let dept_id = input.dept_id.filter(|d| !d.trim().is_empty());
    // Resolve permissions **and** data scope together so both land in the single
    // `users.save` below.
    let (permissions, scope) = crate::authz_sync::resolve_user_authz(&*catalog, &role_ids)
        .await
        .map_err(WebError::Internal)?;
    // A role set may grant permissions the actor holds but a data scope wider
    // than the actor's own — role assignment must not become a scope escalation.
    crate::validate_scope_escalation(
        &user.user.permissions,
        &user.user.attrs,
        scope.data_scope,
        &scope.dept_ids,
    )
    .map_err(WebError::Forbidden)?;
    let changing_tenant = requested_tenant.is_some();
    crate::validate_user_mutation(crate::UserMutationCheck {
        actor_id: &user.user.id,
        actor_permissions: &user.user.permissions,
        target_id: "", // create: never self
        changing_roles: !role_ids.is_empty(),
        changing_status: input.status.is_some(),
        changing_tenant,
        resulting_permissions: &permissions,
    })
    .map_err(WebError::Forbidden)?;
    let mut attrs = forge_kernel::core::AttrMap::new();
    if let Some(map) = input.attrs {
        let map: BTreeMap<String, String> =
            map.into_iter().filter(|(key, _)| key != "tenant").collect();
        crate::reject_protected_attrs(map.keys().map(|s| s.as_str()))
            .map_err(WebError::Forbidden)?;
        for (k, v) in map {
            if k == "tenant" {
                continue;
            }
            attrs.insert(k, v);
        }
    }
    if let Some(tenant) = &tenant {
        attrs.insert("tenant", tenant.as_str());
    }
    validate_dept_tenant(tenant.as_deref(), &*catalog, dept_id.as_deref()).await?;
    sync_dept_scope(&mut attrs, &*catalog, dept_id.as_deref()).await?;
    write_scope_attrs(&mut attrs, &scope);
    let account = UserAccount {
        id: id.clone(),
        username: input.username,
        password: hasher.hash(&password).map_err(WebError::from)?,
        status: if input.status.as_deref() == Some("disabled") {
            UserStatus::Disabled
        } else {
            UserStatus::Active
        },
        permissions,
        perm_version: 1,
        deleted: false,
        attrs,
        allowed_entries: input
            .allowed_entries
            .unwrap_or_else(|| vec!["admin".into()]),
        locale,
    };
    users.save(account.clone()).await.map_err(WebError::from)?;
    catalog
        .set_user_extra(id.clone(), UserProfileExtra { role_ids, dept_id })
        .await
        .map_err(WebError::Internal)?;
    let extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let welcome = welcome_notify(&id, &account.locale);
    let key = IdempotencyKey::new(format!("welcome:{id}"))
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let _ = publisher.notify_user(&system_ctx(), &key, welcome).await;
    let data = public_user(&account, &extra);
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "create",
        None,
        Some(data.clone()),
    )
    .await?;
    Ok(Json(json!({ "data": data })))
}

pub(crate) async fn update_user(
    user: CurrentUser,
    Path(id): Path<String>,
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(catalog): State<SharedCatalog>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    State(scope): State<SharedTenantScope>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // Tenant isolation runs first: a cross-tenant target is reported as missing
    // (404), so probing cannot even confirm the account exists — and the builtin
    // guard below never hints at it either.
    let access = actor_access(&user, &scope)?;
    if !access_visible(access.as_ref(), account.attrs.get("tenant")) {
        return Err(WebError::NotFound);
    }
    let before_extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let before = public_user(&account, &before_extra);
    // The bootstrap administrator is frozen: its identity, status, role set,
    // department and entry allowlist are not editable (password reset stays
    // available).
    if crate::is_builtin_user(&id)
        && (input.status.is_some()
            || input.role_ids.is_some()
            || input.dept_id.is_some()
            || input.allowed_entries.is_some()
            || input.username != account.username)
    {
        return Err(WebError::Forbidden("builtin_user_protected".into()));
    }
    if input.username != account.username {
        if let Some(existing) = users
            .find_by_username(&input.username)
            .await
            .map_err(WebError::from)?
        {
            if existing.id != id {
                return Err(WebError::Conflict("username already exists".into()));
            }
        }
    }
    account.username = input.username;
    let mut revoke_sessions = false;
    let previous_status = account.status;
    let previous_entries = account.allowed_entries.clone();
    let changing_roles = input.role_ids.is_some();
    let changing_status = input.status.is_some();
    let requested_tenant = input
        .attrs
        .as_ref()
        .and_then(|map| map.get("tenant"))
        .cloned();
    let changing_tenant = scope.required && requested_tenant.is_some();
    let target_tenant = if changing_tenant {
        resolve_write_tenant(&user, &scope, requested_tenant.as_deref())?
    } else {
        account.attrs.get("tenant").map(str::to_string)
    };
    if changing_tenant {
        if let Some(tenant) = &target_tenant {
            match catalog
                .get_tenant(tenant.clone())
                .await
                .map_err(WebError::Internal)?
            {
                Some(record) if record.status == crate::catalog::TenantStatus::Disabled => {
                    return Err(WebError::Forbidden("tenant_disabled".into()));
                }
                Some(_) => {}
                None => catalog
                    .ensure_tenant(tenant.clone())
                    .await
                    .map_err(WebError::Internal)?,
            }
        }
    }

    let mut extra = before_extra;
    // Re-enabling a disabled account re-materializes its authorization too: a
    // disabled account is skipped by role/menu propagation (`authz_sync`), so
    // its stored permissions and scope may have gone stale while it was off.
    let next_status = input.status.as_deref().map(|status| {
        if status == "disabled" {
            UserStatus::Disabled
        } else {
            UserStatus::Active
        }
    });
    let re_enabling =
        next_status == Some(UserStatus::Active) && previous_status == UserStatus::Disabled;
    let materialize_roles = input.role_ids.clone().or_else(|| {
        if re_enabling {
            Some(extra.role_ids.clone())
        } else {
            None
        }
    });
    let mut pending_permissions = account.permissions.clone();
    let mut resolved_scope = None;
    if let Some(role_ids) = &materialize_roles {
        let (permissions, scope) = crate::authz_sync::resolve_user_authz(&*catalog, role_ids)
            .await
            .map_err(WebError::Internal)?;
        // The roles may grant a data scope wider than the actor's own.
        crate::validate_scope_escalation(
            &user.user.permissions,
            &user.user.attrs,
            scope.data_scope,
            &scope.dept_ids,
        )
        .map_err(WebError::Forbidden)?;
        pending_permissions = permissions;
        resolved_scope = Some(scope);
    }
    crate::validate_user_mutation(crate::UserMutationCheck {
        actor_id: &user.user.id,
        actor_permissions: &user.user.permissions,
        target_id: &id,
        changing_roles,
        changing_status,
        changing_tenant,
        resulting_permissions: &pending_permissions,
    })
    .map_err(WebError::Forbidden)?;

    // Guard the deployment's last super administrator: disabling the account or
    // leaving it without an active builtin role would lock everyone out. The
    // guard is deployment-wide (R12), and it is skipped outright for a target
    // that is not currently a super administrator — the common case, and one that
    // must not pay for a full super-admin scan.
    let drops_super = if input.status.as_deref() == Some("disabled") {
        true
    } else if let Some(role_ids) = &input.role_ids {
        !retains_super_admin(&*catalog, role_ids, &pending_permissions).await?
    } else {
        false
    };
    if drops_super {
        let target_is_super =
            retains_super_admin(&*catalog, &extra.role_ids, &account.permissions).await?;
        if target_is_super {
            let supers = crate::authz_sync::super_admin_ids(&*catalog, &*users)
                .await
                .map_err(WebError::Internal)?;
            if crate::would_remove_last_super_admin(&supers, &id, false) {
                return Err(WebError::Forbidden("last_super_admin".into()));
            }
        }
    }

    if let Some(pw) = input.password {
        if !pw.is_empty() {
            forge_auth::validate_password(&pw).map_err(WebError::BadRequest)?;
            account.password = hasher.hash(&pw).map_err(WebError::from)?;
            revoke_sessions = true;
        }
    }
    if let Some(status) = next_status {
        account.status = status;
        if account.status == UserStatus::Disabled && previous_status != UserStatus::Disabled {
            revoke_sessions = true;
        }
    }
    if let Some(role_ids) = materialize_roles {
        let new_permissions = pending_permissions.clone();
        // Roles, materialized permissions and materialized scope all land in the
        // same save; only a real change bumps `perm_version` (once) and revokes.
        let mut changed = extra.role_ids != role_ids || account.permissions != new_permissions;
        if let Some(scope) = &resolved_scope {
            changed |= !scope_matches(&account.attrs, scope);
        }
        extra.role_ids = role_ids;
        account.permissions = new_permissions;
        if let Some(scope) = resolved_scope.take() {
            write_scope_attrs(&mut account.attrs, &scope);
        }
        if changed {
            account.perm_version = account.perm_version.saturating_add(1);
            revoke_sessions = true;
        }
    }
    if let Some(dept) = input.dept_id {
        let next = (!dept.trim().is_empty()).then_some(dept);
        // Only a *changed* assignment is validated. A form re-sends the stored
        // value on every edit, and a stored stored dept (a row from before the
        // required-mode flip, still carrying a NULL tenant) would otherwise make
        // the account un-updatable forever.
        if next != extra.dept_id || changing_tenant {
            validate_dept_tenant(target_tenant.as_deref(), &*catalog, next.as_deref()).await?;
        }
        extra.dept_id = next;
    }
    if let Some(entries) = input.allowed_entries {
        if entries != previous_entries {
            revoke_sessions = true;
        }
        account.allowed_entries = entries;
    }
    if let Some(loc) = input.locale.as_deref() {
        if loc == "zh-CN" || loc == "en-US" {
            account.locale = loc.to_string();
        }
    }
    if let Some(map) = input.attrs {
        let map: BTreeMap<String, String> =
            map.into_iter().filter(|(key, _)| key != "tenant").collect();
        crate::reject_protected_attrs(map.keys().map(|s| s.as_str()))
            .map_err(WebError::Forbidden)?;
        // A whole-map profile replacement must not wipe server-owned attrs:
        // otherwise a plain profile edit would drop the data scope and leave the
        // account on the single-owner fallback.
        let preserved: Vec<(String, String)> = SERVER_OWNED_ATTRS
            .iter()
            .filter_map(|key| {
                account
                    .attrs
                    .get(key)
                    .map(|value| ((*key).to_string(), value.to_string()))
            })
            .collect();
        let mut attrs = forge_kernel::core::AttrMap::new();
        for (k, v) in map {
            if k == "tenant" {
                continue;
            }
            attrs.insert(k, v);
        }
        for (k, v) in preserved {
            attrs.insert(k, v);
        }
        account.attrs = attrs;
    }
    if changing_tenant {
        match &target_tenant {
            Some(tenant) => {
                account.attrs.insert("tenant", tenant.as_str());
            }
            None => {
                account.attrs.remove("tenant");
            }
        }
        account.perm_version = account.perm_version.saturating_add(1);
        revoke_sessions = true;
    }
    // Dept may change independently of attrs; keep both denormalized keys fresh.
    sync_dept_scope(&mut account.attrs, &*catalog, extra.dept_id.as_deref()).await?;
    users.save(account.clone()).await.map_err(WebError::from)?;
    catalog
        .set_user_extra(id.clone(), extra.clone())
        .await
        .map_err(WebError::Internal)?;
    if revoke_sessions {
        let _ = inv.revoke_user_sessions(&id).await;
    }
    let after = public_user(&account, &extra);
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "update",
        Some(before),
        Some(after.clone()),
    )
    .await?;
    Ok(Json(json!({ "data": after })))
}

pub(crate) async fn delete_user(
    user: CurrentUser,
    Path(id): Path<String>,
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.delete")?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // Tenant isolation before the self/builtin guards: a cross-tenant target is
    // simply missing (404) and must not be distinguishable from an unknown id.
    let access = actor_access(&user, &scope)?;
    if !access_visible(access.as_ref(), account.attrs.get("tenant")) {
        return Err(WebError::NotFound);
    }
    if id == user.user.id {
        return Err(WebError::Forbidden("self_delete".into()));
    }
    if crate::is_builtin_user(&id) {
        return Err(WebError::Forbidden("builtin_user_protected".into()));
    }
    // Deployment-wide (R12), and only scanned when the target is a super admin.
    let extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    if retains_super_admin(&*catalog, &extra.role_ids, &account.permissions).await? {
        let supers = crate::authz_sync::super_admin_ids(&*catalog, &*users)
            .await
            .map_err(WebError::Internal)?;
        if crate::would_remove_last_super_admin(&supers, &id, false) {
            return Err(WebError::Forbidden("last_super_admin".into()));
        }
    }
    account.deleted = true;
    account.status = UserStatus::Disabled;
    users.save(account).await.map_err(WebError::from)?;
    let _ = inv.revoke_user_sessions(&id).await;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}
