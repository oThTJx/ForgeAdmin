use super::*;

impl DashboardStore for MemoryCatalog {
    fn dashboard_stats(
        &self,
        user_count: usize,
        session_count: usize,
        tenant_user_ids: Option<Vec<String>>,
    ) -> CatalogFuture<'_, Value> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let tenant_set = tenant_user_ids
                .map(|ids| ids.into_iter().collect::<std::collections::HashSet<_>>());
            let log_visible = |log: &LoginLogRecord| match &tenant_set {
                None => true,
                Some(set) => log
                    .user_id
                    .as_ref()
                    .map(|id| set.contains(id))
                    .unwrap_or(false),
            };
            let today = forge_auth::unix_now() / 86_400;
            let login_today = g
                .login_logs
                .iter()
                .filter(|l| log_visible(l) && l.success && l.at_unix / 86_400 == today)
                .count();
            let login_logs_total = g.login_logs.iter().filter(|l| log_visible(l)).count();
            let mut role_counts: BTreeMap<String, (String, usize)> = BTreeMap::new();
            for membership in g.memberships.values() {
                if let Some(set) = &tenant_set {
                    if !set.contains(&membership.user_id) {
                        continue;
                    }
                }
                for role_id in &membership.role_ids {
                    if let Some(role) = g.roles.get(role_id) {
                        if role.tenant_id != membership.tenant_id {
                            continue;
                        }
                        role_counts
                            .entry(role_id.clone())
                            .or_insert_with(|| (role.name.clone(), 0))
                            .1 += 1;
                    }
                }
            }
            let mut role_distribution: Vec<_> = role_counts
                .into_iter()
                .map(|(id, (name, value))| json!({ "id": id, "name": name, "value": value }))
                .collect();
            role_distribution.sort_by(|a, b| {
                b["value"]
                    .as_u64()
                    .cmp(&a["value"].as_u64())
                    .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
            });
            let login_trend: Vec<Value> = (0..7)
                .map(|offset| {
                    let day_unix = today.saturating_sub(6 - offset);
                    let (success, failed) = g
                        .login_logs
                        .iter()
                        .filter(|log| log_visible(log) && log.at_unix / 86_400 == day_unix)
                        .fold((0usize, 0usize), |(success, failed), log| {
                            if log.success {
                                (success + 1, failed)
                            } else {
                                (success, failed + 1)
                            }
                        });
                    json!({
                        "day_unix": day_unix,
                        "success": success,
                        "failed": failed,
                    })
                })
                .collect();
            let mut recent_logins: Vec<_> = g
                .login_logs
                .iter()
                .filter(|log| log_visible(log))
                .cloned()
                .collect();
            recent_logins.sort_by_key(|log| std::cmp::Reverse(log.at_unix));
            recent_logins.truncate(8);
            Ok(serde_json::json!({
                "users": user_count,
                "roles": g.roles.len(),
                "menus": g.menus.len(),
                "sessions": session_count,
                "login_today": login_today,
                "login_logs": login_logs_total,
                "login_trend": login_trend,
                "role_distribution": role_distribution,
                "recent_logins": recent_logins,
            }))
        })
    }
}
