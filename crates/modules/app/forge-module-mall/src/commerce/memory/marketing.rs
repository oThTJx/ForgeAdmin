use async_trait::async_trait;

use super::*;

#[async_trait]
impl MarketingStore for MemoryCommerceStore {
    async fn list_group_activities(&self) -> CommerceResult<Vec<GroupActivity>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<GroupActivity> = state.group_activities.values().cloned().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        Ok(rows)
    }
    async fn upsert_group_activity(
        &self,
        mut activity: GroupActivity,
    ) -> CommerceResult<GroupActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "group activity needs name and sku".into(),
            ));
        }
        if activity.group_price_cents <= 0
            || activity.required_members < 2
            || activity.limit_per_member <= 0
            || activity.duration_hours <= 0
        {
            return Err(CommerceError::Invalid("invalid group activity".into()));
        }
        if activity.ends_at_unix_ms != 0 && activity.ends_at_unix_ms <= activity.starts_at_unix_ms {
            return Err(CommerceError::Invalid(
                "invalid group activity window".into(),
            ));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid group activity status".into(),
            ));
        }
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if !state
            .products
            .values()
            .any(|product| product.skus.iter().any(|sku| sku.id == activity.sku_id))
        {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        if activity.id.is_empty() {
            activity.id = id("grp");
            activity.created_at_unix_ms = now;
        } else if let Some(existing) = state.group_activities.get(&activity.id) {
            activity.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            activity.created_at_unix_ms = now;
        }
        activity.updated_at_unix_ms = now;
        state
            .group_activities
            .insert(activity.id.clone(), activity.clone());
        Ok(activity)
    }
    async fn start_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let activity = state
            .group_activities
            .get(activity_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        let now = now_ms();
        if activity.status != "active"
            || (activity.starts_at_unix_ms > 0 && now < activity.starts_at_unix_ms)
            || (activity.ends_at_unix_ms > 0 && now > activity.ends_at_unix_ms)
        {
            return Err(CommerceError::Conflict(
                "group activity is not active".into(),
            ));
        }
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let joined = state
            .group_members
            .values()
            .filter(|row| row.member_id == member_id)
            .filter(|row| {
                state
                    .group_records
                    .get(&row.record_id)
                    .is_some_and(|record| record.activity_id == activity_id)
            })
            .count();
        if joined >= activity.limit_per_member as usize {
            return Err(CommerceError::Conflict("group member limit reached".into()));
        }
        let record_id = id("grec");
        let record = GroupRecord {
            id: record_id.clone(),
            activity_id: activity_id.to_string(),
            leader_member_id: member_id.to_string(),
            user_count: 1,
            required_members: activity.required_members,
            status: "in_progress".into(),
            expire_at_unix_ms: now + (activity.duration_hours as u64) * 3_600_000,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        state
            .group_records
            .insert(record_id.clone(), record.clone());
        state.group_members.insert(
            (record_id.clone(), member_id.to_string()),
            GroupMember {
                record_id: record_id.clone(),
                member_id: member_id.to_string(),
                order_id: None,
                joined_at_unix_ms: now,
            },
        );
        Ok(group_view(&state, &record))
    }
    async fn join_group(
        &self,
        tenant_id: &str,
        member_id: &str,
        record_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let mut record = state
            .group_records
            .get(record_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        let now = now_ms();
        if record.status == "in_progress" && now > record.expire_at_unix_ms {
            record.status = "failed".into();
            record.updated_at_unix_ms = now;
            state
                .group_records
                .insert(record_id.to_string(), record.clone());
        }
        if record.status != "in_progress" {
            return Err(CommerceError::Conflict("group is not joinable".into()));
        }
        let activity = state
            .group_activities
            .get(&record.activity_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        if state
            .group_members
            .contains_key(&(record_id.to_string(), member_id.to_string()))
        {
            return Err(CommerceError::Conflict("already joined this group".into()));
        }
        let joined = state
            .group_members
            .values()
            .filter(|row| row.member_id == member_id)
            .filter(|row| {
                state
                    .group_records
                    .get(&row.record_id)
                    .is_some_and(|rec| rec.activity_id == record.activity_id)
            })
            .count();
        if joined >= activity.limit_per_member as usize {
            return Err(CommerceError::Conflict("group member limit reached".into()));
        }
        state.group_members.insert(
            (record_id.to_string(), member_id.to_string()),
            GroupMember {
                record_id: record_id.to_string(),
                member_id: member_id.to_string(),
                order_id: None,
                joined_at_unix_ms: now,
            },
        );
        record.user_count += 1;
        if record.user_count >= record.required_members {
            record.status = "success".into();
        }
        record.updated_at_unix_ms = now;
        state
            .group_records
            .insert(record_id.to_string(), record.clone());
        Ok(group_view(&state, &record))
    }
    async fn group_record(&self, record_id: &str) -> CommerceResult<GroupRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let now = now_ms();
        if let Some(record) = state.group_records.get_mut(record_id) {
            if record.status == "in_progress" && now > record.expire_at_unix_ms {
                record.status = "failed".into();
                record.updated_at_unix_ms = now;
            }
        }
        let record = state
            .group_records
            .get(record_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        Ok(group_view(&state, &record))
    }
    async fn list_group_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<GroupRecordView>> {
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        for record in state.group_records.values_mut() {
            if record.status == "in_progress" && now > record.expire_at_unix_ms {
                record.status = "failed".into();
                record.updated_at_unix_ms = now;
            }
        }
        let mut rows: Vec<GroupRecord> = state
            .group_records
            .values()
            .filter(|record| {
                let activity = state.group_activities.get(&record.activity_id);
                let tenant_ok = match tenant_id {
                    Some(tenant) => activity
                        .map(|activity| {
                            activity.tenant_id.as_deref() == Some(tenant)
                                || activity.tenant_id.is_none()
                        })
                        .unwrap_or(false),
                    None => true,
                };
                let member_ok = match member_id {
                    Some(member) => state
                        .group_members
                        .contains_key(&(record.id.clone(), member.to_string())),
                    None => true,
                };
                tenant_ok && member_ok
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        Ok(rows
            .into_iter()
            .map(|record| group_view(&state, &record))
            .collect())
    }
    async fn claim_group_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<GroupRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let record = state
            .group_records
            .get(record_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        if record.status != "success" {
            return Err(CommerceError::Conflict("group is not successful".into()));
        }
        let member = state
            .group_members
            .get_mut(&(record_id.to_string(), member_id.to_string()))
            .ok_or(CommerceError::NotFound)?;
        if let Some(existing) = member.order_id.as_deref() {
            if existing == order_id {
                return Ok(group_view(&state, &record));
            }
            return Err(CommerceError::Conflict(
                "group member already ordered".into(),
            ));
        }
        member.order_id = Some(order_id.to_string());
        Ok(group_view(&state, &record))
    }
    async fn list_bargain_activities(&self) -> CommerceResult<Vec<BargainActivity>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<BargainActivity> = state.bargain_activities.values().cloned().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        Ok(rows)
    }
    async fn upsert_bargain_activity(
        &self,
        mut activity: BargainActivity,
    ) -> CommerceResult<BargainActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "bargain activity needs name and sku".into(),
            ));
        }
        if activity.first_price_cents < activity.floor_price_cents
            || activity.floor_price_cents < 0
            || activity.min_reduce_cents <= 0
            || activity.max_reduce_cents < activity.min_reduce_cents
            || activity.help_max_count <= 0
            || activity.duration_hours <= 0
        {
            return Err(CommerceError::Invalid("invalid bargain activity".into()));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid bargain activity status".into(),
            ));
        }
        if activity.ends_at_unix_ms != 0 && activity.ends_at_unix_ms <= activity.starts_at_unix_ms {
            return Err(CommerceError::Invalid(
                "invalid bargain activity window".into(),
            ));
        }
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if !state
            .products
            .values()
            .any(|product| product.skus.iter().any(|sku| sku.id == activity.sku_id))
        {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        if activity.id.is_empty() {
            activity.id = id("bgn");
            activity.created_at_unix_ms = now;
        } else if let Some(existing) = state.bargain_activities.get(&activity.id) {
            activity.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            activity.created_at_unix_ms = now;
        }
        activity.updated_at_unix_ms = now;
        state
            .bargain_activities
            .insert(activity.id.clone(), activity.clone());
        Ok(activity)
    }
    async fn start_bargain(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let activity = state
            .bargain_activities
            .get(activity_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        let now = now_ms();
        if activity.status != "active"
            || (activity.starts_at_unix_ms > 0 && now < activity.starts_at_unix_ms)
            || (activity.ends_at_unix_ms > 0 && now > activity.ends_at_unix_ms)
        {
            return Err(CommerceError::Conflict(
                "bargain activity is not active".into(),
            ));
        }
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        if state.bargain_records.values().any(|record| {
            record.activity_id == activity_id
                && record.member_id == member_id
                && matches!(record.status.as_str(), "in_progress" | "success")
        }) {
            return Err(CommerceError::Conflict(
                "member already has an active bargain".into(),
            ));
        }
        let record = BargainRecord {
            id: id("brec"),
            activity_id: activity_id.to_string(),
            member_id: member_id.to_string(),
            current_price_cents: activity.first_price_cents,
            help_count: 0,
            status: "in_progress".into(),
            expire_at_unix_ms: now + (activity.duration_hours as u64) * 3_600_000,
            order_id: None,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        state
            .bargain_records
            .insert(record.id.clone(), record.clone());
        Ok(bargain_view(&state, &record))
    }
    async fn help_bargain(
        &self,
        tenant_id: &str,
        helper_member_id: &str,
        record_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let mut record = state
            .bargain_records
            .get(record_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        let now = now_ms();
        if record.status == "in_progress" && now > record.expire_at_unix_ms {
            record.status = "failed".into();
            state
                .bargain_records
                .insert(record_id.to_string(), record.clone());
        }
        if record.status != "in_progress" {
            return Err(CommerceError::Conflict("bargain is not in progress".into()));
        }
        if record.member_id == helper_member_id {
            return Err(CommerceError::Conflict(
                "cannot help your own bargain".into(),
            ));
        }
        let activity = state
            .bargain_activities
            .get(&record.activity_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        if state
            .bargain_helps
            .values()
            .any(|help| help.record_id == record_id && help.helper_member_id == helper_member_id)
        {
            return Err(CommerceError::Conflict(
                "already helped this bargain".into(),
            ));
        }
        if record.help_count >= activity.help_max_count {
            return Err(CommerceError::Conflict("bargain help limit reached".into()));
        }
        let reduce = reduce_amount(record_id, helper_member_id, &activity)
            .min(record.current_price_cents - activity.floor_price_cents);
        if reduce <= 0 {
            return Err(CommerceError::Conflict(
                "bargain already at floor price".into(),
            ));
        }
        state.bargain_helps.insert(
            id("bhlp"),
            BargainHelp {
                record_id: record_id.to_string(),
                helper_member_id: helper_member_id.to_string(),
                reduce_cents: reduce,
                created_at_unix_ms: now,
            },
        );
        record.current_price_cents -= reduce;
        record.help_count += 1;
        if record.current_price_cents <= activity.floor_price_cents {
            record.current_price_cents = activity.floor_price_cents;
            record.status = "success".into();
        }
        record.updated_at_unix_ms = now;
        state
            .bargain_records
            .insert(record_id.to_string(), record.clone());
        Ok(bargain_view(&state, &record))
    }
    async fn bargain_record(&self, record_id: &str) -> CommerceResult<BargainRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let now = now_ms();
        if let Some(record) = state.bargain_records.get_mut(record_id) {
            if record.status == "in_progress" && now > record.expire_at_unix_ms {
                record.status = "failed".into();
                record.updated_at_unix_ms = now;
            }
        }
        let record = state
            .bargain_records
            .get(record_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        Ok(bargain_view(&state, &record))
    }
    async fn list_bargain_records(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
    ) -> CommerceResult<Vec<BargainRecordView>> {
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        for record in state.bargain_records.values_mut() {
            if record.status == "in_progress" && now > record.expire_at_unix_ms {
                record.status = "failed".into();
                record.updated_at_unix_ms = now;
            }
        }
        let mut rows: Vec<BargainRecord> = state
            .bargain_records
            .values()
            .filter(|record| {
                let activity = state.bargain_activities.get(&record.activity_id);
                let tenant_ok = match tenant_id {
                    Some(tenant) => activity
                        .map(|activity| {
                            activity.tenant_id.as_deref() == Some(tenant)
                                || activity.tenant_id.is_none()
                        })
                        .unwrap_or(false),
                    None => true,
                };
                let member_ok = member_id
                    .map(|member| record.member_id == member)
                    .unwrap_or(true);
                tenant_ok && member_ok
            })
            .cloned()
            .collect();
        rows.sort_by_key(|record| std::cmp::Reverse(record.created_at_unix_ms));
        Ok(rows
            .into_iter()
            .map(|record| bargain_view(&state, &record))
            .collect())
    }
    async fn claim_bargain_order(
        &self,
        record_id: &str,
        member_id: &str,
        order_id: &str,
    ) -> CommerceResult<BargainRecordView> {
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let mut record = state
            .bargain_records
            .get(record_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        if record.member_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if record.status != "success" {
            return Err(CommerceError::Conflict("bargain is not successful".into()));
        }
        if let Some(existing) = record.order_id.as_deref() {
            if existing == order_id {
                return Ok(bargain_view(&state, &record));
            }
            return Err(CommerceError::Conflict("bargain already ordered".into()));
        }
        record.order_id = Some(order_id.to_string());
        record.status = "ordered".into();
        record.updated_at_unix_ms = now_ms();
        state
            .bargain_records
            .insert(record_id.to_string(), record.clone());
        Ok(bargain_view(&state, &record))
    }
    async fn list_points_activities(&self) -> CommerceResult<Vec<PointsActivity>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<PointsActivity> = state.points_activities.values().cloned().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        Ok(rows)
    }
    async fn upsert_points_activity(
        &self,
        mut activity: PointsActivity,
    ) -> CommerceResult<PointsActivity> {
        activity.name = activity.name.trim().to_string();
        if activity.name.is_empty() || activity.sku_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "points activity needs name and sku".into(),
            ));
        }
        if activity.points_cost <= 0
            || activity.stock < 0
            || activity.total_stock <= 0
            || activity.stock > activity.total_stock
            || activity.per_member_limit <= 0
        {
            return Err(CommerceError::Invalid("invalid points activity".into()));
        }
        if !matches!(activity.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid(
                "invalid points activity status".into(),
            ));
        }
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if !state
            .products
            .values()
            .any(|product| product.skus.iter().any(|sku| sku.id == activity.sku_id))
        {
            return Err(CommerceError::Invalid("unknown sku".into()));
        }
        if activity.id.is_empty() {
            activity.id = id("pts");
            activity.created_at_unix_ms = now;
        } else if let Some(existing) = state.points_activities.get(&activity.id) {
            activity.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            activity.created_at_unix_ms = now;
        }
        activity.updated_at_unix_ms = now;
        state
            .points_activities
            .insert(activity.id.clone(), activity.clone());
        Ok(activity)
    }
    async fn redeem_points(
        &self,
        tenant_id: &str,
        member_id: &str,
        activity_id: &str,
        checkout_no: &str,
        address: Value,
        remark: Option<String>,
    ) -> CommerceResult<OrderView> {
        if checkout_no.trim().is_empty() {
            return Err(CommerceError::Invalid("checkout_no required".into()));
        }
        let activity = {
            let state_handle = self.scope_state();
            let state = state_handle.lock().expect("commerce");
            state
                .points_activities
                .get(activity_id)
                .cloned()
                .ok_or(CommerceError::NotFound)?
        };
        if activity
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        let order = self
            .place_order(
                CheckoutRequest {
                    checkout_no: checkout_no.to_string(),
                    buyer_id: member_id.to_string(),
                    items: vec![CheckoutLine {
                        sku_id: activity.sku_id.clone(),
                        quantity: 1,
                    }],
                    address,
                    remark,
                    tenant_id: Some(tenant_id.to_string()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: Some(CheckoutPromotion {
                        kind: "points".into(),
                        source_id: activity_id.to_string(),
                        sku_id: activity.sku_id.clone(),
                        unit_price_cents: 0,
                        free_shipping: true,
                    }),
                },
                None,
            )
            .await?
            .into_iter()
            .next()
            .ok_or(CommerceError::NotFound)?;
        if !promotion_order_matches(&order, &activity.sku_id, 0) || order.order.payable_cents != 0 {
            return Err(CommerceError::Conflict(
                "checkout_no already belongs to another order".into(),
            ));
        }
        if !matches!(order.order.status.as_str(), "pending_payment" | "paid") {
            return Err(CommerceError::Conflict(
                "points order is not payable".into(),
            ));
        }
        let outcome = {
            let state_handle = self.scope_state();
            let mut state = state_handle.lock().expect("commerce");
            if let Some(existing) = state
                .points_redeems
                .values()
                .find(|row| row.order_id == order.order.id)
            {
                if existing.activity_id != activity_id {
                    return Err(CommerceError::Conflict(
                        "order belongs to another points activity".into(),
                    ));
                }
                Ok(true)
            } else {
                match redeem_points_in_state(
                    &mut state,
                    tenant_id,
                    member_id,
                    activity_id,
                    &order.order.id,
                ) {
                    Ok(()) => Ok(false),
                    Err(error) => Err(error),
                }
            }
        };
        match outcome {
            Ok(true) => return Ok(order),
            Ok(false) => {}
            Err(error) => {
                let _ = self
                    .cancel_order(&order.order.id, "system:points", Some("points unavailable"))
                    .await;
                return Err(error);
            }
        }
        let paid = self
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "points".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: order.order.payable_cents,
                actor: Some(member_id.to_string()),
            })
            .await;
        match paid {
            Ok(paid) => Ok(paid),
            Err(error) => {
                {
                    let state_handle = self.scope_state();
                    let mut state = state_handle.lock().expect("commerce");
                    if let Some(activity_now) = state.points_activities.get_mut(activity_id) {
                        activity_now.stock += 1;
                    }
                    if let Some(account) = state
                        .member_accounts
                        .get_mut(&(tenant_id.to_string(), member_id.to_string()))
                    {
                        account.points += activity.points_cost;
                        account.version += 1;
                    }
                    let redeem_id = state
                        .points_redeems
                        .values()
                        .find(|row| row.order_id == order.order.id)
                        .map(|row| row.id.clone());
                    if let Some(redeem_id) = redeem_id {
                        state.points_redeems.remove(&redeem_id);
                    }
                }
                let _ = self
                    .cancel_order(
                        &order.order.id,
                        "system:points",
                        Some("points payment failed"),
                    )
                    .await;
                Err(error)
            }
        }
    }
    async fn list_flash_sales(&self) -> CommerceResult<Vec<FlashSale>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<FlashSale> = state.flash_sales.values().cloned().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        Ok(rows)
    }
    async fn upsert_flash_sale(
        &self,
        mut sale: FlashSale,
        items: Vec<FlashSaleItem>,
    ) -> CommerceResult<FlashSale> {
        sale.name = sale.name.trim().to_string();
        if sale.name.is_empty() {
            return Err(CommerceError::Invalid("flash sale name required".into()));
        }
        if !matches!(sale.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid flash sale status".into()));
        }
        if sale.ends_at_unix_ms != 0 && sale.ends_at_unix_ms <= sale.starts_at_unix_ms {
            return Err(CommerceError::Invalid("invalid flash sale window".into()));
        }
        if items.is_empty() {
            return Err(CommerceError::Invalid("flash sale needs items".into()));
        }
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if sale.id.is_empty() {
            sale.id = id("flash");
            sale.created_at_unix_ms = now;
        } else if let Some(existing) = state.flash_sales.get(&sale.id) {
            sale.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            sale.created_at_unix_ms = now;
        }
        sale.updated_at_unix_ms = now;
        let existing_sales = state.flash_sales.get(&sale.id).cloned();
        let mut seen = std::collections::BTreeSet::new();
        let mut rows = Vec::with_capacity(items.len());
        for mut item in items {
            if !seen.insert(item.sku_id.clone()) {
                return Err(CommerceError::Conflict(
                    "duplicate sku in flash sale".into(),
                ));
            }
            if !state
                .products
                .values()
                .any(|product| product.skus.iter().any(|sku| sku.id == item.sku_id))
            {
                return Err(CommerceError::Invalid("unknown sku".into()));
            }
            if item.price_cents < 0 || item.quota < 0 || item.limit_per_member <= 0 {
                return Err(CommerceError::Invalid("invalid flash item".into()));
            }
            let sold = existing_sales
                .as_ref()
                .and_then(|old| {
                    old.items
                        .iter()
                        .find(|old_item| old_item.sku_id == item.sku_id)
                        .map(|old_item| old_item.sold)
                })
                .unwrap_or(0);
            if sold > item.quota {
                return Err(CommerceError::Conflict(
                    "flash quota is below sold quantity".into(),
                ));
            }
            item.id = if item.id.is_empty() {
                id("fli")
            } else {
                item.id
            };
            item.sale_id = sale.id.clone();
            item.sold = sold;
            rows.push(item);
        }
        sale.items = rows;
        state.flash_sales.insert(sale.id.clone(), sale.clone());
        Ok(sale)
    }
    async fn list_full_reductions(&self) -> CommerceResult<Vec<FullReduction>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<FullReduction> = state.full_reductions.values().cloned().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.created_at_unix_ms));
        Ok(rows)
    }
    async fn upsert_full_reduction(
        &self,
        mut reduction: FullReduction,
    ) -> CommerceResult<FullReduction> {
        reduction.name = reduction.name.trim().to_string();
        if reduction.name.is_empty() {
            return Err(CommerceError::Invalid("reduction name required".into()));
        }
        if reduction.threshold_cents <= 0 || reduction.discount_cents <= 0 {
            return Err(CommerceError::Invalid(
                "reduction amounts must be > 0".into(),
            ));
        }
        if !matches!(reduction.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid reduction status".into()));
        }
        if reduction.ends_at_unix_ms != 0
            && reduction.ends_at_unix_ms <= reduction.starts_at_unix_ms
        {
            return Err(CommerceError::Invalid("invalid reduction window".into()));
        }
        reduction.currency = validate_currency(&reduction.currency)?;
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if state.full_reductions.values().any(|other| {
            other.id != reduction.id
                && other.name == reduction.name
                && other.tenant_id == reduction.tenant_id
        }) {
            return Err(CommerceError::Conflict(
                "reduction name already exists".into(),
            ));
        }
        if reduction.id.is_empty() {
            reduction.id = id("full");
            reduction.created_at_unix_ms = now;
        } else if let Some(existing) = state.full_reductions.get(&reduction.id) {
            reduction.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            reduction.created_at_unix_ms = now;
        }
        reduction.updated_at_unix_ms = now;
        state
            .full_reductions
            .insert(reduction.id.clone(), reduction.clone());
        Ok(reduction)
    }
    async fn list_coupons(
        &self,
        tenant_id: Option<&str>,
        include_global: bool,
    ) -> CommerceResult<Vec<Coupon>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<Coupon> = state
            .coupons
            .values()
            .filter(|coupon| {
                tenant_id
                    .map(|tenant| {
                        coupon.tenant_id.as_deref() == Some(tenant)
                            || (include_global && coupon.tenant_id.is_none())
                    })
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix_ms));
        Ok(rows)
    }
    async fn upsert_coupon(&self, mut coupon: Coupon) -> CommerceResult<Coupon> {
        coupon.code = coupon.code.trim().to_ascii_uppercase();
        coupon.name = coupon.name.trim().to_string();
        if coupon.code.is_empty() || coupon.name.is_empty() {
            return Err(CommerceError::Invalid(
                "coupon code and name required".into(),
            ));
        }
        if !matches!(coupon.kind.as_str(), "fixed" | "percent") || coupon.value <= 0 {
            return Err(CommerceError::Invalid(
                "invalid coupon kind or value".into(),
            ));
        }
        if coupon.kind == "percent" && coupon.value > 10_000 {
            return Err(CommerceError::Invalid(
                "percent coupon cannot exceed 100%".into(),
            ));
        }
        if !matches!(coupon.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid coupon status".into()));
        }
        coupon.currency = validate_currency(&coupon.currency)?;
        if coupon.ends_at_unix_ms <= coupon.starts_at_unix_ms {
            return Err(CommerceError::Invalid("coupon window is invalid".into()));
        }
        if coupon.total_quota < 0 || coupon.per_member_limit <= 0 {
            return Err(CommerceError::Invalid("coupon quota is invalid".into()));
        }
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        if state.coupons.values().any(|other| {
            other.id != coupon.id
                && other.code == coupon.code
                && other.tenant_id == coupon.tenant_id
        }) {
            return Err(CommerceError::Conflict("coupon code already exists".into()));
        }
        if coupon.id.is_empty() {
            coupon.id = id("cpn");
            coupon.created_at_unix_ms = now;
            coupon.used_count = 0;
        } else if let Some(existing) = state.coupons.get(&coupon.id) {
            coupon.created_at_unix_ms = existing.created_at_unix_ms;
            coupon.used_count = existing.used_count;
        } else {
            coupon.created_at_unix_ms = now;
        }
        coupon.updated_at_unix_ms = now;
        state.coupons.insert(coupon.id.clone(), coupon.clone());
        Ok(coupon)
    }
    async fn claim_coupon(
        &self,
        tenant_id: &str,
        member_id: &str,
        code: &str,
    ) -> CommerceResult<CouponClaimView> {
        let code = code.trim().to_ascii_uppercase();
        let now = now_ms();
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
        let coupon = state
            .coupons
            .values()
            .find(|coupon| {
                coupon.code == code
                    && (coupon.tenant_id.as_deref() == Some(tenant_id)
                        || coupon.tenant_id.is_none())
            })
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        coupon_discount(&coupon, coupon.min_spend_cents)?;
        if coupon.total_quota > 0 && coupon.used_count >= coupon.total_quota {
            return Err(CommerceError::Conflict("coupon quota exhausted".into()));
        }
        let claimed = state
            .claims
            .values()
            .filter(|claim| {
                claim.coupon_id == coupon.id
                    && claim.tenant_id == tenant_id
                    && claim.member_id == member_id
            })
            .count();
        if claimed >= coupon.per_member_limit as usize {
            return Err(CommerceError::Conflict("coupon claim limit reached".into()));
        }
        if let Some(coupon) = state.coupons.get_mut(&coupon.id) {
            coupon.used_count += 1;
        }
        let claim = CouponClaim {
            id: id("cc"),
            coupon_id: coupon.id.clone(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            status: "unused".into(),
            order_id: None,
            claimed_at_unix_ms: now,
            used_at_unix_ms: None,
        };
        state.claims.insert(claim.id.clone(), claim.clone());
        Ok(claim_view(&coupon, &claim))
    }
    async fn list_member_coupons(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<CouponClaimView>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        let mut rows: Vec<CouponClaimView> = state
            .claims
            .values()
            .filter(|claim| claim.tenant_id == tenant_id && claim.member_id == member_id)
            .filter_map(|claim| {
                state
                    .coupons
                    .get(&claim.coupon_id)
                    .map(|coupon| claim_view(coupon, claim))
            })
            .collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.claim.claimed_at_unix_ms));
        Ok(rows)
    }
}
