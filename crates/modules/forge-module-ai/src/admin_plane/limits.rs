use super::*;

impl AdminPlane {
    pub fn list_rate_limits(&self) -> Vec<AdmissionPolicyRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .rate_limits
            .values()
            .cloned()
            .collect()
    }

    pub async fn upsert_rate_limit(
        &self,
        id: String,
        policy: RateLimitPolicy,
        expected_version: Option<u64>,
    ) -> Result<AdmissionPolicyRecord, AiError> {
        let record = {
            let state = self.state.lock().expect("admin plane");
            let next_version = match (state.rate_limits.get(&id), expected_version) {
                (None, _) => 1,
                (Some(existing), Some(v)) if existing.version == v => v + 1,
                (Some(_), Some(_)) => {
                    return Err(AiError::new(
                        error_codes::AI_VERSION_CONFLICT,
                        "optimistic version conflict",
                    ));
                }
                (Some(existing), None) => existing.version + 1,
            };
            AdmissionPolicyRecord {
                id: id.clone(),
                version: next_version,
                policy: policy.clone(),
            }
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store
                .upsert_rate_limit_policy(&id, &policy, expected_version)
                .await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .rate_limits
            .insert(id, record.clone());
        self.commit_live(rollback).await?;
        Ok(record)
    }

    pub async fn delete_rate_limit(&self, id: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if state
                .routes
                .iter()
                .any(|r| r.admission.as_deref() == Some(id))
            {
                return Err(AiError::invalid_request(
                    "rate-limit policy still referenced by routes",
                ));
            }
            if !state.rate_limits.contains_key(id) {
                return Err(AiError::invalid_request("rate-limit policy not found"));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_rate_limit_policy(id).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .rate_limits
            .remove(id);
        self.commit_live(rollback).await?;
        Ok(())
    }

    pub fn list_budgets(&self) -> Vec<BudgetPolicyRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .budgets
            .values()
            .cloned()
            .collect()
    }

    pub fn get_budget(&self, id: &str) -> Option<BudgetPolicyRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .budgets
            .get(id)
            .cloned()
    }

    pub async fn upsert_budget(
        &self,
        mut record: BudgetPolicyRecord,
        expected_version: Option<u64>,
    ) -> Result<BudgetPolicyRecord, AiError> {
        record.id = record.id.trim().to_string();
        record.name = record.name.trim().to_string();
        validate_public_id("budget", &record.id, 128)?;
        validate_policy(&record).map_err(map_policy_err)?;

        let now = now_unix_ms();
        let next = {
            let state = self.state.lock().expect("admin plane");
            let existing = state.budgets.get(&record.id).cloned();
            match (existing.as_ref(), expected_version) {
                (Some(current), Some(expected)) if current.version != expected => {
                    return Err(AiError::new(
                        error_codes::AI_VERSION_CONFLICT,
                        "optimistic version conflict",
                    ));
                }
                (None, Some(_)) => {
                    return Err(AiError::invalid_request("budget policy not found"));
                }
                _ => {}
            }
            for other in state.budgets.values() {
                if other.id == record.id {
                    continue;
                }
                if other.name.eq_ignore_ascii_case(&record.name) {
                    return Err(AiError::invalid_request(format!(
                        "budget name `{}` is already in use",
                        record.name
                    )));
                }
                if other.scope == record.scope && other.budget_window == record.budget_window {
                    return Err(AiError::invalid_request(
                        "a budget policy already exists for this scope and window",
                    ));
                }
            }
            let mut next = record;
            next.version = existing
                .as_ref()
                .map(|current| current.version + 1)
                .unwrap_or(1);
            next.created_at_unix_ms = existing
                .as_ref()
                .map(|current| current.created_at_unix_ms)
                .unwrap_or(now);
            next.updated_at_unix_ms = now;
            next
        };

        #[cfg(feature = "postgres")]
        let next = if let Some(store) = &self.store {
            let version = store.upsert_budget_policy(&next, expected_version).await?;
            let mut persisted = next;
            persisted.version = version;
            persisted
        } else {
            next
        };
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .budgets
            .insert(next.id.clone(), next.clone());
        self.commit_live(rollback).await?;
        Ok(next)
    }

    pub async fn delete_budget(&self, id: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if !state.budgets.contains_key(id) {
                return Err(AiError::invalid_request("budget policy not found"));
            }
            if state
                .routes
                .iter()
                .any(|route| route.budget_policy_id.as_deref() == Some(id))
            {
                return Err(AiError::invalid_request(
                    "budget policy is bound to routes; unbind before deleting",
                ));
            }
        }
        if let Some(ledger) = &self.budget {
            if ledger
                .active_reservation_count(id)
                .map_err(map_ledger_err)?
                > 0
            {
                return Err(AiError::invalid_request(
                    "budget policy has active reservations",
                ));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_budget_policy(id).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state.lock().expect("admin plane").budgets.remove(id);
        self.commit_live(rollback).await?;
        Ok(())
    }

    /// Spend/reservation pressure for every policy at the current instant.
    pub fn budget_status(&self) -> Result<Vec<BudgetStatusView>, AiError> {
        let policies: Vec<BudgetPolicyRecord> = {
            let state = self.state.lock().expect("admin plane");
            state.budgets.values().cloned().collect()
        };
        let now = now_unix_ms();
        let mut rows = Vec::with_capacity(policies.len());
        for policy in policies {
            let status = match &self.budget {
                Some(ledger) => ledger.snapshot(&policy, now).map_err(map_ledger_err)?,
                None => compute_status(&policy, 0, 0, now),
            };
            rows.push(status);
        }
        rows.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.policy_id.cmp(&right.policy_id))
        });
        Ok(rows)
    }

    pub fn budget_alerts(&self, limit: usize) -> Result<Vec<BudgetAlertRecord>, AiError> {
        match &self.budget {
            Some(ledger) => ledger.alerts(limit).map_err(map_ledger_err),
            None => Ok(Vec::new()),
        }
    }
}
