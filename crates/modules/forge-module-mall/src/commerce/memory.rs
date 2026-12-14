//! In-memory commerce store (unit tests / examples).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use uuid::Uuid;

use super::*;

#[derive(Clone)]
struct CartRow {
    id: String,
    tenant_id: String,
    buyer_id: String,
    sku_id: String,
    quantity: i32,
    selected: bool,
    updated_at_unix_ms: u64,
}

#[derive(Default)]
struct State {
    merchants: BTreeMap<String, Merchant>,
    categories: BTreeMap<String, Category>,
    flash_sales: BTreeMap<String, FlashSale>,
    group_activities: BTreeMap<String, GroupActivity>,
    group_records: BTreeMap<String, GroupRecord>,
    group_members: BTreeMap<(String, String), GroupMember>,
    bargain_activities: BTreeMap<String, BargainActivity>,
    bargain_records: BTreeMap<String, BargainRecord>,
    bargain_helps: BTreeMap<String, BargainHelp>,
    points_activities: BTreeMap<String, PointsActivity>,
    points_redeems: BTreeMap<String, PointsRedeem>,
    full_reductions: BTreeMap<String, FullReduction>,
    member_levels: BTreeMap<String, MemberLevel>,
    member_accounts: BTreeMap<(String, String), MemberAccount>,
    member_ledger: Vec<MemberLedgerEntry>,
    signins: BTreeMap<(String, String, String), i64>,
    brands: BTreeMap<String, Brand>,
    freight_templates: BTreeMap<String, FreightTemplate>,
    products: BTreeMap<String, ProductView>,
    inventory: Vec<InventoryLedger>,
    orders: BTreeMap<String, OrderView>,
    refunds: BTreeMap<String, Refund>,
    ledger: Vec<MerchantLedgerEntry>,
    settlements: Vec<Settlement>,
    cart: BTreeMap<(String, String, String), CartRow>,
    coupons: BTreeMap<String, Coupon>,
    claims: BTreeMap<String, CouponClaim>,
    reviews: BTreeMap<String, Review>,
    invoices: BTreeMap<String, InvoiceRequest>,
    shipment_events: BTreeMap<String, ShipmentEvent>,
    returns: BTreeMap<String, ReturnRequest>,
}

#[derive(Clone, Default)]
pub struct MemoryCommerceStore {
    state: Arc<Mutex<State>>,
}

