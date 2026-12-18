use async_trait::async_trait;

use super::*;

#[async_trait]
impl SettlementStore for MemoryCommerceStore {
    async fn sales_report(
        &self,
        tenant_id: Option<&str>,
        from_unix_ms: u64,
        to_unix_ms: u64,
    ) -> CommerceResult<Vec<SalesReportRow>> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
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
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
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
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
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
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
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
        let state_handle = self.scope_state();
        let mut state = state_handle.lock().expect("commerce");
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
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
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
