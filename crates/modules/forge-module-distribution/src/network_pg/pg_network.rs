use super::*;

#[async_trait]
impl ReferralNetwork for PgMemberDistribution {
    async fn team(
        &self,
        tenant_id: &str,
        member_id: &str,
        depth: i32,
    ) -> Result<Vec<Distributor>, ApiError> {
        let depth = depth.clamp(1, 3);
        let mut current = vec![member_id.to_string()];
        let mut out = Vec::new();
        for _ in 0..depth {
            if current.is_empty() {
                break;
            }
            let rows = sqlx::query(
                "SELECT * FROM distribution_member
                 WHERE tenant_id=$1 AND inviter_id = ANY($2)",
            )
            .bind(tenant_id)
            .bind(&current)
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
            let mut next = Vec::new();
            for row in rows {
                let distributor = distributor_from(&row);
                next.push(distributor.member_id.clone());
                out.push(distributor);
            }
            current = next;
        }
        Ok(out)
    }

    async fn distributors(
        &self,
        filter: DistributorFilter,
    ) -> Result<Vec<DistributorAdminView>, ApiError> {
        let member_ids: Option<Vec<String>> = if filter.member_ids.is_empty() {
            None
        } else {
            Some(filter.member_ids.clone())
        };
        let rows = sqlx::query(
            "SELECT m.*, a.frozen_cents, a.available_cents, a.withdrawn_cents, a.version, a.updated_at_unix_ms
             FROM distribution_member m
             LEFT JOIN distribution_account a
               ON a.tenant_id = m.tenant_id AND a.member_id = m.member_id
             WHERE ($1::text IS NULL OR m.tenant_id=$1)
               AND ($2::text IS NULL OR m.status=$2)
               AND (
                 $3::text IS NULL
                 OR m.member_id ILIKE '%' || $3 || '%'
                 OR m.invite_code ILIKE '%' || $3 || '%'
                 OR m.member_id = ANY($5)
               )
             ORDER BY m.joined_at_unix_ms DESC
             LIMIT $4 OFFSET $6",
        )
        .bind(&filter.tenant_id)
        .bind(&filter.status)
        .bind(&filter.query)
        .bind(filter.limit.unwrap_or(50).max(1))
        .bind(&member_ids)
        .bind(filter.offset.unwrap_or(0).max(0))
        .fetch_all(self.pool())
        .await
        .map_err(map_err)?;
        Ok(rows
            .iter()
            .map(|row| {
                let distributor = distributor_from(row);
                let account = DistributionAccount {
                    tenant_id: distributor.tenant_id.clone(),
                    member_id: distributor.member_id.clone(),
                    frozen_cents: row.get::<Option<i64>, _>("frozen_cents").unwrap_or(0),
                    available_cents: row.get::<Option<i64>, _>("available_cents").unwrap_or(0),
                    withdrawn_cents: row.get::<Option<i64>, _>("withdrawn_cents").unwrap_or(0),
                    version: row.get::<Option<i64>, _>("version").unwrap_or(0) as u64,
                    updated_at_unix_ms: row.get::<Option<i64>, _>("updated_at_unix_ms").unwrap_or(0)
                        as u64,
                };
                DistributorAdminView {
                    distributor,
                    account,
                }
            })
            .collect())
    }
}
