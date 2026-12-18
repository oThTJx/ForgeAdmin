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
    // Directory memberships by shell: tenant rows for a tenant actor / selected
    // tenant context; deployment rows for the control shell (`TenantAccess::All`).
    let mut memberships = match access_filter(access.as_ref()) {
        Some(tenant) => catalog
            .list_memberships_for_tenant(tenant.to_string())
            .await
            .map_err(WebError::Internal)?,
        None => catalog
            .list_platform_memberships()
            .await
            .map_err(WebError::Internal)?,
    };
    // Data scope narrows the directory without changing the shell: platform
    // admins and accounts without scope attrs stay unrestricted, while an
    // explicit `self`/`dept` scope limits rows to the actor and named depts.
    if !user.user.is_super_admin {
        let mut scope = crate::data_authz::scope_from_attrs(&user.user.attrs);
        if scope.scope == crate::role_model::DataScope::DeptAndSub {
            let depts = catalog.list_depts().await.map_err(WebError::Internal)?;
            scope.dept_ids = crate::data_authz::expand_dept_subtree(&scope.dept_ids, &depts);
        }
        if scope.scope != crate::role_model::DataScope::All {
            memberships.retain(|row| {
                crate::data_authz::membership_visible(&scope, &user.user.id, row)
            });
        }
    }
    // Isolate **before** paging so `total` and the slice describe the shell's
    // directory — never a deployment-wide user table mixed with tenant rows.
    // The control shell reads across tenants: every live account is in scope.
    // A tenant shell (or a selected tenant context) narrows to that tenant's
    // active memberships before paging.
    let member_ids: std::collections::BTreeSet<String> =
        if access_filter(access.as_ref()).is_none() {
            users
                .list()
                .await
                .map_err(WebError::from)?
                .into_iter()
                .filter(|account| !account.deleted)
                .map(|account| account.id)
                .collect()
        } else {
            memberships
                .iter()
                .filter(|m| m.status == MembershipStatus::Active)
                .map(|m| m.user_id.clone())
                .collect()
        };
    let needle = page.q.as_ref().map(|q| q.to_lowercase());
    let mut all: Vec<_> = users
        .list()
        .await
        .map_err(WebError::from)?
        .into_iter()
        .filter(|u| member_ids.contains(&u.id))
        .filter(|u| {
            needle
                .as_ref()
                .map(|n| u.username.to_lowercase().contains(n))
                .unwrap_or(true)
        })
        .collect();
    all.sort_by(|a, b| a.username.cmp(&b.username));
    let total = all.len() as u64;
    let list: Vec<_> = all
        .into_iter()
        .skip(page.start as usize)
        .take(page.limit as usize)
        .collect();
    // One membership read for the whole page instead of a per-user lookup.
    let by_user: BTreeMap<String, UserTenantMembership> =
        memberships
            .into_iter()
            .fold(BTreeMap::new(), |mut acc, row| {
                acc.insert(row.user_id.clone(), row);
                acc
            });
    let mut data = Vec::with_capacity(list.len());
    for u in &list {
        data.push(masked_user(&user, public_user(u, by_user.get(&u.id))));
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
    let platform = input.is_super_admin.unwrap_or(false);
    if platform && !crate::tenant::is_super_admin_actor(&user) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    let requested_tenant = requested_tenant_id(&input);
    if platform && requested_tenant.is_some() {
        return Err(WebError::BadRequest(
            "platform_admin_membership_exclusive".into(),
        ));
    }
    // Control shell creates deployment principals (invite / super-admin paths),
    // never tenant members — tenant-shell create keeps the existing path.
    if crate::tenant::is_platform_domain_actor(&user) && !platform {
        return Err(WebError::BadRequest(
            "control_shell_tenant_create_forbidden".into(),
        ));
    }
    let tenant = if platform {
        None
    } else {
        let tenant = resolve_write_tenant(&user, &tenant_scope, requested_tenant.as_deref())?;
        let Some(tenant) = tenant else {
            return Err(WebError::BadRequest("tenant_required".into()));
        };
        require_existing_tenant(catalog.as_ref(), &tenant).await?;
        Some(tenant)
    };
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
    // Membership role ids are tenant role ids only: a template id or another
    // tenant's role id is rejected here, in the store path.
    if let Some(tenant) = tenant.as_deref() {
        crate::tenant::validate_tenant_role_ids(catalog.as_ref(), tenant, &role_ids)
            .await
            .map_err(WebError::BadRequest)?;
    }
    // Resolve permissions **and** data scope together so both land in the single
    // `users.save` below.
    let (permissions, scope) = crate::authz_sync::resolve_user_authz(
        &*catalog,
        tenant
            .as_deref()
            .unwrap_or(forge_kernel::core::SINGLE_TENANT_ID),
        &role_ids,
    )
    .await
    .map_err(WebError::Internal)?;
    // A role set may grant permissions the actor holds but a data scope wider
    // than the actor's own — role assignment must not become a scope escalation.
    crate::validate_scope_escalation(
        user.permission_codes(),
        &user.user.attrs,
        scope.data_scope,
        &scope.dept_ids,
    )
    .map_err(WebError::Forbidden)?;
    let changing_tenant = requested_tenant.is_some();
    crate::validate_user_mutation(crate::UserMutationCheck {
        actor_id: &user.user.id,
        actor_permissions: user.permission_codes(),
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
    validate_dept_tenant(tenant.as_deref(), &*catalog, dept_id.as_deref()).await?;
    if let Some(email) = input.email.as_deref() {
        let normalized = email.trim().to_lowercase();
        if normalized.is_empty() {
            attrs.remove("email");
        } else {
            if !normalized.contains('@') {
                return Err(WebError::BadRequest("invalid_email".into()));
            }
            attrs.insert("email", normalized);
        }
    }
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
        permissions: permissions.clone(),
        perm_version: 1,
        deleted: false,
        attrs,
        allowed_entries: input
            .allowed_entries
            .unwrap_or_else(|| vec!["admin".into()]),
        locale,
        is_super_admin: platform,
    };
    users.save(account.clone()).await.map_err(WebError::from)?;
    let membership = match &tenant {
        Some(tenant) => Some(
            write_user_membership(
                catalog.as_ref(),
                &id,
                RoleScope::Tenant,
                Some(tenant.as_str()),
                role_ids,
                dept_id,
                permissions,
            )
            .await?,
        ),
        // Platform principal: always stamp a deployment membership so the
        // control-shell directory (list_platform_memberships) can see them.
        None if platform => Some(
            write_user_membership(
                catalog.as_ref(),
                &id,
                RoleScope::Deployment,
                None,
                role_ids,
                dept_id,
                permissions,
            )
            .await?,
        ),
        None => None,
    };
    let welcome = welcome_notify(&id, &account.locale);
    let key = IdempotencyKey::new(format!("welcome:{id}"))
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let _ = publisher.notify_user(&system_ctx(), &key, welcome).await;
    let data = public_user(&account, membership.as_ref());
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
    Ok(Json(json!({ "data": masked_user(&user, data) })))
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
    // (404), so probing cannot even confirm the account exists — and the
    // bootstrap-account guard below never hints at it either.
    let access = actor_access(&user, &scope)?;
    if !user_visible_in_access(catalog.as_ref(), access.as_ref(), &account, None).await? {
        return Err(WebError::NotFound);
    }
    // Design §5.1: only a super-admin may edit / re-role / demote another
    // super-admin (roles, status, flag, profile).
    if account.is_super_admin && !crate::tenant::is_super_admin_actor(&user) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    let existing_memberships = catalog
        .list_memberships_for_user(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let home_tenant = access_filter(access.as_ref())
        .map(str::to_string)
        .or_else(|| {
            existing_memberships
                .iter()
                .find(|m| m.status == MembershipStatus::Active)
                .and_then(|m| m.tenant_id.clone())
        });
    // Control / deployment principals have no tenant_id: load the platform row.
    let before_membership = match home_tenant.as_deref() {
        Some(tenant) => catalog
            .get_membership(id.clone(), tenant.to_string())
            .await
            .map_err(WebError::Internal)?,
        None => catalog
            .get_platform_membership(id.clone())
            .await
            .map_err(WebError::Internal)?,
    };
    let before = public_user(&account, before_membership.as_ref());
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
    let mut revoke_sessions = false;
    let previous_status = account.status;
    let previous_entries = account.allowed_entries.clone();
    let changing_roles = input.role_ids.is_some();
    let changing_status = input.status.is_some();
    let requested_tenant = requested_tenant_id(&input);
    account.username = input.username;
    let set_platform = input.is_super_admin;
    if set_platform == Some(true) && !crate::tenant::is_super_admin_actor(&user) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    // Design §5.1: demotion is a super-admin-only action (same as promotion).
    if set_platform == Some(false)
        && account.is_super_admin
        && !crate::tenant::is_super_admin_actor(&user)
    {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    if set_platform == Some(true) && requested_tenant.is_some() {
        return Err(WebError::BadRequest(
            "platform_admin_membership_exclusive".into(),
        ));
    }
    let changing_tenant = scope.is_multi() && requested_tenant.is_some();
    // Deployment directory / platform flag: never stamp a tenant membership.
    let deployment_principal = account.is_super_admin
        || set_platform == Some(true)
        || matches!(access.as_ref(), Some(TenantAccess::All))
        || existing_memberships.iter().any(|m| {
            m.status == MembershipStatus::Active && m.scope == RoleScope::Deployment
        });
    let target_tenant = if deployment_principal {
        None
    } else if changing_tenant {
        resolve_write_tenant(&user, &scope, requested_tenant.as_deref())?
    } else {
        // Single mode (and a tenant-shell edit without a tenant switch)
        // resolves the tenant the same way a create does: `default` or the
        // actor's own, never "no tenant".
        match home_tenant.clone() {
            Some(tenant) => Some(tenant),
            None => resolve_write_tenant(&user, &scope, None).ok().flatten(),
        }
    };
    if changing_tenant {
        if let Some(tenant) = &target_tenant {
            require_existing_tenant(catalog.as_ref(), tenant).await?;
        }
    }
    if set_platform == Some(false)
        && target_tenant.is_none()
        && !existing_memberships
            .iter()
            .any(|m| m.status == MembershipStatus::Active)
    {
        return Err(WebError::BadRequest("tenant_required".into()));
    }

    let before_role_ids = before_membership
        .as_ref()
        .map(|m| m.role_ids.clone())
        .unwrap_or_default();
    let mut role_ids = before_role_ids.clone();
    let mut dept_id = before_membership.as_ref().and_then(|m| m.dept_id.clone());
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
    if let Some(before_row) = before_membership.as_ref() {
        let owner_tenant = before_row
            .tenant_id
            .clone()
            .or_else(|| target_tenant.clone());
        if let Some(owner_tenant) = owner_tenant.as_deref() {
            let was_owner = before_row.status == MembershipStatus::Active
                && membership_holds_owner_role(owner_tenant, &before_row.role_ids);
            let removes_owner = next_status == Some(UserStatus::Disabled)
                || set_platform == Some(true)
                || (input.role_ids.as_ref().is_some_and(|roles| {
                    !membership_holds_owner_role(owner_tenant, roles)
                }))
                || (changing_tenant
                    && before_row.tenant_id.as_deref() != target_tenant.as_deref());
            if was_owner && removes_owner {
                ensure_last_owner_remains(catalog.as_ref(), users.as_ref(), owner_tenant, &id)
                    .await?;
            }
        }
    }
    let materialize_roles = input
        .role_ids
        .clone()
        .or_else(|| re_enabling.then(|| role_ids.clone()));
    if let Some(next_roles) = &input.role_ids {
        if let Some(tenant) = target_tenant.as_deref() {
            crate::tenant::validate_tenant_role_ids(catalog.as_ref(), tenant, next_roles)
                .await
                .map_err(WebError::BadRequest)?;
        }
    }
    let mut pending_permissions = account.permissions.clone();
    let mut resolved_scope = None;
    if let Some(roles) = &materialize_roles {
        let (permissions, scope) = crate::authz_sync::resolve_user_authz(
            &*catalog,
            target_tenant
                .as_deref()
                .unwrap_or(forge_kernel::core::SINGLE_TENANT_ID),
            roles,
        )
        .await
        .map_err(WebError::Internal)?;
        // The roles may grant a data scope wider than the actor's own.
        crate::validate_scope_escalation(
            user.permission_codes(),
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
        actor_permissions: user.permission_codes(),
        target_id: &id,
        changing_roles,
        changing_status,
        changing_tenant,
        resulting_permissions: &pending_permissions,
    })
    .map_err(WebError::Forbidden)?;

    // Guard the deployment's last super administrator (design §5.1 / R12):
    // disable or demote would lock everyone out. The flag is the only source of
    // platform authority; skip the scan when the target is not a super.
    let demoting_super = set_platform == Some(false) && account.is_super_admin;
    if account.is_super_admin
        && (input.status.as_deref() == Some("disabled") || demoting_super)
    {
        let supers = crate::authz_sync::super_admin_ids(&*users)
            .await
            .map_err(WebError::Internal)?;
        if crate::would_remove_last_super_admin(&supers, &id, false) {
            return Err(WebError::Forbidden("last_super_admin".into()));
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
    if let Some(roles) = materialize_roles {
        let new_permissions = pending_permissions.clone();
        // Roles, materialized permissions and materialized scope all land in the
        // same save; only a real change bumps `perm_version` (once) and revokes.
        let mut changed = before_role_ids != roles || account.permissions != new_permissions;
        if let Some(scope) = &resolved_scope {
            changed |= !scope_matches(&account.attrs, scope);
        }
        role_ids = roles;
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
        // value on every edit, and a stored dept (a row from before the
        // required-mode flip, still carrying a NULL tenant) would otherwise make
        // the account un-updatable forever.
        if next != dept_id || changing_tenant {
            validate_dept_tenant(target_tenant.as_deref(), &*catalog, next.as_deref()).await?;
        }
        dept_id = next;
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
        if input.email.is_none() {
            if let Some(email) = account.attrs.get("email") {
                attrs.insert("email", email.to_string());
            }
        }
        account.attrs = attrs;
    }
    if let Some(email) = input.email.as_deref() {
        let normalized = email.trim().to_lowercase();
        if normalized.is_empty() {
            account.attrs.remove("email");
        } else {
            if !normalized.contains('@') {
                return Err(WebError::BadRequest("invalid_email".into()));
            }
            account.attrs.insert("email", normalized);
        }
    }
    if let Some(flag) = set_platform {
        if flag != account.is_super_admin {
            account.is_super_admin = flag;
            account.perm_version = account.perm_version.saturating_add(1);
            revoke_sessions = true;
        }
    }
    if account.is_super_admin && target_tenant.is_some() {
        return Err(WebError::BadRequest(
            "platform_admin_membership_exclusive".into(),
        ));
    }
    if changing_tenant || set_platform == Some(true) {
        account.attrs.remove("tenant");
        account.perm_version = account.perm_version.saturating_add(1);
        revoke_sessions = true;
    }
    // Dept may change independently of attrs; keep both denormalized keys fresh.
    sync_dept_scope(&mut account.attrs, &*catalog, dept_id.as_deref()).await?;
    users.save(account.clone()).await.map_err(WebError::from)?;
    let membership = if account.is_super_admin || deployment_principal {
        // Promoting / repairing a platform principal: drop any tenant rows,
        // then upsert the deployment membership (roles may change).
        let had_tenant = existing_memberships
            .iter()
            .any(|m| m.status == MembershipStatus::Active && m.tenant_id.is_some());
        if had_tenant {
            clear_user_memberships(catalog.as_ref(), &id).await?;
        }
        Some(
            write_user_membership(
                catalog.as_ref(),
                &id,
                RoleScope::Deployment,
                None,
                role_ids,
                dept_id,
                account.permissions.clone(),
            )
            .await?,
        )
    } else if let Some(tenant) = &target_tenant {
        if changing_tenant {
            clear_user_memberships(catalog.as_ref(), &id).await?;
        }
        Some(
            write_user_membership(
                catalog.as_ref(),
                &id,
                RoleScope::Tenant,
                Some(tenant.as_str()),
                role_ids,
                dept_id,
                account.permissions.clone(),
            )
            .await?,
        )
    } else {
        None
    };
    if revoke_sessions {
        let _ = inv.revoke_user_sessions(&id).await;
    }
    let after = public_user(&account, membership.as_ref());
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
    Ok(Json(json!({ "data": masked_user(&user, after) })))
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
    // Tenant isolation before the self/bootstrap-account guards: a cross-tenant
    // target is simply missing (404) and must not be distinguishable from an
    // unknown id.
    let access = actor_access(&user, &scope)?;
    if !user_visible_in_access(catalog.as_ref(), access.as_ref(), &account, None).await? {
        return Err(WebError::NotFound);
    }
    if id == user.user.id {
        return Err(WebError::Forbidden("self_delete".into()));
    }
    if crate::is_builtin_user(&id) {
        return Err(WebError::Forbidden("builtin_user_protected".into()));
    }
    // Design §5.1: non-super may not delete a super-admin account.
    if account.is_super_admin && !crate::tenant::is_super_admin_actor(&user) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    for membership in catalog
        .list_memberships_for_user(id.clone())
        .await
        .map_err(WebError::Internal)?
    {
        if let Some(tenant_id) = membership.tenant_id.as_deref() {
            if membership.status == MembershipStatus::Active
                && membership_holds_owner_role(tenant_id, &membership.role_ids)
            {
                ensure_last_owner_remains(catalog.as_ref(), users.as_ref(), tenant_id, &id)
                    .await?;
            }
        }
    }
    // Deployment-wide (R12), and only scanned when the target holds the flag.
    if account.is_super_admin {
        let supers = crate::authz_sync::super_admin_ids(&*users)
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