impl MemoryCommerceStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<dyn CommerceStore> {
        Arc::new(Self::new())
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

fn resolve_level(
    levels: &BTreeMap<String, MemberLevel>,
    tenant_id: &str,
    growth: i64,
) -> Option<MemberLevel> {
    levels
        .values()
        .filter(|level| {
            level.status == "active"
                && level.min_growth <= growth
                && (level.tenant_id.as_deref() == Some(tenant_id) || level.tenant_id.is_none())
        })
        .max_by_key(|level| level.min_growth)
        .cloned()
}

fn day_key(now_ms: u64) -> String {
    let date = time::OffsetDateTime::from_unix_timestamp((now_ms / 1000) as i64)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn group_view(state: &State, record: &GroupRecord) -> GroupRecordView {
    let activity = state
        .group_activities
        .get(&record.activity_id)
        .cloned()
        .unwrap_or_else(|| GroupActivity {
            id: record.activity_id.clone(),
            name: String::new(),
            sku_id: String::new(),
            group_price_cents: 0,
            required_members: record.required_members,
            limit_per_member: 0,
            duration_hours: 0,
            starts_at_unix_ms: 0,
            ends_at_unix_ms: 0,
            status: "disabled".into(),
            tenant_id: None,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        });
    let mut members: Vec<GroupMember> = state
        .group_members
        .values()
        .filter(|member| member.record_id == record.id)
        .cloned()
        .collect();
    members.sort_by_key(|member| member.joined_at_unix_ms);
    GroupRecordView {
        record: record.clone(),
        activity,
        members,
    }
}

fn bargain_view(state: &State, record: &BargainRecord) -> BargainRecordView {
    let activity = state
        .bargain_activities
        .get(&record.activity_id)
        .cloned()
        .unwrap_or_else(|| BargainActivity {
            id: record.activity_id.clone(),
            name: String::new(),
            sku_id: String::new(),
            first_price_cents: 0,
            floor_price_cents: 0,
            min_reduce_cents: 0,
            max_reduce_cents: 0,
            help_max_count: 0,
            duration_hours: 0,
            starts_at_unix_ms: 0,
            ends_at_unix_ms: 0,
            status: "disabled".into(),
            tenant_id: None,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        });
    let mut helps: Vec<BargainHelp> = state
        .bargain_helps
        .values()
        .filter(|help| help.record_id == record.id)
        .cloned()
        .collect();
    helps.sort_by_key(|help| help.created_at_unix_ms);
    BargainRecordView {
        record: record.clone(),
        activity,
        helps,
    }
}

fn reduce_amount(record_id: &str, helper_id: &str, activity: &BargainActivity) -> i64 {
    let range = activity.max_reduce_cents - activity.min_reduce_cents + 1;
    if range <= 1 {
        return activity.min_reduce_cents;
    }
    let mut hash: u64 = 1469598103934665603;
    for byte in record_id.bytes().chain(helper_id.bytes()) {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    activity.min_reduce_cents + (hash % range as u64) as i64
}

fn redeem_points_in_state(
    state: &mut State,
    tenant_id: &str,
    member_id: &str,
    activity_id: &str,
    order_id: &str,
) -> CommerceResult<()> {
    let activity = state
        .points_activities
        .get_mut(activity_id)
        .ok_or(CommerceError::NotFound)?;
    if activity.status != "active" || activity.stock <= 0 {
        return Err(CommerceError::Conflict(
            "points activity is not available".into(),
        ));
    }
    let redeemed = state
        .points_redeems
        .values()
        .filter(|row| {
            row.tenant_id == tenant_id
                && row.member_id == member_id
                && row.activity_id == activity_id
        })
        .count();
    if redeemed >= activity.per_member_limit as usize {
        return Err(CommerceError::Conflict(
            "points activity member limit reached".into(),
        ));
    }
    let account = state
        .member_accounts
        .get_mut(&(tenant_id.to_string(), member_id.to_string()))
        .ok_or_else(|| CommerceError::Conflict("insufficient points".into()))?;
    if account.points < activity.points_cost {
        return Err(CommerceError::Conflict("insufficient points".into()));
    }
    account.points -= activity.points_cost;
    account.version += 1;
    account.updated_at_unix_ms = now_ms();
    activity.stock -= 1;
    let points_cost = activity.points_cost;
    let activity_name = activity.name.clone();
    state.member_ledger.push(MemberLedgerEntry {
        id: id("mlg"),
        tenant_id: tenant_id.to_string(),
        member_id: member_id.to_string(),
        kind: "points_redeem".into(),
        growth_delta: 0,
        points_delta: -points_cost,
        order_id: Some(order_id.to_string()),
        note: Some(activity_name),
        created_at_unix_ms: now_ms(),
    });
    let redeem = PointsRedeem {
        id: id("prd"),
        activity_id: activity_id.to_string(),
        tenant_id: tenant_id.to_string(),
        member_id: member_id.to_string(),
        order_id: order_id.to_string(),
        points: points_cost,
        created_at_unix_ms: now_ms(),
    };
    state.points_redeems.insert(redeem.id.clone(), redeem);
    Ok(())
}

fn coupon_discount(coupon: &Coupon, subtotal: Money) -> CommerceResult<Money> {
    coupon.discount(subtotal, now_ms())
}

fn claim_view(coupon: &Coupon, claim: &CouponClaim) -> CouponClaimView {
    CouponClaimView {
        claim: claim.clone(),
        coupon: coupon.clone(),
    }
}

fn cart_view(state: &State, row: &CartRow) -> Option<CartItemView> {
    let (product, sku) = state.products.values().find_map(|view| {
        view.skus
            .iter()
            .find(|sku| sku.id == row.sku_id)
            .map(|sku| (view.product.clone(), sku.clone()))
    })?;
    let merchant_active = state
        .merchants
        .get(&product.merchant_id)
        .is_some_and(|merchant| merchant.status == "active");
    Some(CartItemView {
        id: row.id.clone(),
        sku_id: sku.id.clone(),
        product_id: product.id,
        product_title: product.title,
        sku_code: sku.code,
        spec: sku.spec,
        price_cents: sku.price_cents,
        stock: sku.stock,
        quantity: row.quantity,
        selected: row.selected,
        available: merchant_active
            && product.status == "on_sale"
            && !product.deleted
            && sku.status == "active"
            && sku.stock >= row.quantity as i64,
    })
}

fn order_view(state: &State, id: &str) -> CommerceResult<OrderView> {
    state.orders.get(id).cloned().ok_or(CommerceError::NotFound)
}

fn add_event(
    order: &mut OrderView,
    event: &str,
    from: Option<&str>,
    to: Option<&str>,
    actor: Option<&str>,
    note: Option<&str>,
) {
    order.events.push(OrderEvent {
        id: id("evt"),
        order_id: order.order.id.clone(),
        event: event.into(),
        from_status: from.map(str::to_string),
        to_status: to.map(str::to_string),
        actor: actor.map(str::to_string),
        note: note.map(str::to_string),
        created_at_unix_ms: now_ms(),
    });
}

fn ledger_credit(
    state: &mut State,
    merchant_id: &str,
    tenant_id: Option<&str>,
    order_id: &str,
    kind: &str,
    amount: Money,
) {
    state.ledger.push(MerchantLedgerEntry {
        id: id("led"),
        merchant_id: merchant_id.into(),
        tenant_id: tenant_id.map(str::to_string),
        order_id: Some(order_id.into()),
        kind: kind.into(),
        amount_cents: amount,
        settled: false,
        settlement_id: None,
        created_at_unix_ms: now_ms(),
    });
}

#[async_trait]
impl CommerceStore for MemoryCommerceStore {
    async fn ensure_defaults(&self) -> CommerceResult<()> {
        let mut state = self.state.lock().expect("commerce");
        if !state.merchants.contains_key("default") {
            let now = now_ms();
            state.merchants.insert(
                "default".into(),
                Merchant {
                    id: "default".into(),
                    name: "Default merchant".into(),
                    status: "active".into(),
                    contact_name: None,
                    contact_phone: None,
                    commission_bps: 0,
                    currency: default_currency(),
                    tenant_id: None,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
            );
        }
        if !state.categories.contains_key("default") {
            let now = now_ms();
            state.categories.insert(
                "default".into(),
                Category {
                    id: "default".into(),
                    parent_id: None,
                    name: "Default".into(),
                    sort: 0,
                    status: "active".into(),
                    tenant_id: None,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
            );
        }
        Ok(())
    }

    async fn list_merchants(&self) -> CommerceResult<Vec<Merchant>> {
        let state = self.state.lock().expect("commerce");
        let mut out: Vec<Merchant> = state.merchants.values().cloned().collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }

    async fn get_merchant(&self, merchant_id: &str) -> CommerceResult<Option<Merchant>> {
        Ok(self
            .state
            .lock()
            .expect("commerce")
            .merchants
            .get(merchant_id)
            .cloned())
    }

    async fn upsert_merchant(&self, mut merchant: Merchant) -> CommerceResult<Merchant> {
        if merchant.id.trim().is_empty() {
            merchant.id = id("mch");
        }
        if merchant.name.trim().is_empty() {
            return Err(CommerceError::Invalid("merchant name required".into()));
        }
        if !(0..=10_000).contains(&merchant.commission_bps) {
            return Err(CommerceError::Invalid(
                "commission_bps must be 0..=10000".into(),
            ));
        }
        if !matches!(merchant.status.as_str(), "active" | "suspended" | "closed") {
            return Err(CommerceError::Invalid("invalid merchant status".into()));
        }
        merchant.currency = validate_currency(&merchant.currency)?;
        merchant.name = merchant.name.trim().to_string();
        let now = now_ms();
        let mut state = self.state.lock().expect("commerce");
        if let Some(existing) = state.merchants.get(&merchant.id) {
            if existing.currency != merchant.currency
                && state
                    .products
                    .values()
                    .any(|product| product.product.merchant_id == merchant.id)
            {
                return Err(CommerceError::Conflict(
                    "merchant currency is locked by existing products".into(),
                ));
            }
        }
        merchant.created_at_unix_ms = state
            .merchants
            .get(&merchant.id)
            .map(|m| m.created_at_unix_ms)
            .unwrap_or(now);
        merchant.updated_at_unix_ms = now;
        state
            .merchants
            .insert(merchant.id.clone(), merchant.clone());
        Ok(merchant)
    }

    async fn list_categories(&self) -> CommerceResult<Vec<Category>> {
        let state = self.state.lock().expect("commerce");
        let mut out: Vec<Category> = state.categories.values().cloned().collect();
        out.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.name.cmp(&b.name)));
        Ok(out)
    }

    async fn upsert_category(&self, mut category: Category) -> CommerceResult<Category> {
        if category.id.trim().is_empty() {
            category.id = id("cat");
        }
        if category.name.trim().is_empty() {
            return Err(CommerceError::Invalid("category name required".into()));
        }
        if !matches!(category.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid category status".into()));
        }
        category.name = category.name.trim().to_string();
        let now = now_ms();
        let mut state = self.state.lock().expect("commerce");
        category.created_at_unix_ms = state
            .categories
            .get(&category.id)
            .map(|c| c.created_at_unix_ms)
            .unwrap_or(now);
        category.updated_at_unix_ms = now;
        state
            .categories
            .insert(category.id.clone(), category.clone());
        Ok(category)
    }

    async fn list_group_activities(&self) -> CommerceResult<Vec<GroupActivity>> {
        let state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
            let state = self.state.lock().expect("commerce");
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
            let mut state = self.state.lock().expect("commerce");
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
                    let mut state = self.state.lock().expect("commerce");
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
        let state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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

    async fn list_member_levels(&self) -> CommerceResult<Vec<MemberLevel>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<MemberLevel> = state.member_levels.values().cloned().collect();
        rows.sort_by(|a, b| {
            a.min_growth
                .cmp(&b.min_growth)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(rows)
    }

    async fn upsert_member_level(&self, mut level: MemberLevel) -> CommerceResult<MemberLevel> {
        level.name = level.name.trim().to_string();
        if level.name.is_empty() {
            return Err(CommerceError::Invalid("level name required".into()));
        }
        if !(0..=10_000).contains(&level.discount_bps) {
            return Err(CommerceError::Invalid(
                "discount_bps must be 0..=10000".into(),
            ));
        }
        if !matches!(level.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid level status".into()));
        }
        let now = now_ms();
        let mut state = self.state.lock().expect("commerce");
        if state.member_levels.values().any(|other| {
            other.id != level.id && other.name == level.name && other.tenant_id == level.tenant_id
        }) {
            return Err(CommerceError::Conflict("level name already exists".into()));
        }
        if level.id.is_empty() {
            level.id = id("lvl");
            level.created_at_unix_ms = now;
        } else if let Some(existing) = state.member_levels.get(&level.id) {
            level.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            level.created_at_unix_ms = now;
        }
        level.updated_at_unix_ms = now;
        state.member_levels.insert(level.id.clone(), level.clone());
        Ok(level)
    }

    async fn member_account(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<MemberAccountView> {
        let mut state = self.state.lock().expect("commerce");
        let key = (tenant_id.to_string(), member_id.to_string());
        let growth = state
            .member_accounts
            .entry(key.clone())
            .or_insert_with(|| MemberAccount {
                tenant_id: tenant_id.to_string(),
                member_id: member_id.to_string(),
                level_id: None,
                growth: 0,
                points: 0,
                version: 1,
                updated_at_unix_ms: now_ms(),
            })
            .growth;
        let level = resolve_level(&state.member_levels, tenant_id, growth);
        if let Some(account) = state.member_accounts.get_mut(&key) {
            account.level_id = level.as_ref().map(|level| level.id.clone());
        }
        let account = state
            .member_accounts
            .get(&key)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        Ok(MemberAccountView { account, level })
    }

    async fn list_member_accounts(
        &self,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MemberAccountView>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<MemberAccountView> = state
            .member_accounts
            .values()
            .filter(|account| {
                tenant_id
                    .map(|tenant| account.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .map(|account| MemberAccountView {
                account: account.clone(),
                level: resolve_level(&state.member_levels, &account.tenant_id, account.growth),
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.account.updated_at_unix_ms));
        Ok(rows)
    }

    async fn member_ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> CommerceResult<Vec<MemberLedgerEntry>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<MemberLedgerEntry> = state
            .member_ledger
            .iter()
            .filter(|entry| entry.tenant_id == tenant_id && entry.member_id == member_id)
            .cloned()
            .collect();
        rows.sort_by_key(|entry| std::cmp::Reverse(entry.created_at_unix_ms));
        Ok(rows)
    }

    async fn sign_in(&self, tenant_id: &str, member_id: &str) -> CommerceResult<SigninResult> {
        let now = now_ms();
        let today = day_key(now);
        let mut state = self.state.lock().expect("commerce");
        let key = (tenant_id.to_string(), member_id.to_string(), today);
        if state.signins.contains_key(&key) {
            return Err(CommerceError::Conflict("already signed in today".into()));
        }
        let mut streak = 1i64;
        for offset in 1..=30 {
            let day = day_key(now.saturating_sub(offset * 86_400_000));
            if state
                .signins
                .contains_key(&(tenant_id.to_string(), member_id.to_string(), day))
            {
                streak += 1;
            } else {
                break;
            }
        }
        let points = 5 + streak.min(7);
        state.signins.insert(key, points);
        state.member_ledger.push(MemberLedgerEntry {
            id: id("mlg"),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            kind: "signin".into(),
            growth_delta: 0,
            points_delta: points,
            order_id: None,
            note: Some(format!("streak {streak}")),
            created_at_unix_ms: now,
        });
        let key = (tenant_id.to_string(), member_id.to_string());
        let growth = {
            let account =
                state
                    .member_accounts
                    .entry(key.clone())
                    .or_insert_with(|| MemberAccount {
                        tenant_id: tenant_id.to_string(),
                        member_id: member_id.to_string(),
                        level_id: None,
                        growth: 0,
                        points: 0,
                        version: 1,
                        updated_at_unix_ms: now,
                    });
            account.points += points;
            account.version += 1;
            account.updated_at_unix_ms = now;
            account.growth
        };
        let level = resolve_level(&state.member_levels, tenant_id, growth);
        if let Some(account) = state.member_accounts.get_mut(&key) {
            account.level_id = level.as_ref().map(|level| level.id.clone());
        }
        let account = state
            .member_accounts
            .get(&key)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        Ok(SigninResult {
            points_awarded: points,
            streak,
            account: MemberAccountView { account, level },
        })
    }

    async fn list_brands(&self) -> CommerceResult<Vec<Brand>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<Brand> = state.brands.values().cloned().collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.name.cmp(&b.name)));
        Ok(rows)
    }

    async fn upsert_brand(&self, mut brand: Brand) -> CommerceResult<Brand> {
        brand.name = brand.name.trim().to_string();
        if brand.name.is_empty() {
            return Err(CommerceError::Invalid("brand name required".into()));
        }
        if !matches!(brand.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid brand status".into()));
        }
        let now = now_ms();
        let mut state = self.state.lock().expect("commerce");
        if state.brands.values().any(|other| {
            other.id != brand.id && other.name == brand.name && other.tenant_id == brand.tenant_id
        }) {
            return Err(CommerceError::Conflict("brand name already exists".into()));
        }
        if brand.id.is_empty() {
            brand.id = id("brd");
            brand.created_at_unix_ms = now;
        } else if let Some(existing) = state.brands.get(&brand.id) {
            brand.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            brand.created_at_unix_ms = now;
        }
        brand.updated_at_unix_ms = now;
        state.brands.insert(brand.id.clone(), brand.clone());
        Ok(brand)
    }

    async fn list_freight_templates(&self) -> CommerceResult<Vec<FreightTemplate>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<FreightTemplate> = state.freight_templates.values().cloned().collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows)
    }

    async fn upsert_freight_template(
        &self,
        mut template: FreightTemplate,
    ) -> CommerceResult<FreightTemplate> {
        template.name = template.name.trim().to_string();
        if template.name.is_empty() {
            return Err(CommerceError::Invalid(
                "freight template name required".into(),
            ));
        }
        if template.base_cents < 0 || template.free_over_cents < 0 {
            return Err(CommerceError::Invalid(
                "freight amounts must be >= 0".into(),
            ));
        }
        if !matches!(template.status.as_str(), "active" | "disabled") {
            return Err(CommerceError::Invalid("invalid freight status".into()));
        }
        let now = now_ms();
        let mut state = self.state.lock().expect("commerce");
        if state.freight_templates.values().any(|other| {
            other.id != template.id
                && other.name == template.name
                && other.tenant_id == template.tenant_id
        }) {
            return Err(CommerceError::Conflict(
                "freight template name already exists".into(),
            ));
        }
        if template.id.is_empty() {
            template.id = id("frt");
            template.created_at_unix_ms = now;
        } else if let Some(existing) = state.freight_templates.get(&template.id) {
            template.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            template.created_at_unix_ms = now;
        }
        template.updated_at_unix_ms = now;
        state
            .freight_templates
            .insert(template.id.clone(), template.clone());
        Ok(template)
    }

    async fn list_products(&self, filter: ProductFilter) -> CommerceResult<Vec<ProductView>> {
        let state = self.state.lock().expect("commerce");
        let needle = filter.query.as_ref().map(|q| q.to_lowercase());
        let mut out: Vec<ProductView> = state
            .products
            .values()
            .filter(|p| !p.product.deleted)
            .filter(|p| {
                filter
                    .merchant_id
                    .as_deref()
                    .map(|m| p.product.merchant_id == m)
                    .unwrap_or(true)
            })
            .filter(|p| {
                filter
                    .category_id
                    .as_deref()
                    .map(|c| p.product.category_id.as_deref() == Some(c))
                    .unwrap_or(true)
            })
            .filter(|p| {
                filter
                    .status
                    .as_deref()
                    .map(|s| p.product.status == s)
                    .unwrap_or(true)
            })
            .filter(|p| !filter.on_sale_only || p.product.status == "on_sale")
            .filter(|p| {
                !filter.on_sale_only
                    || state
                        .merchants
                        .get(&p.product.merchant_id)
                        .is_some_and(|m| m.status == "active")
            })
            .filter(|p| {
                filter
                    .tenant_id
                    .as_deref()
                    .map(|t| {
                        p.product.tenant_id.as_deref() == Some(t)
                            || (filter.include_global && p.product.tenant_id.is_none())
                    })
                    .unwrap_or(true)
            })
            .filter(|p| {
                needle
                    .as_ref()
                    .map(|q| {
                        p.product.title.to_lowercase().contains(q)
                            || p.product
                                .subtitle
                                .as_deref()
                                .is_some_and(|value| value.to_lowercase().contains(q))
                            || p.product
                                .description
                                .as_deref()
                                .is_some_and(|value| value.to_lowercase().contains(q))
                    })
                    .unwrap_or(true)
            })
            .map(|p| {
                let mut view = p.clone();
                if filter.on_sale_only {
                    view.skus.retain(|sku| sku.status == "active");
                }
                view
            })
            .collect();
        out.sort_by(|a, b| {
            a.product.sort.cmp(&b.product.sort).then_with(|| {
                b.product
                    .created_at_unix_ms
                    .cmp(&a.product.created_at_unix_ms)
            })
        });
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(i64::MAX).max(0) as usize;
        Ok(out.into_iter().skip(offset).take(limit).collect())
    }

    async fn count_products(&self, filter: &ProductFilter) -> CommerceResult<u64> {
        let mut filter = filter.clone();
        filter.limit = None;
        filter.offset = None;
        Ok(self.list_products(filter).await?.len() as u64)
    }

    async fn get_product(&self, product_id: &str) -> CommerceResult<Option<ProductView>> {
        Ok(self
            .state
            .lock()
            .expect("commerce")
            .products
            .get(product_id)
            .cloned())
    }

    async fn upsert_product(
        &self,
        mut product: Product,
        skus: Vec<Sku>,
        actor: &str,
    ) -> CommerceResult<ProductView> {
        if product.id.trim().is_empty() {
            product.id = id("prd");
        }
        if product.title.trim().is_empty() {
            return Err(CommerceError::Invalid("product title required".into()));
        }
        if !matches!(
            product.status.as_str(),
            "draft" | "on_sale" | "off_sale" | "archived"
        ) {
            return Err(CommerceError::Invalid("invalid product status".into()));
        }
        if !(0..=10_000).contains(&product.tax_bps) {
            return Err(CommerceError::Invalid("tax_bps must be 0..=10000".into()));
        }
        product.title = product.title.trim().to_string();
        let now = now_ms();
        let mut state = self.state.lock().expect("commerce");
        let merchant = state
            .merchants
            .get(&product.merchant_id)
            .ok_or_else(|| CommerceError::Invalid("unknown merchant".into()))?;
        if merchant.status != "active" {
            return Err(CommerceError::Invalid("merchant is not active".into()));
        }
        if let Some(category) = product.category_id.as_deref() {
            if !state.categories.contains_key(category) {
                return Err(CommerceError::Invalid("unknown category".into()));
            }
        }
        if let Some(brand) = product.brand_id.as_deref() {
            if !state.brands.contains_key(brand) {
                return Err(CommerceError::Invalid("unknown brand".into()));
            }
        }
        if let Some(template) = product.freight_template_id.as_deref() {
            if !state.freight_templates.contains_key(template) {
                return Err(CommerceError::Invalid("unknown freight template".into()));
            }
        }
        let existing = state.products.get(&product.id).cloned();
        product.created_at_unix_ms = existing
            .as_ref()
            .map(|p| p.product.created_at_unix_ms)
            .unwrap_or(now);
        product.updated_at_unix_ms = now;
        product.sales = existing.as_ref().map(|p| p.product.sales).unwrap_or(0);
        product.version = existing
            .as_ref()
            .map(|p| p.product.version + 1)
            .unwrap_or(1);

        let mut seen = std::collections::BTreeSet::new();
        let mut new_skus = Vec::with_capacity(skus.len());
        for mut sku in skus {
            if sku.code.trim().is_empty() {
                return Err(CommerceError::Invalid("sku code required".into()));
            }
            if !seen.insert(sku.code.clone()) {
                return Err(CommerceError::Conflict("duplicate sku code".into()));
            }
            if sku.price_cents < 0 || sku.stock < 0 || sku.reserved < 0 {
                return Err(CommerceError::Invalid("invalid sku price/stock".into()));
            }
            if !matches!(sku.status.as_str(), "active" | "disabled") {
                return Err(CommerceError::Invalid("invalid sku status".into()));
            }
            if sku.id.trim().is_empty() {
                sku.id = id("sku");
            }
            sku.product_id = product.id.clone();
            sku.merchant_id = product.merchant_id.clone();
            let previous = existing
                .as_ref()
                .and_then(|p| p.skus.iter().find(|s| s.id == sku.id));
            sku.created_at_unix_ms = previous.map(|s| s.created_at_unix_ms).unwrap_or(now);
            sku.updated_at_unix_ms = now;
            sku.version = previous.map(|s| s.version + 1).unwrap_or(1);
            let previous_stock = previous.map(|sku| sku.stock).unwrap_or(0);
            if let Some(previous) = previous {
                sku.stock = previous.stock;
                sku.reserved = previous.reserved;
            }
            let delta = sku.stock - previous_stock;
            if delta != 0 {
                state.inventory.push(InventoryLedger {
                    id: id("inv"),
                    sku_id: sku.id.clone(),
                    order_id: None,
                    delta_stock: delta,
                    delta_reserved: 0,
                    reason: if previous.is_some() {
                        "product_edit".into()
                    } else {
                        "product_create".into()
                    },
                    actor: Some(actor.to_string()),
                    created_at_unix_ms: now,
                });
            }
            new_skus.push(sku);
        }
        if new_skus.is_empty() {
            return Err(CommerceError::Invalid(
                "product needs at least one sku".into(),
            ));
        }
        if let Some(existing) = &existing {
            let kept: std::collections::BTreeSet<&str> =
                new_skus.iter().map(|sku| sku.id.as_str()).collect();
            if existing
                .skus
                .iter()
                .any(|sku| (sku.reserved > 0 || sku.stock > 0) && !kept.contains(sku.id.as_str()))
            {
                return Err(CommerceError::Conflict(
                    "cannot remove skus with remaining stock or reservations".into(),
                ));
            }
        }
        let view = ProductView {
            product,
            skus: new_skus,
        };
        state.products.insert(view.product.id.clone(), view.clone());
        Ok(view)
    }

    async fn adjust_stock(
        &self,
        sku_id: &str,
        delta: i64,
        reason: &str,
        actor: &str,
    ) -> CommerceResult<Sku> {
        if delta == 0 {
            return Err(CommerceError::Invalid("delta must be non-zero".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let Some((product_id, mut sku)) = state.products.iter().find_map(|(pid, p)| {
            p.skus
                .iter()
                .find(|s| s.id == sku_id)
                .cloned()
                .map(|s| (pid.clone(), s))
        }) else {
            return Err(CommerceError::NotFound);
        };
        let next = sku.stock.saturating_add(delta);
        if next < 0 {
            return Err(CommerceError::Conflict("stock would go negative".into()));
        }
        sku.stock = next;
        sku.version += 1;
        sku.updated_at_unix_ms = now_ms();
        if let Some(view) = state.products.get_mut(&product_id) {
            if let Some(row) = view.skus.iter_mut().find(|s| s.id == sku_id) {
                *row = sku.clone();
            }
        }
        state.inventory.push(InventoryLedger {
            id: id("inv"),
            sku_id: sku_id.into(),
            order_id: None,
            delta_stock: delta,
            delta_reserved: 0,
            reason: reason.into(),
            actor: Some(actor.into()),
            created_at_unix_ms: now_ms(),
        });
        Ok(sku)
    }

    async fn place_order(
        &self,
        request: CheckoutRequest,
        allowed_merchant: Option<&str>,
    ) -> CommerceResult<Vec<OrderView>> {
        if request.checkout_no.trim().is_empty() || request.buyer_id.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "checkout_no and buyer_id required".into(),
            ));
        }
        if request.items.is_empty() {
            return Err(CommerceError::Invalid("checkout has no items".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let existing: Vec<OrderView> = state
            .orders
            .values()
            .filter(|o| {
                o.order.checkout_no == request.checkout_no
                    && o.order.buyer_id == request.buyer_id
                    && o.order.tenant_id == request.tenant_id
            })
            .cloned()
            .collect();
        if !existing.is_empty() {
            return Ok(existing);
        }

        let mut merged: BTreeMap<String, i32> = BTreeMap::new();
        for line in &request.items {
            if line.quantity <= 0 {
                return Err(CommerceError::Invalid("quantity must be > 0".into()));
            }
            *merged.entry(line.sku_id.clone()).or_default() += line.quantity;
        }

        if let Some(promotion) = request.promotion.as_ref() {
            if request.items.len() != 1
                || request.items[0].sku_id != promotion.sku_id
                || request.items[0].quantity != 1
            {
                return Err(CommerceError::Invalid(
                    "promotion checkout must contain exactly one item".into(),
                ));
            }
        }
        let flash_now = now_ms();
        let mut flash_for_sku: BTreeMap<String, (String, i64)> = BTreeMap::new();
        let mut flash_sold: BTreeMap<(String, String), i32> = BTreeMap::new();
        let mut groups: BTreeMap<String, Vec<(Product, Sku, i32)>> = BTreeMap::new();
        for (sku_id, quantity) in merged {
            let Some((product, mut sku)) = state.products.values().find_map(|p| {
                p.skus
                    .iter()
                    .find(|s| s.id == sku_id)
                    .cloned()
                    .map(|s| (p.product.clone(), s))
            }) else {
                return Err(CommerceError::Invalid(format!("unknown sku {sku_id}")));
            };
            if product.deleted || product.status != "on_sale" || sku.status != "active" {
                return Err(CommerceError::Conflict(format!("sku {sku_id} not on sale")));
            }
            if let Some(tenant) = request.tenant_id.as_deref() {
                if product
                    .tenant_id
                    .as_deref()
                    .is_some_and(|owner| owner != tenant)
                {
                    return Err(CommerceError::NotFound);
                }
            }
            if let Some(allowed) = allowed_merchant {
                if product.merchant_id != allowed {
                    return Err(CommerceError::Forbidden(
                        "single-merchant mode only sells the default merchant".into(),
                    ));
                }
            }
            let merchant = state
                .merchants
                .get(&product.merchant_id)
                .ok_or_else(|| CommerceError::Invalid("unknown merchant".into()))?;
            if merchant.status != "active" {
                return Err(CommerceError::Conflict("merchant is not active".into()));
            }
            if sku.stock < quantity as i64 {
                return Err(CommerceError::Conflict(format!(
                    "insufficient stock for {}",
                    sku.code
                )));
            }
            let flash = state
                .flash_sales
                .values()
                .filter(|sale| {
                    sale.status == "active"
                        && (sale.starts_at_unix_ms == 0 || flash_now >= sale.starts_at_unix_ms)
                        && (sale.ends_at_unix_ms == 0 || flash_now <= sale.ends_at_unix_ms)
                        && match request.tenant_id.as_deref() {
                            Some(tenant) => {
                                sale.tenant_id.as_deref() == Some(tenant)
                                    || sale.tenant_id.is_none()
                            }
                            None => sale.tenant_id.is_none(),
                        }
                })
                .find_map(|sale| {
                    sale.items
                        .iter()
                        .find(|item| item.sku_id == sku.id && item.quota - item.sold >= quantity)
                        .map(|item| (sale.id.clone(), item.clone()))
                });
            if let Some((sale_id, item)) = flash {
                let already: i32 = state
                    .orders
                    .values()
                    .filter(|order| {
                        order.order.buyer_id == request.buyer_id
                            && order.order.status != "cancelled"
                            && order.order.tenant_id == request.tenant_id
                    })
                    .flat_map(|order| order.items.iter())
                    .filter(|item| {
                        item.flash_sale_id.as_deref() == Some(sale_id.as_str())
                            && item.sku_id == sku.id
                    })
                    .map(|item| item.quantity)
                    .sum();
                if already + quantity > item.limit_per_member {
                    return Err(CommerceError::Conflict(
                        "flash sale member limit reached".into(),
                    ));
                }
                sku.price_cents = item.price_cents;
                flash_for_sku.insert(sku.id.clone(), (sale_id.clone(), item.price_cents));
                *flash_sold.entry((sale_id, sku.id.clone())).or_default() += quantity;
            }
            if let Some(promotion) = request.promotion.as_ref() {
                if promotion.sku_id == sku.id {
                    sku.price_cents = promotion.unit_price_cents;
                    flash_for_sku.remove(&sku.id);
                    flash_sold.retain(|(_, sku_id), _| sku_id != &sku.id);
                }
            }
            groups
                .entry(product.merchant_id.clone())
                .or_default()
                .push((product, sku, quantity));
        }

        let currencies: std::collections::BTreeSet<String> = groups
            .keys()
            .filter_map(|merchant| state.merchants.get(merchant).map(|m| m.currency.clone()))
            .collect();
        if currencies.len() > 1 {
            return Err(CommerceError::Conflict(
                "checkout mixes merchant currencies".into(),
            ));
        }
        let currency = currencies
            .into_iter()
            .next()
            .unwrap_or_else(default_currency);
        let subtotal: i64 = groups
            .values()
            .flat_map(|lines| lines.iter())
            .map(|(_, sku, quantity)| sku.price_cents * *quantity as i64)
            .sum();
        let group_totals: BTreeMap<String, i64> = groups
            .iter()
            .map(|(merchant, lines)| {
                (
                    merchant.clone(),
                    lines
                        .iter()
                        .map(|(_, sku, quantity)| sku.price_cents * *quantity as i64)
                        .sum(),
                )
            })
            .collect();
        let member = request.tenant_id.as_deref().and_then(|tenant| {
            state
                .member_accounts
                .get(&(tenant.to_string(), request.buyer_id.clone()))
                .cloned()
        });
        let member_level = request.tenant_id.as_deref().and_then(|tenant| {
            member
                .as_ref()
                .and_then(|account| resolve_level(&state.member_levels, tenant, account.growth))
        });
        let member_discount_total = member_level
            .as_ref()
            .map(|level| subtotal.saturating_mul(level.discount_bps as i64) / 10_000)
            .unwrap_or(0)
            .clamp(0, subtotal);
        let mut coupon_use: Option<(String, String)> = None;
        let mut coupon_total = 0i64;
        let mut discounts: BTreeMap<String, i64> = BTreeMap::new();
        if let Some(claim_id) = request.coupon_claim_id.as_deref() {
            let tenant = request
                .tenant_id
                .as_deref()
                .ok_or_else(|| CommerceError::Invalid("coupon requires a tenant".into()))?;
            let claim = state
                .claims
                .get(claim_id)
                .cloned()
                .ok_or(CommerceError::NotFound)?;
            if claim.tenant_id != tenant
                || claim.member_id != request.buyer_id
                || claim.status != "unused"
            {
                return Err(CommerceError::Conflict("coupon claim is not usable".into()));
            }
            let coupon = state
                .coupons
                .get(&claim.coupon_id)
                .cloned()
                .ok_or(CommerceError::NotFound)?;
            if coupon.currency != currency {
                return Err(CommerceError::Conflict(
                    "coupon currency does not match checkout".into(),
                ));
            }
            let discount = coupon_discount(&coupon, subtotal)?;
            coupon_total = discount;
            let last = group_totals.len().saturating_sub(1);
            let mut allocated = 0i64;
            for (index, (merchant, group_total)) in group_totals.iter().enumerate() {
                let share = if index == last {
                    discount - allocated
                } else {
                    discount.saturating_mul(*group_total) / subtotal
                };
                allocated += share;
                discounts.insert(merchant.clone(), share);
            }
            coupon_use = Some((claim.id, coupon.id));
        }
        let mut member_discounts: BTreeMap<String, i64> = BTreeMap::new();
        if member_discount_total > 0 {
            let last = group_totals.len().saturating_sub(1);
            let mut allocated = 0i64;
            for (index, (merchant, group_total)) in group_totals.iter().enumerate() {
                let share = if index == last {
                    member_discount_total - allocated
                } else {
                    member_discount_total.saturating_mul(*group_total) / subtotal
                };
                allocated += share;
                member_discounts.insert(merchant.clone(), share);
            }
        }
        let remaining_after = (subtotal - coupon_total - member_discount_total).max(0);
        let points_available = member.as_ref().map(|account| account.points).unwrap_or(0);
        let points_used = request
            .points_to_use
            .max(0)
            .min(points_available)
            .min(remaining_after);
        let mut points_discounts: BTreeMap<String, i64> = BTreeMap::new();
        if points_used > 0 {
            let last = group_totals.len().saturating_sub(1);
            let mut allocated = 0i64;
            for (index, (merchant, group_total)) in group_totals.iter().enumerate() {
                let share = if index == last {
                    points_used - allocated
                } else {
                    points_used.saturating_mul(*group_total) / subtotal
                };
                allocated += share;
                points_discounts.insert(merchant.clone(), share);
            }
        }

        let now = now_ms();
        let mut full_discounts: BTreeMap<String, i64> = BTreeMap::new();
        let active_reductions: Vec<FullReduction> = state
            .full_reductions
            .values()
            .filter(|row| {
                row.status == "active"
                    && row.currency == currency
                    && (row.starts_at_unix_ms == 0 || now >= row.starts_at_unix_ms)
                    && (row.ends_at_unix_ms == 0 || now <= row.ends_at_unix_ms)
                    && request.tenant_id.as_deref().is_none_or(|tenant| {
                        row.tenant_id.as_deref() == Some(tenant) || row.tenant_id.is_none()
                    })
            })
            .cloned()
            .collect();
        for (merchant, group_total) in &group_totals {
            if let Some(best) = active_reductions
                .iter()
                .filter(|row| row.threshold_cents <= *group_total)
                .max_by_key(|row| row.discount_cents)
            {
                full_discounts.insert(merchant.clone(), best.discount_cents.min(*group_total));
            }
        }

        let mut points_applied_total = 0i64;
        let mut created = Vec::new();
        let mut seq = 0u32;
        for (merchant_id, lines) in groups {
            seq += 1;
            let order_id = id("ord");
            let order_no = format!("{}-{:02}-{}", request.checkout_no, seq, order_id);
            let group_total: i64 = lines
                .iter()
                .map(|(_, sku, quantity)| sku.price_cents * *quantity as i64)
                .sum();
            let shipping = {
                let mut bases = Vec::new();
                let mut free_thresholds = Vec::new();
                for (product, _, _) in &lines {
                    if let Some(template_id) = product.freight_template_id.as_deref() {
                        if let Some(template) = state.freight_templates.get(template_id) {
                            if template.status == "active" {
                                bases.push(template.base_cents);
                                if template.free_over_cents > 0 {
                                    free_thresholds.push(template.free_over_cents);
                                }
                            }
                        }
                    }
                }
                let base = bases.into_iter().max().unwrap_or(0);
                let threshold = free_thresholds.into_iter().max().unwrap_or(0);
                if request
                    .promotion
                    .as_ref()
                    .is_some_and(|promotion| promotion.free_shipping)
                    || base == 0
                    || (threshold > 0 && group_total >= threshold)
                {
                    0
                } else {
                    base
                }
            };
            let mut total = 0i64;
            let mut tax_total = 0i64;
            let mut items = Vec::new();
            for (product, mut sku, quantity) in lines {
                for view in state.products.values_mut() {
                    if let Some(row) = view.skus.iter_mut().find(|s| s.id == sku.id) {
                        row.stock -= quantity as i64;
                        row.reserved += quantity as i64;
                        row.version += 1;
                        sku = row.clone();
                    }
                }
                if let Some((_, flash_price)) = flash_for_sku.get(&sku.id) {
                    sku.price_cents = *flash_price;
                }
                if let Some(promotion) = request.promotion.as_ref() {
                    if promotion.sku_id == sku.id {
                        sku.price_cents = promotion.unit_price_cents;
                    }
                }
                let line_total = sku.price_cents * quantity as i64;
                let line_tax = line_total.saturating_mul(product.tax_bps as i64) / 10_000;
                tax_total += line_tax;
                total += line_total;
                state.inventory.push(InventoryLedger {
                    id: id("inv"),
                    sku_id: sku.id.clone(),
                    order_id: Some(order_id.clone()),
                    delta_stock: -(quantity as i64),
                    delta_reserved: quantity as i64,
                    reason: "order_reserve".into(),
                    actor: Some(request.buyer_id.clone()),
                    created_at_unix_ms: now,
                });
                let item_flash_sale_id = flash_for_sku
                    .get(&sku.id)
                    .map(|(sale_id, _)| sale_id.clone());
                items.push(OrderItem {
                    id: id("oit"),
                    order_id: order_id.clone(),
                    product_id: product.id,
                    sku_id: sku.id,
                    product_title: product.title,
                    sku_code: sku.code,
                    spec: sku.spec,
                    unit_price_cents: sku.price_cents,
                    quantity,
                    total_cents: line_total,
                    tax_cents: line_tax,
                    flash_sale_id: item_flash_sale_id,
                    refunded_quantity: 0,
                    created_at_unix_ms: now,
                });
            }
            let raw_discount = discounts.get(&merchant_id).copied().unwrap_or(0)
                + full_discounts.get(&merchant_id).copied().unwrap_or(0);
            let raw_member = member_discounts.get(&merchant_id).copied().unwrap_or(0);
            let raw_points = points_discounts.get(&merchant_id).copied().unwrap_or(0);
            let points_discount = raw_points.min(total);
            let member_discount = raw_member.min(total - points_discount);
            let discount = raw_discount.min(total - points_discount - member_discount);
            points_applied_total += points_discount;
            let order = Order {
                id: order_id.clone(),
                order_no,
                checkout_no: request.checkout_no.clone(),
                merchant_id,
                buyer_id: request.buyer_id.clone(),
                status: "pending_payment".into(),
                payment_status: "unpaid".into(),
                fulfillment_status: "unfulfilled".into(),
                total_cents: total,
                discount_cents: discount,
                member_discount_cents: member_discount,
                points_discount_cents: points_discount,
                shipping_cents: shipping,
                tax_cents: tax_total,
                currency: currency.clone(),
                payable_cents: total - discount - member_discount - points_discount
                    + tax_total
                    + shipping,
                paid_cents: 0,
                refunded_cents: 0,
                address: request.address.clone(),
                remark: request.remark.clone(),
                tenant_id: request.tenant_id.clone(),
                version: 1,
                created_at_unix_ms: now,
                paid_at_unix_ms: None,
                shipped_at_unix_ms: None,
                completed_at_unix_ms: None,
                cancelled_at_unix_ms: None,
            };
            let mut view = OrderView {
                order,
                items,
                events: Vec::new(),
                payments: Vec::new(),
                shipments: Vec::new(),
                refunds: Vec::new(),
            };
            add_event(
                &mut view,
                "order_created",
                None,
                Some("pending_payment"),
                Some(request.buyer_id.as_str()),
                None,
            );
            state.orders.insert(order_id.clone(), view.clone());
            created.push(view);
        }
        if let Some((claim_id, _coupon_id)) = coupon_use {
            if let Some(claim) = state.claims.get_mut(&claim_id) {
                claim.status = "used".into();
                claim.order_id = created.first().map(|order| order.order.id.clone());
                claim.used_at_unix_ms = Some(now);
            }
        }
        for ((sale_id, sku_id), quantity) in flash_sold {
            if let Some(sale) = state.flash_sales.get_mut(&sale_id) {
                if let Some(item) = sale.items.iter_mut().find(|item| item.sku_id == sku_id) {
                    item.sold += quantity;
                }
            }
        }
        if points_applied_total > 0 {
            if let Some(tenant) = request.tenant_id.as_deref() {
                let key = (tenant.to_string(), request.buyer_id.clone());
                if let Some(account) = state.member_accounts.get_mut(&key) {
                    account.points = (account.points - points_applied_total).max(0);
                    account.version += 1;
                    account.updated_at_unix_ms = now;
                }
                state.member_ledger.push(MemberLedgerEntry {
                    id: id("mlg"),
                    tenant_id: tenant.to_string(),
                    member_id: request.buyer_id.clone(),
                    kind: "points_redeem".into(),
                    growth_delta: 0,
                    points_delta: -points_applied_total,
                    order_id: created.first().map(|order| order.order.id.clone()),
                    note: Some("checkout points".into()),
                    created_at_unix_ms: now,
                });
            }
        }
        Ok(created)
    }

    async fn list_orders(&self, filter: OrderFilter) -> CommerceResult<Vec<OrderView>> {
        let state = self.state.lock().expect("commerce");
        let mut out: Vec<OrderView> = state
            .orders
            .values()
            .filter(|o| {
                filter
                    .merchant_id
                    .as_deref()
                    .map(|m| o.order.merchant_id == m)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .buyer_id
                    .as_deref()
                    .map(|b| o.order.buyer_id == b)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .status
                    .as_deref()
                    .map(|s| o.order.status == s)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .checkout_no
                    .as_deref()
                    .map(|c| o.order.checkout_no == c)
                    .unwrap_or(true)
            })
            .filter(|o| {
                filter
                    .tenant_id
                    .as_deref()
                    .map(|t| o.order.tenant_id.as_deref() == Some(t))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.order.created_at_unix_ms));
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(i64::MAX).max(0) as usize;
        Ok(out.into_iter().skip(offset).take(limit).collect())
    }

    async fn count_orders(&self, filter: &OrderFilter) -> CommerceResult<u64> {
        let mut filter = filter.clone();
        filter.limit = None;
        filter.offset = None;
        Ok(self.list_orders(filter).await?.len() as u64)
    }

    async fn get_order(&self, order_id: &str) -> CommerceResult<Option<OrderView>> {
        Ok(self
            .state
            .lock()
            .expect("commerce")
            .orders
            .get(order_id)
            .cloned())
    }

    async fn mark_paid(&self, paid: PaidOrder) -> CommerceResult<OrderView> {
        let mut state = self.state.lock().expect("commerce");
        let merchant_bps = {
            let order = state
                .orders
                .get(&paid.order_id)
                .ok_or(CommerceError::NotFound)?;
            order.order.status.clone()
        };
        if merchant_bps != "pending_payment" {
            return Err(CommerceError::Conflict(
                "order is not pending payment".into(),
            ));
        }
        if paid.amount_cents != state.orders[&paid.order_id].order.payable_cents {
            return Err(CommerceError::Invalid("payment amount mismatch".into()));
        }
        let now = now_ms();
        let bps = {
            let merchant_id = state.orders[&paid.order_id].order.merchant_id.clone();
            state
                .merchants
                .get(&merchant_id)
                .map(|m| m.commission_bps)
                .unwrap_or(0)
        };
        {
            let order = state
                .orders
                .get_mut(&paid.order_id)
                .ok_or(CommerceError::NotFound)?;
            order.order.status = "paid".into();
            order.order.payment_status = "paid".into();
            order.order.paid_cents = paid.amount_cents;
            order.order.paid_at_unix_ms = Some(now);
            order.order.version += 1;
            order.payments.push(PaymentRecord {
                id: id("pay"),
                order_id: order.order.id.clone(),
                provider: paid.provider.clone(),
                channel: paid.channel.clone(),
                amount_cents: paid.amount_cents,
                status: "paid".into(),
                external_no: paid.external_no.clone(),
                gateway_attempt_id: paid.gateway_attempt_id.clone(),
                paid_at_unix_ms: now,
                created_at_unix_ms: now,
            });
            add_event(
                order,
                "order_paid",
                Some("pending_payment"),
                Some("paid"),
                paid.actor.as_deref(),
                None,
            );
        }
        let sold: Vec<(String, i64)> = state.orders[&paid.order_id]
            .items
            .iter()
            .map(|item| (item.product_id.clone(), item.quantity as i64))
            .collect();
        for (product_id, quantity) in sold {
            if let Some(view) = state.products.get_mut(&product_id) {
                view.product.sales += quantity;
            }
        }
        let merchant_id = state.orders[&paid.order_id].order.merchant_id.clone();
        let tenant_id = state.orders[&paid.order_id].order.tenant_id.clone();
        if let Some(tenant) = tenant_id.as_deref() {
            let points = paid.amount_cents / 100;
            if points > 0 {
                let key = (
                    tenant.to_string(),
                    state.orders[&paid.order_id].order.buyer_id.clone(),
                );
                let growth = {
                    let account =
                        state
                            .member_accounts
                            .entry(key.clone())
                            .or_insert_with(|| MemberAccount {
                                tenant_id: tenant.to_string(),
                                member_id: key.1.clone(),
                                level_id: None,
                                growth: 0,
                                points: 0,
                                version: 1,
                                updated_at_unix_ms: now,
                            });
                    account.points += points;
                    account.growth += points;
                    account.version += 1;
                    account.updated_at_unix_ms = now;
                    account.growth
                };
                let level = resolve_level(&state.member_levels, tenant, growth);
                if let Some(account) = state.member_accounts.get_mut(&key) {
                    account.level_id = level.as_ref().map(|level| level.id.clone());
                }
                state.member_ledger.push(MemberLedgerEntry {
                    id: id("mlg"),
                    tenant_id: tenant.to_string(),
                    member_id: key.1,
                    kind: "order_paid".into(),
                    growth_delta: points,
                    points_delta: points,
                    order_id: Some(paid.order_id.clone()),
                    note: None,
                    created_at_unix_ms: now,
                });
            }
        }
        ledger_credit(
            &mut state,
            &merchant_id,
            tenant_id.as_deref(),
            &paid.order_id,
            "order_paid",
            paid.amount_cents,
        );
        let fee = paid.amount_cents.saturating_mul(bps as i64) / 10_000;
        if fee > 0 {
            ledger_credit(
                &mut state,
                &merchant_id,
                tenant_id.as_deref(),
                &paid.order_id,
                "commission",
                -fee,
            );
        }
        order_view(&state, &paid.order_id)
    }

    async fn ship_order(&self, ship: ShipOrder) -> CommerceResult<OrderView> {
        if ship.carrier.trim().is_empty() || ship.tracking_no.trim().is_empty() {
            return Err(CommerceError::Invalid(
                "carrier and tracking_no required".into(),
            ));
        }
        let mut state = self.state.lock().expect("commerce");
        {
            let order = state
                .orders
                .get(&ship.order_id)
                .ok_or(CommerceError::NotFound)?;
            if order.order.status != "paid" {
                return Err(CommerceError::Conflict("only paid orders can ship".into()));
            }
        }
        let now = now_ms();
        let items_snapshot = {
            let order = state.orders.get(&ship.order_id).unwrap();
            order.items.clone()
        };
        for item in items_snapshot {
            for view in state.products.values_mut() {
                if let Some(sku) = view.skus.iter_mut().find(|s| s.id == item.sku_id) {
                    sku.reserved = (sku.reserved - item.quantity as i64).max(0);
                    sku.version += 1;
                }
            }
            state.inventory.push(InventoryLedger {
                id: id("inv"),
                sku_id: item.sku_id,
                order_id: Some(ship.order_id.clone()),
                delta_stock: 0,
                delta_reserved: -(item.quantity as i64),
                reason: "order_ship".into(),
                actor: ship.actor.clone(),
                created_at_unix_ms: now,
            });
        }
        {
            let order = state.orders.get_mut(&ship.order_id).unwrap();
            order.order.status = "shipped".into();
            order.order.fulfillment_status = "shipped".into();
            order.order.shipped_at_unix_ms = Some(now);
            order.order.version += 1;
            order.shipments.push(Shipment {
                id: id("shp"),
                order_id: ship.order_id.clone(),
                carrier: ship.carrier,
                tracking_no: ship.tracking_no,
                status: "shipped".into(),
                shipped_at_unix_ms: now,
                delivered_at_unix_ms: None,
            });
            add_event(
                order,
                "order_shipped",
                Some("paid"),
                Some("shipped"),
                ship.actor.as_deref(),
                None,
            );
        }
        order_view(&state, &ship.order_id)
    }

    async fn deliver_order(&self, order_id: &str, actor: &str) -> CommerceResult<OrderView> {
        let mut state = self.state.lock().expect("commerce");
        {
            let order = state.orders.get(order_id).ok_or(CommerceError::NotFound)?;
            if order.order.status != "shipped" {
                return Err(CommerceError::Conflict(
                    "only shipped orders can complete".into(),
                ));
            }
        }
        let now = now_ms();
        let order = state.orders.get_mut(order_id).unwrap();
        order.order.status = "completed".into();
        order.order.fulfillment_status = "delivered".into();
        order.order.completed_at_unix_ms = Some(now);
        order.order.version += 1;
        if let Some(shipment) = order.shipments.last_mut() {
            shipment.status = "delivered".into();
            shipment.delivered_at_unix_ms = Some(now);
        }
        add_event(
            order,
            "order_completed",
            Some("shipped"),
            Some("completed"),
            Some(actor),
            None,
        );
        Ok(order.clone())
    }

    async fn cancel_order(
        &self,
        order_id: &str,
        actor: &str,
        note: Option<&str>,
    ) -> CommerceResult<OrderView> {
        let mut state = self.state.lock().expect("commerce");
        let items = {
            let order = state.orders.get(order_id).ok_or(CommerceError::NotFound)?;
            if order.order.status != "pending_payment" {
                return Err(CommerceError::Conflict(
                    "only unpaid orders can be cancelled; refund paid orders".into(),
                ));
            }
            order.items.clone()
        };
        let now = now_ms();
        for item in items {
            for view in state.products.values_mut() {
                if let Some(sku) = view.skus.iter_mut().find(|s| s.id == item.sku_id) {
                    sku.stock += item.quantity as i64;
                    sku.reserved = (sku.reserved - item.quantity as i64).max(0);
                    sku.version += 1;
                }
            }
            state.inventory.push(InventoryLedger {
                id: id("inv"),
                sku_id: item.sku_id.clone(),
                order_id: Some(order_id.into()),
                delta_stock: item.quantity as i64,
                delta_reserved: -(item.quantity as i64),
                reason: "order_cancel_release".into(),
                actor: Some(actor.into()),
                created_at_unix_ms: now,
            });
            if let Some(sale_id) = item.flash_sale_id.as_deref() {
                if let Some(sale) = state.flash_sales.get_mut(sale_id) {
                    if let Some(flash) = sale.items.iter_mut().find(|row| row.sku_id == item.sku_id)
                    {
                        flash.sold = (flash.sold - item.quantity).max(0);
                    }
                }
            }
        }
        let order = state.orders.get_mut(order_id).unwrap();
        order.order.status = "cancelled".into();
        order.order.cancelled_at_unix_ms = Some(now);
        order.order.version += 1;
        add_event(
            order,
            "order_cancelled",
            Some("pending_payment"),
            Some("cancelled"),
            Some(actor),
            note,
        );
        let checkout_no = order.order.checkout_no.clone();
        let view = order.clone();
        let claim_id = state
            .claims
            .values()
            .find(|claim| claim.order_id.as_deref() == Some(order_id))
            .map(|claim| claim.id.clone());
        let others_open = state.orders.values().any(|other| {
            other.order.checkout_no == checkout_no && other.order.status != "cancelled"
        });
        if !others_open {
            if let Some(claim_id) = claim_id {
                if let Some(claim) = state.claims.get_mut(&claim_id) {
                    claim.status = "unused".into();
                    claim.order_id = None;
                    claim.used_at_unix_ms = None;
                }
            }
        }
        Ok(view)
    }

    async fn expire_pending_orders(&self, before_unix_ms: u64) -> CommerceResult<usize> {
        let ids: Vec<String> = {
            let state = self.state.lock().expect("commerce");
            state
                .orders
                .values()
                .filter(|order| {
                    order.order.status == "pending_payment"
                        && order.order.created_at_unix_ms < before_unix_ms
                })
                .map(|order| order.order.id.clone())
                .take(100)
                .collect()
        };
        let mut expired = 0;
        for id in ids {
            if self
                .cancel_order(&id, "system:timeout", Some("payment timeout"))
                .await
                .is_ok()
            {
                expired += 1;
            }
        }
        Ok(expired)
    }

    async fn request_refund(&self, request: RefundRequest) -> CommerceResult<Refund> {
        if request.amount_cents <= 0 {
            return Err(CommerceError::Invalid("refund amount must be > 0".into()));
        }
        if request.reason.trim().is_empty() {
            return Err(CommerceError::Invalid("refund reason required".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let order = state
            .orders
            .get(&request.order_id)
            .ok_or(CommerceError::NotFound)?;
        if order.order.payment_status == "unpaid" {
            return Err(CommerceError::Conflict("order is unpaid".into()));
        }
        if request.amount_cents > order.order.paid_cents - order.order.refunded_cents {
            return Err(CommerceError::Invalid(
                "refund exceeds remaining paid amount".into(),
            ));
        }
        if let Some(item_id) = &request.order_item_id {
            let item = order
                .items
                .iter()
                .find(|i| i.id == *item_id)
                .ok_or_else(|| CommerceError::Invalid("unknown order item".into()))?;
            let remaining_qty = item.quantity - item.refunded_quantity;
            let quantity = request.quantity.ok_or_else(|| {
                CommerceError::Invalid("refund quantity required for item refunds".into())
            })?;
            if quantity <= 0 || quantity > remaining_qty {
                return Err(CommerceError::Invalid("invalid refund quantity".into()));
            }
            let remaining_amount = item.unit_price_cents * quantity as i64;
            if request.amount_cents > remaining_amount {
                return Err(CommerceError::Invalid("refund exceeds item amount".into()));
            }
        }
        let refund = Refund {
            id: id("rfd"),
            order_id: request.order_id.clone(),
            order_item_id: request.order_item_id.clone(),
            amount_cents: request.amount_cents,
            currency: order.order.currency.clone(),
            quantity: request.quantity,
            reason: request.reason.trim().to_string(),
            status: "pending".into(),
            operator: request.actor.clone(),
            note: None,
            created_at_unix_ms: now_ms(),
            decided_at_unix_ms: None,
        };
        state.refunds.insert(refund.id.clone(), refund.clone());
        if let Some(order) = state.orders.get_mut(&request.order_id) {
            order.refunds.push(refund.clone());
            add_event(
                order,
                "refund_requested",
                None,
                None,
                request.actor.as_deref(),
                Some(&refund.reason),
            );
        }
        Ok(refund)
    }

    async fn decide_refund(&self, decision: RefundDecision) -> CommerceResult<Refund> {
        let mut state = self.state.lock().expect("commerce");
        let mut refund = state
            .refunds
            .get(&decision.refund_id)
            .cloned()
            .ok_or(CommerceError::NotFound)?;
        if refund.status != "pending" {
            return Err(CommerceError::Conflict("refund is already decided".into()));
        }
        if decision.approve {
            let order = state
                .orders
                .get(&refund.order_id)
                .ok_or(CommerceError::NotFound)?;
            if order.order.payment_status == "unpaid" {
                return Err(CommerceError::Conflict("order is unpaid".into()));
            }
            if refund.amount_cents > order.order.paid_cents - order.order.refunded_cents {
                return Err(CommerceError::Conflict(
                    "refund exceeds remaining paid amount".into(),
                ));
            }
            if let Some(item_id) = &refund.order_item_id {
                let remaining = order
                    .items
                    .iter()
                    .find(|item| item.id == *item_id)
                    .map(|item| item.quantity - item.refunded_quantity)
                    .unwrap_or(0);
                let quantity = refund.quantity.ok_or_else(|| {
                    CommerceError::Invalid("refund quantity required for item refunds".into())
                })?;
                if quantity <= 0 || quantity > remaining {
                    return Err(CommerceError::Invalid(
                        "refund quantity exceeds remaining".into(),
                    ));
                }
            }
        }
        let now = now_ms();
        refund.status = if decision.approve {
            "completed"
        } else {
            "rejected"
        }
        .into();
        refund.operator = Some(decision.operator.clone());
        refund.note = decision.note.clone();
        refund.decided_at_unix_ms = Some(now);
        state.refunds.insert(refund.id.clone(), refund.clone());

        let order_id = refund.order_id.clone();
        if let Some(order) = state.orders.get_mut(&order_id) {
            if let Some(snapshot) = order.refunds.iter_mut().find(|row| row.id == refund.id) {
                *snapshot = refund.clone();
            }
        }
        if decision.approve {
            let shipped = state
                .orders
                .get(&order_id)
                .map(|o| o.order.status == "shipped" || o.order.status == "completed")
                .unwrap_or(false);
            let quantity = refund.quantity.unwrap_or(0);
            if let Some(item_id) = &refund.order_item_id {
                let sku_id = state
                    .orders
                    .get(&order_id)
                    .and_then(|o| o.items.iter().find(|i| i.id == *item_id))
                    .map(|i| i.sku_id.clone())
                    .unwrap_or_default();
                if quantity > 0 && !sku_id.is_empty() {
                    let mut released = 0i64;
                    for view in state.products.values_mut() {
                        if let Some(sku) = view.skus.iter_mut().find(|s| s.id == sku_id) {
                            let take = quantity as i64;
                            if !shipped {
                                let release = take.min(sku.reserved);
                                sku.reserved -= release;
                                released = release;
                            }
                            sku.stock += take;
                            sku.version += 1;
                        }
                    }
                    state.inventory.push(InventoryLedger {
                        id: id("inv"),
                        sku_id,
                        order_id: Some(order_id.clone()),
                        delta_stock: quantity as i64,
                        delta_reserved: -released,
                        reason: "refund_restock".into(),
                        actor: Some(decision.operator.clone()),
                        created_at_unix_ms: now,
                    });
                }
                if let Some(order) = state.orders.get_mut(&order_id) {
                    if let Some(item) = order.items.iter_mut().find(|i| i.id == *item_id) {
                        item.refunded_quantity =
                            (item.refunded_quantity + quantity).min(item.quantity);
                    }
                }
            } else if state.orders.get(&order_id).is_some_and(|order| {
                refund.amount_cents >= order.order.paid_cents - order.order.refunded_cents
            }) {
                let items = state
                    .orders
                    .get(&order_id)
                    .map(|order| order.items.clone())
                    .unwrap_or_default();
                for item in items {
                    let remaining = item.quantity - item.refunded_quantity;
                    if remaining <= 0 {
                        continue;
                    }
                    let take = remaining as i64;
                    let mut released = 0i64;
                    for view in state.products.values_mut() {
                        if let Some(sku) = view.skus.iter_mut().find(|s| s.id == item.sku_id) {
                            if !shipped {
                                let release = take.min(sku.reserved);
                                sku.reserved -= release;
                                released = release;
                            }
                            sku.stock += take;
                            sku.version += 1;
                        }
                    }
                    state.inventory.push(InventoryLedger {
                        id: id("inv"),
                        sku_id: item.sku_id.clone(),
                        order_id: Some(order_id.clone()),
                        delta_stock: take,
                        delta_reserved: -released,
                        reason: "refund_restock".into(),
                        actor: Some(decision.operator.clone()),
                        created_at_unix_ms: now,
                    });
                }
                if let Some(order) = state.orders.get_mut(&order_id) {
                    for item in &mut order.items {
                        item.refunded_quantity = item.quantity;
                    }
                }
            }

            let (merchant_id, tenant_id, paid, prev_refunded, status) = state
                .orders
                .get(&order_id)
                .map(|o| {
                    (
                        o.order.merchant_id.clone(),
                        o.order.tenant_id.clone(),
                        o.order.paid_cents,
                        o.order.refunded_cents,
                        o.order.status.clone(),
                    )
                })
                .ok_or(CommerceError::NotFound)?;
            let remaining_commission: i64 = -state
                .ledger
                .iter()
                .filter(|entry| {
                    entry.merchant_id == merchant_id
                        && entry.order_id.as_deref() == Some(order_id.as_str())
                        && matches!(entry.kind.as_str(), "commission" | "commission_refund")
                })
                .map(|entry| entry.amount_cents)
                .sum::<i64>();
            ledger_credit(
                &mut state,
                &merchant_id,
                tenant_id.as_deref(),
                &order_id,
                "refund",
                -refund.amount_cents,
            );
            let remaining_paid = paid - prev_refunded;
            let commission_back = if remaining_paid > 0 {
                remaining_commission.saturating_mul(refund.amount_cents) / remaining_paid
            } else {
                0
            };
            if commission_back > 0 {
                ledger_credit(
                    &mut state,
                    &merchant_id,
                    tenant_id.as_deref(),
                    &order_id,
                    "commission_refund",
                    commission_back,
                );
            }
            if let Some(order) = state.orders.get_mut(&order_id) {
                order.order.refunded_cents = prev_refunded + refund.amount_cents;
                order.order.version += 1;
                order.order.payment_status = if order.order.refunded_cents >= paid {
                    "refunded".into()
                } else {
                    "partially_refunded".into()
                };
                let all_refunded = order
                    .items
                    .iter()
                    .all(|i| i.refunded_quantity >= i.quantity);
                if (status == "pending_payment"
                    || (!matches!(status.as_str(), "shipped" | "completed") && all_refunded))
                    && order.order.status != "cancelled"
                {
                    order.order.status = "cancelled".into();
                    order.order.cancelled_at_unix_ms = Some(now);
                }
                let status_after = order.order.status.clone();
                add_event(
                    order,
                    "refund_completed",
                    None,
                    Some(status_after.as_str()),
                    Some(decision.operator.as_str()),
                    decision.note.as_deref(),
                );
            }
        } else if let Some(order) = state.orders.get_mut(&order_id) {
            add_event(
                order,
                "refund_rejected",
                None,
                None,
                Some(decision.operator.as_str()),
                decision.note.as_deref(),
            );
        }
        Ok(refund)
    }

    async fn list_refunds(&self, status: Option<&str>) -> CommerceResult<Vec<Refund>> {
        let state = self.state.lock().expect("commerce");
        let mut out: Vec<Refund> = state
            .refunds
            .values()
            .filter(|r| status.map(|s| r.status == s).unwrap_or(true))
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix_ms));
        Ok(out)
    }

    async fn list_shipment_events(&self, order_id: &str) -> CommerceResult<Vec<ShipmentEvent>> {
        let state = self.state.lock().expect("commerce");
        let order = state.orders.get(order_id).ok_or(CommerceError::NotFound)?;
        let shipment_ids: std::collections::BTreeSet<&str> = order
            .shipments
            .iter()
            .map(|shipment| shipment.id.as_str())
            .collect();
        let mut rows: Vec<ShipmentEvent> = state
            .shipment_events
            .values()
            .filter(|event| shipment_ids.contains(event.shipment_id.as_str()))
            .cloned()
            .collect();
        rows.sort_by_key(|event| std::cmp::Reverse(event.occurred_at_unix_ms));
        Ok(rows)
    }

    async fn append_shipment_event(
        &self,
        order_id: &str,
        shipment_id: Option<&str>,
        status: &str,
        description: Option<&str>,
        occurred_at_unix_ms: u64,
    ) -> CommerceResult<ShipmentEvent> {
        if status.trim().is_empty() {
            return Err(CommerceError::Invalid("shipment status required".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let shipment_id = state
            .orders
            .get(order_id)
            .ok_or(CommerceError::NotFound)?
            .shipments
            .iter()
            .find(|shipment| shipment_id.map(|id| id == shipment.id).unwrap_or(true))
            .map(|shipment| shipment.id.clone())
            .ok_or(CommerceError::NotFound)?;
        let now = now_ms();
        let event = ShipmentEvent {
            id: id("shev"),
            shipment_id,
            status: status.trim().to_string(),
            description: description.map(str::to_string),
            occurred_at_unix_ms,
            created_at_unix_ms: now,
        };
        state
            .shipment_events
            .insert(event.id.clone(), event.clone());
        Ok(event)
    }

    async fn list_cart(
        &self,
        tenant_id: &str,
        buyer_id: &str,
    ) -> CommerceResult<Vec<CartItemView>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<CartItemView> = state
            .cart
            .values()
            .filter(|row| row.tenant_id == tenant_id && row.buyer_id == buyer_id)
            .filter_map(|row| cart_view(&state, row))
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.id.clone()));
        Ok(rows)
    }

    async fn upsert_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        quantity: i32,
    ) -> CommerceResult<CartItemView> {
        if quantity <= 0 || quantity > 9999 {
            return Err(CommerceError::Invalid("invalid cart quantity".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let Some((product, sku)) = state.products.values().find_map(|view| {
            view.skus
                .iter()
                .find(|sku| sku.id == sku_id)
                .map(|sku| (view.product.clone(), sku.clone()))
        }) else {
            return Err(CommerceError::NotFound);
        };
        if product
            .tenant_id
            .as_deref()
            .is_some_and(|owner| owner != tenant_id)
        {
            return Err(CommerceError::NotFound);
        }
        if product.deleted || product.status != "on_sale" || sku.status != "active" {
            return Err(CommerceError::Conflict("sku is not on sale".into()));
        }
        let merchant_ok = state
            .merchants
            .get(&product.merchant_id)
            .is_some_and(|merchant| merchant.status == "active");
        if !merchant_ok {
            return Err(CommerceError::Conflict("merchant is not active".into()));
        }
        if sku.stock < quantity as i64 {
            return Err(CommerceError::Conflict(format!(
                "insufficient stock for {}",
                sku.code
            )));
        }
        let key = (
            tenant_id.to_string(),
            buyer_id.to_string(),
            sku_id.to_string(),
        );
        if !state.cart.contains_key(&key) && state.cart.len() >= 100 {
            return Err(CommerceError::Conflict("cart is full".into()));
        }
        let now = now_ms();
        let row = state.cart.entry(key).or_insert_with(|| CartRow {
            id: id("cart"),
            tenant_id: tenant_id.to_string(),
            buyer_id: buyer_id.to_string(),
            sku_id: sku_id.to_string(),
            quantity,
            selected: true,
            updated_at_unix_ms: now,
        });
        row.quantity = quantity;
        row.updated_at_unix_ms = now;
        let snapshot = row.clone();
        cart_view(&state, &snapshot).ok_or(CommerceError::NotFound)
    }

    async fn set_cart_selected(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
        selected: bool,
    ) -> CommerceResult<()> {
        let mut state = self.state.lock().expect("commerce");
        let row = state
            .cart
            .get_mut(&(
                tenant_id.to_string(),
                buyer_id.to_string(),
                sku_id.to_string(),
            ))
            .ok_or(CommerceError::NotFound)?;
        row.selected = selected;
        row.updated_at_unix_ms = now_ms();
        Ok(())
    }

    async fn remove_cart_item(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        sku_id: &str,
    ) -> CommerceResult<()> {
        let mut state = self.state.lock().expect("commerce");
        state.cart.remove(&(
            tenant_id.to_string(),
            buyer_id.to_string(),
            sku_id.to_string(),
        ));
        Ok(())
    }

    async fn clear_selected_cart(&self, tenant_id: &str, buyer_id: &str) -> CommerceResult<()> {
        let mut state = self.state.lock().expect("commerce");
        state.cart.retain(|_, row| {
            !(row.tenant_id == tenant_id && row.buyer_id == buyer_id && row.selected)
        });
        Ok(())
    }

    async fn list_coupons(
        &self,
        tenant_id: Option<&str>,
        include_global: bool,
    ) -> CommerceResult<Vec<Coupon>> {
        let state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let mut state = self.state.lock().expect("commerce");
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
        let state = self.state.lock().expect("commerce");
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

    async fn sales_report(
        &self,
        tenant_id: Option<&str>,
        from_unix_ms: u64,
        to_unix_ms: u64,
    ) -> CommerceResult<Vec<SalesReportRow>> {
        let state = self.state.lock().expect("commerce");
        let mut grouped: BTreeMap<(String, String), SalesReportRow> = BTreeMap::new();
        for view in state.orders.values() {
            let order = &view.order;
            if order.created_at_unix_ms < from_unix_ms || order.created_at_unix_ms > to_unix_ms {
                continue;
            }
            if !matches!(order.status.as_str(), "paid" | "shipped" | "completed") {
                continue;
            }
            if tenant_id
                .map(|tenant| order.tenant_id.as_deref() != Some(tenant))
                .unwrap_or(false)
            {
                continue;
            }
            let date =
                time::OffsetDateTime::from_unix_timestamp((order.created_at_unix_ms / 1000) as i64)
                    .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
            let period = format!(
                "{:04}-{:02}-{:02}",
                date.year(),
                u8::from(date.month()),
                date.day()
            );
            let row = grouped
                .entry((period.clone(), order.merchant_id.clone()))
                .or_insert(SalesReportRow {
                    period,
                    merchant_id: order.merchant_id.clone(),
                    currency: order.currency.clone(),
                    orders: 0,
                    gross_cents: 0,
                    paid_cents: 0,
                    refunded_cents: 0,
                });
            row.orders += 1;
            row.gross_cents += order.payable_cents;
            row.paid_cents += order.paid_cents;
            row.refunded_cents += order.refunded_cents;
        }
        let mut rows: Vec<SalesReportRow> = grouped.into_values().collect();
        rows.sort_by(|a, b| {
            b.period
                .cmp(&a.period)
                .then_with(|| a.merchant_id.cmp(&b.merchant_id))
        });
        Ok(rows)
    }

    async fn request_return(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_item_id: &str,
        quantity: i32,
        reason: &str,
    ) -> CommerceResult<ReturnRequest> {
        if quantity <= 0 || reason.trim().is_empty() {
            return Err(CommerceError::Invalid("invalid return request".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let (order_id, product_qty) = state
            .orders
            .values()
            .find_map(|order| {
                order
                    .items
                    .iter()
                    .find(|item| item.id == order_item_id)
                    .map(|item| (order.order.id.clone(), item.quantity))
            })
            .ok_or(CommerceError::NotFound)?;
        let order = state.orders.get(&order_id).ok_or(CommerceError::NotFound)?;
        if order.order.tenant_id.as_deref() != Some(tenant_id) || order.order.buyer_id != member_id
        {
            return Err(CommerceError::NotFound);
        }
        if !matches!(
            order.order.status.as_str(),
            "paid" | "shipped" | "completed"
        ) {
            return Err(CommerceError::Conflict(
                "returns require a paid order".into(),
            ));
        }
        let reserved: i32 = state
            .returns
            .values()
            .filter(|ret| ret.order_item_id == order_item_id && ret.status != "rejected")
            .map(|ret| ret.quantity)
            .sum();
        if quantity > product_qty - reserved {
            return Err(CommerceError::Conflict(
                "return quantity exceeds remaining".into(),
            ));
        }
        let now = now_ms();
        let ret = ReturnRequest {
            id: id("ret"),
            order_id,
            order_item_id: order_item_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            quantity,
            reason: reason.trim().to_string(),
            status: "requested".into(),
            inspection_note: None,
            refund_id: None,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        state.returns.insert(ret.id.clone(), ret.clone());
        Ok(ret)
    }

    async fn list_returns(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<ReturnRequest>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<ReturnRequest> = state
            .returns
            .values()
            .filter(|ret| {
                tenant_id
                    .map(|tenant| ret.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|ret| {
                member_id
                    .map(|member| ret.member_id == member)
                    .unwrap_or(true)
            })
            .filter(|ret| status.map(|status| ret.status == status).unwrap_or(true))
            .cloned()
            .collect();
        rows.sort_by_key(|ret| std::cmp::Reverse(ret.created_at_unix_ms));
        Ok(rows)
    }

    async fn decide_return(
        &self,
        return_id: &str,
        status: &str,
        note: Option<&str>,
        refund_id: Option<&str>,
    ) -> CommerceResult<ReturnRequest> {
        if !matches!(status, "approved" | "rejected" | "received" | "inspected") {
            return Err(CommerceError::Invalid("invalid return status".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let ret = state
            .returns
            .get_mut(return_id)
            .ok_or(CommerceError::NotFound)?;
        let allowed = matches!(
            (ret.status.as_str(), status),
            ("requested", "approved")
                | ("requested", "rejected")
                | ("approved", "received")
                | ("received", "inspected")
        );
        if !allowed {
            return Err(CommerceError::Conflict(
                "invalid return status transition".into(),
            ));
        }
        ret.status = status.to_string();
        if let Some(note) = note {
            ret.inspection_note = Some(note.trim().to_string());
        }
        if let Some(refund_id) = refund_id {
            ret.refund_id = Some(refund_id.to_string());
        }
        ret.updated_at_unix_ms = now_ms();
        Ok(ret.clone())
    }

    async fn create_review(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_item_id: &str,
        rating: i32,
        content: &str,
        images: Vec<String>,
    ) -> CommerceResult<Review> {
        if !(1..=5).contains(&rating) || content.trim().is_empty() {
            return Err(CommerceError::Invalid("invalid review".into()));
        }
        if images.len() > 9 {
            return Err(CommerceError::Invalid("too many review images".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let (product_id, order_id) = state
            .orders
            .values()
            .find_map(|order| {
                order
                    .items
                    .iter()
                    .find(|item| item.id == order_item_id)
                    .map(|item| (item.product_id.clone(), order.order.id.clone()))
            })
            .ok_or(CommerceError::NotFound)?;
        let order = state.orders.get(&order_id).ok_or(CommerceError::NotFound)?;
        if order.order.tenant_id.as_deref() != Some(tenant_id) || order.order.buyer_id != member_id
        {
            return Err(CommerceError::NotFound);
        }
        if order.order.status != "completed" {
            return Err(CommerceError::Conflict(
                "reviews require a completed order".into(),
            ));
        }
        if state
            .reviews
            .values()
            .any(|review| review.order_item_id == order_item_id)
        {
            return Err(CommerceError::Conflict("item already reviewed".into()));
        }
        let now = now_ms();
        let review = Review {
            id: id("rev"),
            product_id,
            order_item_id: order_item_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            rating,
            content: content.trim().to_string(),
            images,
            status: "pending".into(),
            reply: None,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        state.reviews.insert(review.id.clone(), review.clone());
        Ok(review)
    }

    async fn list_reviews(
        &self,
        tenant_id: Option<&str>,
        product_id: Option<&str>,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> CommerceResult<Vec<Review>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<Review> = state
            .reviews
            .values()
            .filter(|review| {
                tenant_id
                    .map(|tenant| review.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|review| {
                product_id
                    .map(|product| review.product_id == product)
                    .unwrap_or(true)
            })
            .filter(|review| status.map(|status| review.status == status).unwrap_or(true))
            .cloned()
            .collect();
        rows.sort_by_key(|review| std::cmp::Reverse(review.created_at_unix_ms));
        let offset = offset.max(0) as usize;
        let limit = if limit <= 0 {
            usize::MAX
        } else {
            limit as usize
        };
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn moderate_review(
        &self,
        review_id: &str,
        status: &str,
        reply: Option<&str>,
    ) -> CommerceResult<Review> {
        if !matches!(status, "approved" | "rejected") {
            return Err(CommerceError::Invalid("invalid review status".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let review = state
            .reviews
            .get_mut(review_id)
            .ok_or(CommerceError::NotFound)?;
        review.status = status.to_string();
        if let Some(reply) = reply {
            review.reply = Some(reply.trim().to_string());
        }
        review.updated_at_unix_ms = now_ms();
        Ok(review.clone())
    }

    async fn request_invoice(
        &self,
        tenant_id: &str,
        member_id: &str,
        order_id: &str,
        kind: &str,
        title: &str,
        tax_no: Option<&str>,
        email: Option<&str>,
    ) -> CommerceResult<InvoiceRequest> {
        if !matches!(kind, "personal" | "company") || title.trim().is_empty() {
            return Err(CommerceError::Invalid("invalid invoice request".into()));
        }
        if kind == "company" && tax_no.map(str::trim).unwrap_or("").is_empty() {
            return Err(CommerceError::Invalid(
                "company invoices need a tax number".into(),
            ));
        }
        let mut state = self.state.lock().expect("commerce");
        let order = state
            .orders
            .get(order_id)
            .ok_or(CommerceError::NotFound)?
            .order
            .clone();
        if order.tenant_id.as_deref() != Some(tenant_id) || order.buyer_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if !matches!(order.status.as_str(), "paid" | "shipped" | "completed") {
            return Err(CommerceError::Conflict(
                "invoice requires a paid order".into(),
            ));
        }
        if state
            .invoices
            .values()
            .any(|invoice| invoice.order_id == order_id)
        {
            return Err(CommerceError::Conflict("invoice already requested".into()));
        }
        let now = now_ms();
        let invoice = InvoiceRequest {
            id: id("invr"),
            order_id: order_id.to_string(),
            tenant_id: tenant_id.to_string(),
            member_id: member_id.to_string(),
            kind: kind.to_string(),
            title: title.trim().to_string(),
            tax_no: tax_no
                .map(|value| value.trim().to_string())
                .filter(|v| !v.is_empty()),
            email: email
                .map(|value| value.trim().to_string())
                .filter(|v| !v.is_empty()),
            status: "requested".into(),
            invoice_url: None,
            note: None,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        state.invoices.insert(invoice.id.clone(), invoice.clone());
        Ok(invoice)
    }

    async fn list_invoices(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<InvoiceRequest>> {
        let state = self.state.lock().expect("commerce");
        let mut rows: Vec<InvoiceRequest> = state
            .invoices
            .values()
            .filter(|invoice| {
                tenant_id
                    .map(|tenant| invoice.tenant_id == tenant)
                    .unwrap_or(true)
            })
            .filter(|invoice| {
                member_id
                    .map(|member| invoice.member_id == member)
                    .unwrap_or(true)
            })
            .filter(|invoice| {
                status
                    .map(|status| invoice.status == status)
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|invoice| std::cmp::Reverse(invoice.created_at_unix_ms));
        Ok(rows)
    }

    async fn decide_invoice(
        &self,
        invoice_id: &str,
        status: &str,
        invoice_url: Option<&str>,
        note: Option<&str>,
    ) -> CommerceResult<InvoiceRequest> {
        if !matches!(status, "issued" | "rejected") {
            return Err(CommerceError::Invalid("invalid invoice status".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        let invoice = state
            .invoices
            .get_mut(invoice_id)
            .ok_or(CommerceError::NotFound)?;
        invoice.status = status.to_string();
        invoice.invoice_url = invoice_url.map(str::to_string);
        invoice.note = note.map(str::to_string);
        invoice.updated_at_unix_ms = now_ms();
        Ok(invoice.clone())
    }

    async fn merchant_ledger(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MerchantLedgerEntry>> {
        let state = self.state.lock().expect("commerce");
        let mut out: Vec<_> = state
            .ledger
            .iter()
            .filter(|e| {
                e.merchant_id == merchant_id
                    && tenant_id
                        .map(|t| e.tenant_id.as_deref() == Some(t))
                        .unwrap_or(true)
            })
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix_ms));
        Ok(out)
    }

    async fn merchant_balance(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Money> {
        let state = self.state.lock().expect("commerce");
        Ok(state
            .ledger
            .iter()
            .filter(|e| {
                e.merchant_id == merchant_id
                    && !e.settled
                    && tenant_id
                        .map(|t| e.tenant_id.as_deref() == Some(t))
                        .unwrap_or(true)
            })
            .map(|e| e.amount_cents)
            .sum())
    }

    async fn settle_merchant(
        &self,
        merchant_id: &str,
        period_start: &str,
        period_end: &str,
        actor: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Settlement> {
        if period_start.trim().is_empty()
            || period_end.trim().is_empty()
            || period_end < period_start
        {
            return Err(CommerceError::Invalid("invalid settlement period".into()));
        }
        let mut state = self.state.lock().expect("commerce");
        if state.settlements.iter().any(|s| {
            s.merchant_id == merchant_id
                && s.tenant_id.as_deref() == tenant_id
                && s.period_start == period_start
                && s.period_end == period_end
        }) {
            return Err(CommerceError::Conflict(
                "settlement window already exists".into(),
            ));
        }
        let rows: Vec<usize> = state
            .ledger
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.merchant_id == merchant_id
                    && !e.settled
                    && tenant_id
                        .map(|t| e.tenant_id.as_deref() == Some(t))
                        .unwrap_or(true)
                    && {
                        let day = day_key(e.created_at_unix_ms);
                        day.as_str() >= period_start && day.as_str() <= period_end
                    }
            })
            .map(|(i, _)| i)
            .collect();
        if rows.is_empty() {
            return Err(CommerceError::Conflict("no unsettled balance".into()));
        }
        let mut gross = 0i64;
        let mut commission = 0i64;
        let mut refunds = 0i64;
        let mut net = 0i64;
        for index in &rows {
            let entry = &state.ledger[*index];
            net += entry.amount_cents;
            match entry.kind.as_str() {
                "order_paid" => gross += entry.amount_cents,
                "commission" => commission += -entry.amount_cents,
                "refund" => refunds += -entry.amount_cents,
                "commission_refund" => commission -= entry.amount_cents,
                _ => {}
            }
        }
        let settlement = Settlement {
            id: id("stl"),
            merchant_id: merchant_id.into(),
            tenant_id: tenant_id.map(str::to_string),
            period_start: period_start.into(),
            period_end: period_end.into(),
            gross_cents: gross,
            commission_cents: commission,
            refund_cents: refunds,
            net_cents: net,
            status: "pending".into(),
            created_at_unix_ms: now_ms(),
            paid_at_unix_ms: None,
        };
        for index in rows {
            state.ledger[index].settled = true;
            state.ledger[index].settlement_id = Some(settlement.id.clone());
        }
        state.settlements.push(settlement.clone());
        let _ = actor;
        Ok(settlement)
    }

    async fn list_settlements(
        &self,
        merchant_id: Option<&str>,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<Settlement>> {
        let state = self.state.lock().expect("commerce");
        let mut out: Vec<_> = state
            .settlements
            .iter()
            .filter(|s| merchant_id.map(|m| s.merchant_id == m).unwrap_or(true))
            .filter(|s| {
                tenant_id
                    .map(|t| s.tenant_id.as_deref() == Some(t))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix_ms));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn seed_product(store: &MemoryCommerceStore) -> (String, String) {
        store.ensure_defaults().await.unwrap();
        let now = now_ms();
        let product = Product {
            id: "p1".into(),
            merchant_id: "default".into(),
            brand_id: None,
            freight_template_id: None,
            category_id: Some("default".into()),
            title: "Demo".into(),
            subtitle: None,
            description: None,
            images: Vec::new(),
            status: "on_sale".into(),
            sort: 0,
            sales: 0,
            tax_bps: 0,
            tenant_id: None,
            deleted: false,
            version: 0,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        let sku = Sku {
            id: "s1".into(),
            product_id: "p1".into(),
            merchant_id: "default".into(),
            code: "DEMO".into(),
            spec: json!({"color":"red"}),
            price_cents: 1000,
            compare_at_cents: None,
            cost_cents: None,
            stock: 10,
            reserved: 0,
            status: "active".into(),
            version: 0,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        store
            .upsert_product(product, vec![sku], "test")
            .await
            .unwrap();
        ("p1".into(), "s1".into())
    }

    #[tokio::test]
    async fn order_lifecycle_reserves_paid_ships_refunds() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co1".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 2,
                    }],
                    address: json!({"name":"A"}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap();
        assert_eq!(orders.len(), 1);
        let id = orders[0].order.id.clone();
        assert_eq!(orders[0].order.payable_cents, 2000);
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 8);
        assert_eq!(sku_now.reserved, 2);

        let paid = store
            .mark_paid(PaidOrder {
                order_id: id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 2000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        assert_eq!(paid.order.status, "paid");
        assert_eq!(store.merchant_balance("default", None).await.unwrap(), 2000);

        let shipped = store
            .ship_order(ShipOrder {
                order_id: id.clone(),
                carrier: "SF".into(),
                tracking_no: "T1".into(),
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        assert_eq!(shipped.order.status, "shipped");
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.reserved, 0);

        let refund = store
            .request_refund(RefundRequest {
                order_id: id.clone(),
                order_item_id: Some(shipped.items[0].id.clone()),
                amount_cents: 500,
                quantity: Some(1),
                reason: "damaged".into(),
                actor: Some("buyer".into()),
                buyer_id: Some("buyer".into()),
            })
            .await
            .unwrap();
        let decided = store
            .decide_refund(RefundDecision {
                refund_id: refund.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap();
        assert_eq!(decided.status, "completed");
        let after = store.get_order(&id).await.unwrap().unwrap();
        assert_eq!(after.order.refunded_cents, 500);
        assert_eq!(after.order.payment_status, "partially_refunded");
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 9);
    }

    #[tokio::test]
    async fn checkout_is_idempotent_per_buyer_and_tenant() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let request = |buyer: &str, tenant: Option<&str>| CheckoutRequest {
            checkout_no: "co-idem".into(),
            buyer_id: buyer.into(),
            items: vec![CheckoutLine {
                sku_id: sku.clone(),
                quantity: 1,
            }],
            address: json!({}),
            remark: None,
            tenant_id: tenant.map(str::to_string),
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: None,
        };
        let first = store
            .place_order(request("buyer", Some("t1")), None)
            .await
            .unwrap();
        let replay = store
            .place_order(request("buyer", Some("t1")), None)
            .await
            .unwrap();
        assert_eq!(first[0].order.id, replay[0].order.id);
        let other_buyer = store
            .place_order(request("buyer2", Some("t1")), None)
            .await
            .unwrap();
        assert_ne!(first[0].order.id, other_buyer[0].order.id);
        let other_tenant = store
            .place_order(request("buyer", Some("t2")), None)
            .await
            .unwrap();
        assert_ne!(first[0].order.id, other_tenant[0].order.id);
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 7);
    }

    #[tokio::test]
    async fn duplicate_lines_validate_aggregate_stock_without_mutation() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let err = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-stock".into(),
                    buyer_id: "buyer".into(),
                    items: vec![
                        CheckoutLine {
                            sku_id: sku.clone(),
                            quantity: 6,
                        },
                        CheckoutLine {
                            sku_id: sku,
                            quantity: 6,
                        },
                    ],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 10);
        assert_eq!(sku_now.reserved, 0);
        assert!(store
            .list_orders(OrderFilter::default())
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn multi_merchant_checkout_splits_orders() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_merchant(Merchant {
                id: "m2".into(),
                name: "M2".into(),
                status: "active".into(),
                contact_name: None,
                contact_phone: None,
                commission_bps: 100,
                currency: "CNY".into(),
                tenant_id: None,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            })
            .await
            .unwrap();
        store
            .upsert_product(
                Product {
                    id: "p2".into(),
                    merchant_id: "m2".into(),
                    brand_id: None,
                    freight_template_id: None,
                    category_id: None,
                    title: "Second".into(),
                    subtitle: None,
                    description: None,
                    images: Vec::new(),
                    status: "on_sale".into(),
                    sort: 0,
                    sales: 0,
                    tax_bps: 0,
                    tenant_id: None,
                    deleted: false,
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
                vec![Sku {
                    id: "s2".into(),
                    product_id: "p2".into(),
                    merchant_id: "m2".into(),
                    code: "SECOND".into(),
                    spec: json!({}),
                    price_cents: 300,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 5,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                }],
                "test",
            )
            .await
            .unwrap();
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-split".into(),
                    buyer_id: "buyer".into(),
                    items: vec![
                        CheckoutLine {
                            sku_id: sku,
                            quantity: 1,
                        },
                        CheckoutLine {
                            sku_id: "s2".into(),
                            quantity: 2,
                        },
                    ],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(orders.len(), 2);
        let mut merchants: Vec<_> = orders.iter().map(|o| o.order.merchant_id.clone()).collect();
        merchants.sort();
        assert_eq!(merchants, vec!["default".to_string(), "m2".to_string()]);
        assert_eq!(
            orders.iter().map(|o| o.order.payable_cents).sum::<i64>(),
            1600
        );
    }

    #[tokio::test]
    async fn tenant_cannot_buy_another_tenants_product() {
        let store = MemoryCommerceStore::new();
        store.ensure_defaults().await.unwrap();
        let now = now_ms();
        store
            .upsert_product(
                Product {
                    id: "p-t2".into(),
                    merchant_id: "default".into(),
                    brand_id: None,
                    freight_template_id: None,
                    category_id: None,
                    title: "Tenant two".into(),
                    subtitle: None,
                    description: None,
                    images: Vec::new(),
                    status: "on_sale".into(),
                    sort: 0,
                    sales: 0,
                    tax_bps: 0,
                    tenant_id: Some("t2".into()),
                    deleted: false,
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
                vec![Sku {
                    id: "s-t2".into(),
                    product_id: "p-t2".into(),
                    merchant_id: "default".into(),
                    code: "T2".into(),
                    spec: json!({}),
                    price_cents: 100,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 5,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                }],
                "test",
            )
            .await
            .unwrap();
        let err = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-tenant".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: "s-t2".into(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::NotFound));
    }

    #[tokio::test]
    async fn concurrent_pending_refunds_cannot_exceed_paid_amount() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-refund".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap()
            .remove(0);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 2000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let refund_request = || RefundRequest {
            order_id: order.order.id.clone(),
            order_item_id: None,
            amount_cents: 1500,
            quantity: None,
            reason: "test".into(),
            actor: Some("ops".into()),
            buyer_id: None,
        };
        let first = store.request_refund(refund_request()).await.unwrap();
        let second = store.request_refund(refund_request()).await.unwrap();
        store
            .decide_refund(RefundDecision {
                refund_id: first.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap();
        let err = store
            .decide_refund(RefundDecision {
                refund_id: second.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
    }

    #[tokio::test]
    async fn merchant_ledger_and_settlement_are_tenant_scoped() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        for (tenant, checkout) in [("t1", "co-t1"), ("t2", "co-t2")] {
            let order = store
                .place_order(
                    CheckoutRequest {
                        checkout_no: checkout.into(),
                        buyer_id: "buyer".into(),
                        items: vec![CheckoutLine {
                            sku_id: sku.clone(),
                            quantity: 1,
                        }],
                        address: json!({}),
                        remark: None,
                        tenant_id: Some(tenant.into()),
                        coupon_claim_id: None,
                        points_to_use: 0,
                        promotion: None,
                    },
                    Some("default"),
                )
                .await
                .unwrap()
                .remove(0);
            store
                .mark_paid(PaidOrder {
                    order_id: order.order.id,
                    provider: "manual".into(),
                    channel: None,
                    external_no: None,
                    gateway_attempt_id: None,
                    amount_cents: 1000,
                    actor: Some("ops".into()),
                })
                .await
                .unwrap();
        }
        assert_eq!(
            store.merchant_balance("default", Some("t1")).await.unwrap(),
            1000
        );
        assert_eq!(
            store.merchant_balance("default", Some("t2")).await.unwrap(),
            1000
        );
        assert_eq!(store.merchant_balance("default", None).await.unwrap(), 2000);
        let settlement = store
            .settle_merchant("default", "2026-12-01", "2026-12-31", "ops", Some("t1"))
            .await
            .unwrap();
        assert_eq!(settlement.tenant_id.as_deref(), Some("t1"));
        assert_eq!(
            store.merchant_balance("default", Some("t1")).await.unwrap(),
            0
        );
        assert_eq!(
            store.merchant_balance("default", Some("t2")).await.unwrap(),
            1000
        );
        assert_eq!(
            store
                .list_settlements(None, Some("t2"))
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn return_requests_respect_remaining_quantity_and_decisions() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-return".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap()
            .remove(0);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 2000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let item_id = order.items[0].id.clone();
        let ret = store
            .request_return("t1", "buyer", &item_id, 1, "broken")
            .await
            .unwrap();
        assert!(store
            .request_return("t1", "buyer", &item_id, 2, "too many")
            .await
            .is_err());
        let approved = store
            .decide_return(&ret.id, "approved", Some("ok"), None)
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        assert_eq!(
            store
                .list_returns(Some("t1"), Some("buyer"), Some("approved"))
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn review_and_invoice_require_completed_order_and_are_single_use() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-after".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap()
            .remove(0);
        let order_id = order.order.id.clone();
        let item_id = order.items[0].id.clone();
        store
            .mark_paid(PaidOrder {
                order_id: order_id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 1000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let invoice = store
            .request_invoice("t1", "buyer", &order_id, "personal", "Buyer", None, None)
            .await
            .unwrap();
        assert!(store
            .request_invoice("t1", "buyer", &order_id, "personal", "Buyer", None, None)
            .await
            .is_err());
        let decided = store
            .decide_invoice(&invoice.id, "issued", Some("https://inv/1"), None)
            .await
            .unwrap();
        assert_eq!(decided.status, "issued");

        store
            .ship_order(ShipOrder {
                order_id: order_id.clone(),
                carrier: "SF".into(),
                tracking_no: "T1".into(),
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        store.deliver_order(&order_id, "ops").await.unwrap();
        let review = store
            .create_review("t1", "buyer", &item_id, 5, "great", vec![])
            .await
            .unwrap();
        assert!(store
            .create_review("t1", "buyer", &item_id, 4, "again", vec![])
            .await
            .is_err());
        let approved = store
            .moderate_review(&review.id, "approved", Some("thanks"))
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        assert_eq!(
            store
                .list_reviews(Some("t1"), Some("p1"), Some("approved"), 10, 0)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn flash_sale_price_quota_and_member_limit_are_enforced() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_flash_sale(
                FlashSale {
                    id: String::new(),
                    name: "Flash".into(),
                    starts_at_unix_ms: now.saturating_sub(1000),
                    ends_at_unix_ms: now + 86_400_000,
                    status: "active".into(),
                    tenant_id: None,
                    created_at_unix_ms: 0,
                    updated_at_unix_ms: 0,
                    items: Vec::new(),
                },
                vec![FlashSaleItem {
                    id: String::new(),
                    sale_id: String::new(),
                    sku_id: sku.clone(),
                    price_cents: 500,
                    quota: 2,
                    sold: 0,
                    limit_per_member: 1,
                }],
            )
            .await
            .unwrap();
        let checkout = |buyer: &str, no: &str| CheckoutRequest {
            checkout_no: no.into(),
            buyer_id: buyer.into(),
            items: vec![CheckoutLine {
                sku_id: sku.clone(),
                quantity: 1,
            }],
            address: json!({}),
            remark: None,
            tenant_id: None,
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: None,
        };
        let first = store
            .place_order(checkout("b1", "co-f1"), None)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(first.order.payable_cents, 500);
        assert!(first.items[0].flash_sale_id.is_some());
        assert!(store
            .place_order(checkout("b1", "co-f2"), None)
            .await
            .is_err());
        let second = store
            .place_order(checkout("b2", "co-f3"), None)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(second.order.payable_cents, 500);
        let third = store
            .place_order(checkout("b3", "co-f4"), None)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(third.order.payable_cents, 1000);
        assert!(third.items[0].flash_sale_id.is_none());
    }

    #[tokio::test]
    async fn full_reduction_applies_per_merchant_threshold() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_full_reduction(FullReduction {
                id: String::new(),
                name: "Save 2".into(),
                threshold_cents: 1000,
                discount_cents: 200,
                currency: "CNY".into(),
                starts_at_unix_ms: now.saturating_sub(1000),
                ends_at_unix_ms: now + 86_400_000,
                status: "active".into(),
                tenant_id: None,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-full".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        assert_eq!(order.order.discount_cents, 200);
        assert_eq!(order.order.payable_cents, 1800);
    }

    #[tokio::test]
    async fn coupon_claim_applies_discount_and_is_consumed() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        let coupon = store
            .upsert_coupon(Coupon {
                id: String::new(),
                code: "SAVE5".into(),
                name: "Save 5".into(),
                kind: "fixed".into(),
                value: 500,
                min_spend_cents: 1000,
                max_discount_cents: None,
                starts_at_unix_ms: now.saturating_sub(1000),
                ends_at_unix_ms: now + 86_400_000,
                total_quota: 10,
                per_member_limit: 1,
                used_count: 0,
                status: "active".into(),
                currency: "CNY".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let claim = store.claim_coupon("t1", "buyer", "save5").await.unwrap();
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-coupon".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: Some(claim.claim.id.clone()),
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap();
        assert_eq!(orders[0].order.discount_cents, 500);
        assert_eq!(orders[0].order.payable_cents, 1500);
        let claims = store.list_member_coupons("t1", "buyer").await.unwrap();
        assert_eq!(claims[0].claim.status, "used");
        assert!(store.claim_coupon("t1", "buyer", "SAVE5").await.is_err());
        let _ = coupon;
    }

    #[tokio::test]
    async fn member_level_discount_points_and_growth_close_the_loop() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_member_level(MemberLevel {
                id: String::new(),
                name: "Silver".into(),
                min_growth: 0,
                discount_bps: 1000,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let signin = store.sign_in("t1", "buyer").await.unwrap();
        assert!(signin.points_awarded > 0);
        assert!(store.sign_in("t1", "buyer").await.is_err());
        let account = store.member_account("t1", "buyer").await.unwrap();
        assert_eq!(account.level.as_ref().unwrap().name, "Silver");
        let points = account.account.points;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-club".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: points,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        assert_eq!(order.order.member_discount_cents, 100);
        assert_eq!(order.order.points_discount_cents, points);
        assert_eq!(order.order.payable_cents, 900 - points);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 900 - points,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let after = store.member_account("t1", "buyer").await.unwrap();
        assert_eq!(after.account.growth, (900 - points) / 100);
        assert_eq!(after.account.points, (900 - points) / 100);
        let _ = now;
    }

    #[tokio::test]
    async fn merchant_currency_and_tax_flow_into_order_totals() {
        let store = MemoryCommerceStore::new();
        store.ensure_defaults().await.unwrap();
        let now = now_ms();
        store
            .upsert_merchant(Merchant {
                id: "usd".into(),
                name: "USD".into(),
                status: "active".into(),
                contact_name: None,
                contact_phone: None,
                commission_bps: 0,
                currency: "USD".into(),
                tenant_id: None,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            })
            .await
            .unwrap();
        store
            .upsert_product(
                Product {
                    id: "p-usd".into(),
                    merchant_id: "usd".into(),
                    brand_id: None,
                    freight_template_id: None,
                    category_id: None,
                    title: "USD".into(),
                    subtitle: None,
                    description: None,
                    images: Vec::new(),
                    status: "on_sale".into(),
                    sort: 0,
                    sales: 0,
                    tax_bps: 1000,
                    tenant_id: None,
                    deleted: false,
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
                vec![Sku {
                    id: "s-usd".into(),
                    product_id: "p-usd".into(),
                    merchant_id: "usd".into(),
                    code: "USD".into(),
                    spec: json!({}),
                    price_cents: 1000,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 5,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                }],
                "test",
            )
            .await
            .unwrap();
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-usd".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: "s-usd".into(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        assert_eq!(order.order.total_cents, 1000);
        assert_eq!(order.order.tax_cents, 100);
        assert_eq!(order.order.payable_cents, 1100);
        assert_eq!(order.order.currency, "USD");
        assert_eq!(order.items[0].tax_cents, 100);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id,
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 1100,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        assert_eq!(store.merchant_balance("usd", None).await.unwrap(), 1100);
    }

    #[tokio::test]
    async fn cart_upserts_selection_and_clears_checked_out_lines() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let item = store
            .upsert_cart_item("t1", "buyer", &sku, 2)
            .await
            .unwrap();
        assert_eq!(item.quantity, 2);
        assert!(item.available);
        assert_eq!(store.list_cart("t1", "buyer").await.unwrap().len(), 1);
        assert!(store.list_cart("t2", "buyer").await.unwrap().is_empty());
        store
            .set_cart_selected("t1", "buyer", &sku, false)
            .await
            .unwrap();
        assert!(!store.list_cart("t1", "buyer").await.unwrap()[0].selected);
        store
            .set_cart_selected("t1", "buyer", &sku, true)
            .await
            .unwrap();
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-cart".into(),
                    buyer_id: "buyer".into(),
                    items: store
                        .list_cart("t1", "buyer")
                        .await
                        .unwrap()
                        .into_iter()
                        .filter(|item| item.selected)
                        .map(|item| CheckoutLine {
                            sku_id: item.sku_id,
                            quantity: item.quantity,
                        })
                        .collect(),
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(orders[0].order.payable_cents, 2000);
        store.clear_selected_cart("t1", "buyer").await.unwrap();
        assert!(store.list_cart("t1", "buyer").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn pending_orders_expire_and_release_stock() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-expire".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        let expired = store
            .expire_pending_orders(order.order.created_at_unix_ms + 1)
            .await
            .unwrap();
        assert_eq!(expired, 1);
        let after = store.get_order(&order.order.id).await.unwrap().unwrap();
        assert_eq!(after.order.status, "cancelled");
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 10);
        assert_eq!(sku_now.reserved, 0);
    }

    #[tokio::test]
    async fn list_filters_paginate_and_count() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        for buyer in ["a", "b", "c"] {
            store
                .place_order(
                    CheckoutRequest {
                        checkout_no: format!("co-{buyer}"),
                        buyer_id: buyer.into(),
                        items: vec![CheckoutLine {
                            sku_id: sku.clone(),
                            quantity: 1,
                        }],
                        address: json!({}),
                        remark: None,
                        tenant_id: None,
                        coupon_claim_id: None,
                        points_to_use: 0,
                        promotion: None,
                    },
                    None,
                )
                .await
                .unwrap();
        }
        let filter = OrderFilter {
            limit: Some(2),
            offset: Some(1),
            ..OrderFilter::default()
        };
        assert_eq!(store.count_orders(&filter).await.unwrap(), 3);
        let page = store.list_orders(filter).await.unwrap();
        assert_eq!(page.len(), 2);

        let products = ProductFilter {
            limit: Some(1),
            offset: Some(0),
            ..ProductFilter::default()
        };
        assert_eq!(store.count_products(&products).await.unwrap(), 1);
        assert_eq!(store.list_products(products).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn product_save_cannot_remove_reserved_sku() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-remove".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap();
        let current = store.get_product("p1").await.unwrap().unwrap();
        let product = current.product;
        let err = store
            .upsert_product(
                product,
                vec![Sku {
                    id: "s-new".into(),
                    product_id: "p1".into(),
                    merchant_id: "default".into(),
                    code: "NEW".into(),
                    spec: json!({}),
                    price_cents: 100,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 1,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now_ms(),
                    updated_at_unix_ms: now_ms(),
                }],
                "test",
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
    }

    #[tokio::test]
    async fn single_mode_rejects_foreign_merchant() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_merchant(Merchant {
                id: "m2".into(),
                name: "M2".into(),
                status: "active".into(),
                contact_name: None,
                contact_phone: None,
                commission_bps: 100,
                currency: "CNY".into(),
                tenant_id: None,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            })
            .await
            .unwrap();
        let err = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co2".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("m2"),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Forbidden(_)));
    }

    #[tokio::test]
    async fn group_activity_reaches_success_and_claims_once() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let activity = store
            .upsert_group_activity(GroupActivity {
                id: String::new(),
                name: "Group".into(),
                sku_id: sku.clone(),
                group_price_cents: 800,
                required_members: 2,
                limit_per_member: 1,
                duration_hours: 24,
                starts_at_unix_ms: 0,
                ends_at_unix_ms: 0,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let record = store.start_group("t1", "a", &activity.id).await.unwrap();
        assert_eq!(record.record.status, "in_progress");
        assert_eq!(record.members.len(), 1);
        assert!(store.start_group("t1", "a", &activity.id).await.is_err());
        assert!(store.start_group("t2", "a", &activity.id).await.is_err());
        let record = store
            .join_group("t1", "b", &record.record.id)
            .await
            .unwrap();
        assert_eq!(record.record.status, "success");
        assert_eq!(record.record.user_count, 2);

        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "group-1".into(),
                    buyer_id: "a".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: Some(CheckoutPromotion {
                        kind: "group".into(),
                        source_id: activity.id.clone(),
                        sku_id: sku.clone(),
                        unit_price_cents: activity.group_price_cents,
                        free_shipping: true,
                    }),
                },
                None,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(order.order.payable_cents, 800);
        let view = store
            .claim_group_order(&record.record.id, "a", &order.order.id)
            .await
            .unwrap();
        assert_eq!(
            view.members[0].order_id.as_deref(),
            Some(order.order.id.as_str())
        );
        let retry = store
            .claim_group_order(&record.record.id, "a", &order.order.id)
            .await
            .unwrap();
        assert_eq!(retry.record.id, record.record.id);
        assert!(store
            .claim_group_order(&record.record.id, "c", &order.order.id)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn bargain_help_reduces_to_floor_once_per_helper() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let activity = store
            .upsert_bargain_activity(BargainActivity {
                id: String::new(),
                name: "Bargain".into(),
                sku_id: sku,
                first_price_cents: 300,
                floor_price_cents: 100,
                min_reduce_cents: 100,
                max_reduce_cents: 100,
                help_max_count: 3,
                duration_hours: 24,
                starts_at_unix_ms: 0,
                ends_at_unix_ms: 0,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let record = store.start_bargain("t1", "a", &activity.id).await.unwrap();
        assert_eq!(record.record.current_price_cents, 300);
        assert!(store
            .help_bargain("t1", "a", &record.record.id)
            .await
            .is_err());
        let record = store
            .help_bargain("t1", "b", &record.record.id)
            .await
            .unwrap();
        assert_eq!(record.record.current_price_cents, 200);
        assert_eq!(record.record.help_count, 1);
        let record = store
            .help_bargain("t1", "c", &record.record.id)
            .await
            .unwrap();
        assert_eq!(record.record.current_price_cents, 100);
        assert_eq!(record.record.status, "success");
        assert!(store
            .help_bargain("t1", "d", &record.record.id)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn points_redemption_deducts_points_and_is_limited() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let activity = store
            .upsert_points_activity(PointsActivity {
                id: String::new(),
                name: "Points".into(),
                sku_id: sku,
                points_cost: 100,
                stock: 2,
                total_stock: 2,
                per_member_limit: 1,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        store.sign_in("t1", "a").await.unwrap();
        {
            let mut state = store.state.lock().unwrap();
            state
                .member_accounts
                .get_mut(&("t1".to_string(), "a".to_string()))
                .unwrap()
                .points = 150;
        }
        let order = store
            .redeem_points("t1", "a", &activity.id, "pts-1", json!({}), None)
            .await
            .unwrap();
        assert_eq!(order.order.payable_cents, 0);
        assert_eq!(order.order.status, "paid");
        let account = store.member_account("t1", "a").await.unwrap();
        assert_eq!(account.account.points, 50);
        let activity_now = store
            .list_points_activities()
            .await
            .unwrap()
            .into_iter()
            .find(|row| row.id == activity.id)
            .unwrap();
        assert_eq!(activity_now.stock, 1);
        let retry = store
            .redeem_points("t1", "a", &activity.id, "pts-1", json!({}), None)
            .await
            .unwrap();
        assert_eq!(retry.order.id, order.order.id);
        let account = store.member_account("t1", "a").await.unwrap();
        assert_eq!(account.account.points, 50);
        let existing = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "collide".into(),
                    buyer_id: "b".into(),
                    items: vec![CheckoutLine {
                        sku_id: activity.sku_id.clone(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        store.sign_in("t1", "b").await.unwrap();
        {
            let mut state = store.state.lock().unwrap();
            state
                .member_accounts
                .get_mut(&("t1".to_string(), "b".to_string()))
                .unwrap()
                .points = 150;
        }
        let err = store
            .redeem_points("t1", "b", &activity.id, "collide", json!({}), None)
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
        assert_eq!(
            store
                .get_order(&existing.order.id)
                .await
                .unwrap()
                .unwrap()
                .order
                .status,
            "pending_payment"
        );
        let account = store.member_account("t1", "b").await.unwrap();
        assert_eq!(account.account.points, 150);
        assert!(store
            .redeem_points("t1", "a", &activity.id, "pts-2", json!({}), None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn full_amount_refund_without_item_restocks_and_cancels() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "refund-all".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        let paid = store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: order.order.payable_cents,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let refund = store
            .request_refund(RefundRequest {
                order_id: paid.order.id.clone(),
                order_item_id: None,
                amount_cents: paid.order.paid_cents,
                quantity: None,
                reason: "full refund".into(),
                actor: Some("ops".into()),
                buyer_id: None,
            })
            .await
            .unwrap();
        let decided = store
            .decide_refund(RefundDecision {
                refund_id: refund.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap();
        assert_eq!(decided.status, "completed");
        let after = store.get_order(&paid.order.id).await.unwrap().unwrap();
        assert_eq!(after.order.status, "cancelled");
        assert_eq!(after.order.payment_status, "refunded");
        assert!(after
            .items
            .iter()
            .all(|item| item.refunded_quantity == item.quantity));
        let product = store.get_product("p1").await.unwrap().unwrap();
        assert_eq!(product.skus[0].stock, 10);
        assert_eq!(product.skus[0].reserved, 0);
    }
}
