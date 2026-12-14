use async_trait::async_trait;

use super::*;

#[async_trait]
impl SettlementStore for PgCommerceStore {
    async fn sales_report(
        &self,
        tenant_id: Option<&str>,
        from_unix_ms: u64,
        to_unix_ms: u64,
    ) -> CommerceResult<Vec<SalesReportRow>> {
        let rows = sqlx::query(
            "SELECT to_char(to_timestamp(created_at_unix_ms / 1000.0), 'YYYY-MM-DD') AS period,
                    merchant_id, currency,
                    COUNT(*)::bigint AS orders,
                    COALESCE(SUM(payable_cents),0)::bigint AS gross_cents,
                    COALESCE(SUM(paid_cents),0)::bigint AS paid_cents,
                    COALESCE(SUM(refunded_cents),0)::bigint AS refunded_cents
             FROM mall_order
             WHERE created_at_unix_ms >= $1 AND created_at_unix_ms <= $2
               AND status IN ('paid','shipped','completed')
               AND ($3::text IS NULL OR tenant_id=$3)
             GROUP BY 1, 2, 3
             ORDER BY 1 DESC, 2 ASC",
        )
        .bind(from_unix_ms as i64)
        .bind(to_unix_ms as i64)
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| SalesReportRow {
                period: row.get("period"),
                merchant_id: row.get("merchant_id"),
                currency: row.get("currency"),
                orders: row.get("orders"),
                gross_cents: row.get("gross_cents"),
                paid_cents: row.get("paid_cents"),
                refunded_cents: row.get("refunded_cents"),
            })
            .collect())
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
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let order = sqlx::query("SELECT buyer_id, tenant_id, status FROM mall_order WHERE id=$1")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .ok_or(CommerceError::NotFound)?;
        let order_tenant: Option<String> = order.get("tenant_id");
        let buyer_id: String = order.get("buyer_id");
        let status: String = order.get("status");
        if order_tenant.as_deref() != Some(tenant_id) || buyer_id != member_id {
            return Err(CommerceError::NotFound);
        }
        if !matches!(status.as_str(), "paid" | "shipped" | "completed") {
            return Err(CommerceError::Conflict(
                "invoice requires a paid order".into(),
            ));
        }
        let exists = sqlx::query("SELECT 1 FROM mall_invoice_request WHERE order_id=$1")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?
            .is_some();
        if exists {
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
            created_at_unix_ms: now as u64,
            updated_at_unix_ms: now as u64,
        };
        sqlx::query(
            "INSERT INTO mall_invoice_request
             (id,order_id,tenant_id,member_id,kind,title,tax_no,email,status,invoice_url,note,created_at_unix_ms,updated_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'requested',NULL,NULL,$9,$9)",
        )
        .bind(&invoice.id)
        .bind(&invoice.order_id)
        .bind(&invoice.tenant_id)
        .bind(&invoice.member_id)
        .bind(&invoice.kind)
        .bind(&invoice.title)
        .bind(&invoice.tax_no)
        .bind(&invoice.email)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("invoice already requested".into())
            }
            other => map_err(other),
        })?;
        tx.commit().await.map_err(map_err)?;
        Ok(invoice)
    }
    async fn list_invoices(
        &self,
        tenant_id: Option<&str>,
        member_id: Option<&str>,
        status: Option<&str>,
    ) -> CommerceResult<Vec<InvoiceRequest>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_invoice_request
             WHERE ($1::text IS NULL OR tenant_id=$1)
               AND ($2::text IS NULL OR member_id=$2)
               AND ($3::text IS NULL OR status=$3)
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(tenant_id)
        .bind(member_id)
        .bind(status)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(invoice_from).collect())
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
        let row = sqlx::query(
            "UPDATE mall_invoice_request
             SET status=$2, invoice_url=$3, note=$4, updated_at_unix_ms=$5
             WHERE id=$1
             RETURNING *",
        )
        .bind(invoice_id)
        .bind(status)
        .bind(invoice_url)
        .bind(note)
        .bind(now_ms())
        .fetch_optional(self.pool())
        .await
        .map_err(map_err)?
        .ok_or(CommerceError::NotFound)?;
        Ok(invoice_from(&row))
    }
    async fn merchant_ledger(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<MerchantLedgerEntry>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_merchant_ledger
             WHERE merchant_id=$1 AND ($2::text IS NULL OR tenant_id=$2)
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(ledger_from).collect())
    }
    async fn merchant_balance(
        &self,
        merchant_id: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Money> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(amount_cents),0) AS balance
             FROM mall_merchant_ledger
             WHERE merchant_id=$1 AND settled=FALSE
               AND ($2::text IS NULL OR tenant_id=$2)",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_one(self.pool())
        .await
        .map_err(map_err)?;
        Ok(row.get::<i64, _>("balance"))
    }
    async fn settle_merchant(
        &self,
        merchant_id: &str,
        period_start: &str,
        period_end: &str,
        _actor: &str,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Settlement> {
        if period_start.trim().is_empty()
            || period_end.trim().is_empty()
            || period_end < period_start
        {
            return Err(CommerceError::Invalid("invalid settlement period".into()));
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT * FROM mall_merchant_ledger
             WHERE merchant_id=$1 AND settled=FALSE
               AND ($2::text IS NULL OR tenant_id=$2)
             ORDER BY created_at_unix_ms
             FOR UPDATE",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        if rows.is_empty() {
            return Err(CommerceError::Conflict("no unsettled balance".into()));
        }
        let selected: Vec<&sqlx::postgres::PgRow> = rows
            .iter()
            .filter(|row| {
                let day = day_key(row.get::<i64, _>("created_at_unix_ms"));
                day.as_str() >= period_start && day.as_str() <= period_end
            })
            .collect();
        if selected.is_empty() {
            return Err(CommerceError::Conflict(
                "no unsettled balance in period".into(),
            ));
        }
        let mut gross = 0i64;
        let mut commission = 0i64;
        let mut refunds = 0i64;
        let mut net = 0i64;
        for row in &selected {
            let entry = ledger_from(row);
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
            created_at_unix_ms: now_ms() as u64,
            paid_at_unix_ms: None,
        };
        sqlx::query(
            "INSERT INTO mall_settlement
             (id,merchant_id,tenant_id,period_start,period_end,gross_cents,commission_cents,refund_cents,net_cents,status,created_at_unix_ms,paid_at_unix_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'pending',$10,NULL)",
        )
        .bind(&settlement.id)
        .bind(&settlement.merchant_id)
        .bind(&settlement.tenant_id)
        .bind(&settlement.period_start)
        .bind(&settlement.period_end)
        .bind(settlement.gross_cents)
        .bind(settlement.commission_cents)
        .bind(settlement.refund_cents)
        .bind(settlement.net_cents)
        .bind(settlement.created_at_unix_ms as i64)
        .execute(&mut *tx)
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(db) if db.message().contains("unique") => {
                CommerceError::Conflict("settlement window already exists".into())
            }
            other => map_err(other),
        })?;
        for row in &selected {
            sqlx::query(
                "UPDATE mall_merchant_ledger SET settled=TRUE, settlement_id=$2 WHERE id=$1",
            )
            .bind(row.get::<String, _>("id"))
            .bind(&settlement.id)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
        }
        tx.commit().await.map_err(map_err)?;
        Ok(settlement)
    }
    async fn list_settlements(
        &self,
        merchant_id: Option<&str>,
        tenant_id: Option<&str>,
    ) -> CommerceResult<Vec<Settlement>> {
        let rows = sqlx::query(
            "SELECT * FROM mall_settlement
             WHERE ($1::text IS NULL OR merchant_id=$1)
               AND ($2::text IS NULL OR tenant_id=$2)
             ORDER BY created_at_unix_ms DESC",
        )
        .bind(merchant_id)
        .bind(tenant_id)
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows.iter().map(settlement_from).collect())
    }
}
