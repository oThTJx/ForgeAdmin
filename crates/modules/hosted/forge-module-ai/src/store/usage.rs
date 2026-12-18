use super::*;

impl ControlPlaneStore {
    pub async fn list_invocations(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        status: Option<&str>,
        operation: Option<&str>,
        from_unix_ms: Option<i64>,
        to_unix_ms: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> StoreResult<(Vec<Value>, i64)> {
        let limit = limit.clamp(1, 500);
        let offset = offset.max(0);
        let (total,): (i64,) = sqlx::query_as(
            r#"SELECT COUNT(*)::bigint
               FROM forge_ai_invocation
               WHERE ($1::text IS NULL OR route = $1)
                 AND ($2::text IS NULL OR tenant_id = $2)
                 AND ($3::text IS NULL OR status = $3)
                 AND ($4::text IS NULL OR operation = $4)
                 AND ($5::bigint IS NULL OR created_at_unix_ms >= $5)
                 AND ($6::bigint IS NULL OR created_at_unix_ms <= $6)"#,
        )
        .bind(route)
        .bind(tenant_id)
        .bind(status)
        .bind(operation)
        .bind(from_unix_ms)
        .bind(to_unix_ms)
        .fetch_one(self.db.pool())
        .await
        .map_err(map_db)?;
        let rows = sqlx::query(
            r#"SELECT invocation_id, request_id, route, operation, control_plane_version,
                      route_version, prompt_snapshot, tenant_id, status, error_code,
                      cost_micros, finish_reason, input_tokens, output_tokens, media_units,
                      created_at_unix_ms, finished_at_unix_ms,
                      to_char(to_timestamp(created_at_unix_ms/1000.0) AT TIME ZONE 'UTC',
                              'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at
               FROM forge_ai_invocation
               WHERE ($1::text IS NULL OR route = $1)
                 AND ($2::text IS NULL OR tenant_id = $2)
                 AND ($3::text IS NULL OR status = $3)
                 AND ($4::text IS NULL OR operation = $4)
                 AND ($5::bigint IS NULL OR created_at_unix_ms >= $5)
                 AND ($6::bigint IS NULL OR created_at_unix_ms <= $6)
               ORDER BY created_at_unix_ms DESC
               LIMIT $7 OFFSET $8"#,
        )
        .bind(route)
        .bind(tenant_id)
        .bind(status)
        .bind(operation)
        .bind(from_unix_ms)
        .bind(to_unix_ms)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let invocation_id: String = row.get("invocation_id");
            let attempts = sqlx::query(
                r#"SELECT attempt_index, deployment_id, credential_id, admission_scope,
                          admission_decision, rate_delayed_ms, status, error_code,
                          latency_ms, outcome_unknown
                   FROM forge_ai_attempt
                   WHERE invocation_id=$1
                   ORDER BY attempt_index"#,
            )
            .bind(&invocation_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
            let attempt_items: Vec<Value> = attempts
                .into_iter()
                .map(|a| {
                    serde_json::json!({
                        "index": a.get::<i32, _>("attempt_index"),
                        "deployment_id": a.get::<String, _>("deployment_id"),
                        "credential_id": a.get::<Option<String>, _>("credential_id"),
                        "admission_scope": a.get::<String, _>("admission_scope"),
                        "admission_decision": a.get::<String, _>("admission_decision"),
                        "rate_delayed_ms": a.get::<i64, _>("rate_delayed_ms"),
                        "status": a.get::<String, _>("status"),
                        "error_code": a.get::<Option<String>, _>("error_code"),
                        "latency_ms": a.get::<i64, _>("latency_ms"),
                        "outcome_unknown": a.get::<bool, _>("outcome_unknown"),
                    })
                })
                .collect();
            // Prefer the terminal success attempt (ok/accepted/completed); else latest.
            let reported = attempt_items
                .iter()
                .rev()
                .find(|a| {
                    matches!(
                        a.get("status").and_then(|v| v.as_str()),
                        Some("ok" | "accepted" | "completed")
                    )
                })
                .or_else(|| attempt_items.last())
                .cloned();
            items.push(serde_json::json!({
                "id": invocation_id,
                "request_id": row.get::<String, _>("request_id"),
                "route": row.get::<String, _>("route"),
                "operation": row.get::<String, _>("operation"),
                "control_plane_version": row.get::<i64, _>("control_plane_version"),
                "route_version": row.get::<i64, _>("route_version"),
                "prompt_snapshot": row.get::<Value, _>("prompt_snapshot"),
                "tenant_id": row.get::<Option<String>, _>("tenant_id"),
                "status": row.get::<String, _>("status"),
                "error_code": row.get::<Option<String>, _>("error_code"),
                "cost_micros": row.get::<i64, _>("cost_micros"),
                "finish_reason": row.get::<Option<String>, _>("finish_reason"),
                "created_at": row.get::<Option<String>, _>("created_at").unwrap_or_default(),
                "created_at_unix_ms": row.get::<i64, _>("created_at_unix_ms"),
                "finished_at_unix_ms": row.get::<Option<i64>, _>("finished_at_unix_ms"),
                "deployment_id": reported.as_ref().and_then(|p| p.get("deployment_id").cloned()),
                "latency_ms": reported.as_ref().and_then(|p| p.get("latency_ms").cloned()),
                "admission_decision": reported.as_ref().and_then(|p| p.get("admission_decision").cloned()),
                "rate_delayed_ms": reported.as_ref().and_then(|p| p.get("rate_delayed_ms").cloned()),
                "outcome_unknown": attempt_items.iter().any(|a| a.get("outcome_unknown").and_then(|v| v.as_bool()).unwrap_or(false))
                    || row.get::<String, _>("status") == "outcome_unknown",
                "attempts": attempt_items,
                "usage": {
                    "input_tokens": row.get::<i64, _>("input_tokens"),
                    "output_tokens": row.get::<i64, _>("output_tokens"),
                    "media_units": row.get::<i64, _>("media_units"),
                    "cost_micros": row.get::<i64, _>("cost_micros"),
                },
            }));
        }
        Ok((items, total))
    }

    /// Finished-invocation error counts by UTC day.
    /// Errors are terminal statuses the gateway writes on failure paths only.
    async fn error_counts_by_day(
        &self,
        from_day: &str,
        to_day: &str,
    ) -> StoreResult<BTreeMap<String, u64>> {
        let from_ms = parse_day_start_ms(from_day)
            .ok_or_else(|| AiError::invalid_request(format!("invalid from_day `{from_day}`")))?;
        let to_ms = parse_day_end_ms(to_day)
            .ok_or_else(|| AiError::invalid_request(format!("invalid to_day `{to_day}`")))?;
        let rows = sqlx::query(
            r#"SELECT to_char(
                      to_timestamp(created_at_unix_ms/1000.0) AT TIME ZONE 'UTC',
                      'YYYY-MM-DD'
                    ) AS day,
                    COUNT(*)::bigint AS errors
               FROM forge_ai_invocation
               WHERE finished_at_unix_ms IS NOT NULL
                 AND status IN ('failed', 'outcome_unknown')
                 AND created_at_unix_ms >= $1
                 AND created_at_unix_ms <= $2
               GROUP BY 1"#,
        )
        .bind(from_ms)
        .bind(to_ms)
        .fetch_all(self.db.pool())
        .await
        .map_err(map_db)?;
        let mut out = BTreeMap::new();
        for row in rows {
            let day: String = row.get("day");
            out.insert(day, row.get::<i64, _>("errors").max(0) as u64);
        }
        Ok(out)
    }

    fn summarize_window_from_days(
        from_day: &str,
        to_day: &str,
        by_day: &BTreeMap<String, UsageDayTotals>,
        errors_by_day: &BTreeMap<String, u64>,
        source: &'static str,
    ) -> CostWindow {
        let mut totals = UsageDayTotals::default();
        let mut errors = 0_u64;
        let mut day = from_day.to_string();
        loop {
            if let Some(row) = by_day.get(&day) {
                totals.invocations = totals.invocations.saturating_add(row.invocations);
                totals.input_tokens = totals.input_tokens.saturating_add(row.input_tokens);
                totals.output_tokens = totals.output_tokens.saturating_add(row.output_tokens);
                totals.cost_micros = totals.cost_micros.saturating_add(row.cost_micros);
                totals.media_units = totals.media_units.saturating_add(row.media_units);
            }
            errors = errors.saturating_add(*errors_by_day.get(&day).unwrap_or(&0));
            if day.as_str() >= to_day {
                break;
            }
            day = match shift_utc_day(&day, 1) {
                Some(next) => next,
                None => break,
            };
        }
        let invocations = totals.invocations;
        CostWindow {
            from_day: from_day.to_string(),
            to_day: to_day.to_string(),
            invocations,
            errors,
            error_bps: if invocations == 0 {
                0
            } else {
                (errors as u128 * 10_000 / invocations as u128) as u64
            },
            cost_micros: totals.cost_micros,
            input_tokens: totals.input_tokens,
            output_tokens: totals.output_tokens,
            media_units: totals.media_units,
            source,
        }
    }

    /// Operator cost snapshots: closed days via daily rollup (fallback ledger),
    /// today via invocation ledger — same split as `list_usage`.
    pub async fn cost_windows(&self) -> StoreResult<CostWindows> {
        let today = utc_today_yyyy_mm_dd();
        let d7 = shift_utc_day(&today, -6).unwrap_or_else(|| today.clone());
        let d30 = shift_utc_day(&today, -29).unwrap_or_else(|| today.clone());
        let mtd = month_start_day(&today).unwrap_or_else(|| today.clone());
        let span_from = [&d30, &mtd, &d7, &today]
            .into_iter()
            .min()
            .map(|s| (*s).clone())
            .unwrap_or_else(|| today.clone());

        let (items, source) = self
            .list_usage(
                None,
                None,
                "day",
                Some(span_from.as_str()),
                Some(today.as_str()),
            )
            .await?;
        let mut by_day: BTreeMap<String, UsageDayTotals> = BTreeMap::new();
        for item in items {
            let day = item
                .get("bucket")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if day.is_empty() {
                continue;
            }
            let entry = by_day.entry(day).or_default();
            entry.invocations = entry
                .invocations
                .saturating_add(json_u64(item.get("invocations")));
            entry.input_tokens = entry
                .input_tokens
                .saturating_add(json_u64(item.get("input_tokens")));
            entry.output_tokens = entry
                .output_tokens
                .saturating_add(json_u64(item.get("output_tokens")));
            entry.cost_micros = entry
                .cost_micros
                .saturating_add(json_u64(item.get("cost_micros")));
            entry.media_units = entry
                .media_units
                .saturating_add(json_u64(item.get("media_units")));
        }
        let errors_by_day = self
            .error_counts_by_day(span_from.as_str(), today.as_str())
            .await?;

        Ok(CostWindows {
            today: Self::summarize_window_from_days(
                &today,
                &today,
                &by_day,
                &errors_by_day,
                source,
            ),
            d7: Self::summarize_window_from_days(&d7, &today, &by_day, &errors_by_day, source),
            d30: Self::summarize_window_from_days(&d30, &today, &by_day, &errors_by_day, source),
            mtd: Self::summarize_window_from_days(&mtd, &today, &by_day, &errors_by_day, source),
        })
    }

    pub async fn list_usage(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> StoreResult<(Vec<Value>, &'static str)> {
        let today = utc_today_yyyy_mm_dd();
        let yesterday = previous_utc_day(&today).unwrap_or_else(|| today.clone());
        let tenant_key = tenant_id.map(|t| tenant_key(Some(t)));

        let closed_to = match to_day {
            Some(t) if t < today.as_str() => t.to_string(),
            _ => yesterday.clone(),
        };
        let include_closed = from_day
            .map(|f| f.as_bytes() <= closed_to.as_bytes())
            .unwrap_or(true)
            && closed_to.as_str() < today.as_str();
        let include_live = to_day
            .map(|t| t.as_bytes() >= today.as_bytes())
            .unwrap_or(true)
            && from_day
                .map(|f| f.as_bytes() <= today.as_bytes())
                .unwrap_or(true);

        let mut closed = Vec::new();
        let mut closed_from_invocation = false;
        if include_closed {
            closed = self
                .aggregate_usage_daily(
                    route,
                    tenant_key.as_deref(),
                    group_by,
                    from_day,
                    Some(closed_to.as_str()),
                )
                .await?;
            // Before rollup runs (or when the job is down), closed days must not go blank.
            if closed.is_empty() {
                closed = self
                    .aggregate_usage_invocations(
                        route,
                        tenant_id,
                        group_by,
                        from_day,
                        Some(closed_to.as_str()),
                    )
                    .await?;
                closed_from_invocation = true;
            }
        }
        let mut live = Vec::new();
        if include_live {
            live = self
                .aggregate_usage_invocations(
                    route,
                    tenant_id,
                    group_by,
                    Some(today.as_str()),
                    Some(today.as_str()),
                )
                .await?;
        }

        let source = match (closed.is_empty(), live.is_empty(), closed_from_invocation) {
            (false, false, _) => "mixed",
            (false, true, true) => "invocation",
            (false, true, false) => "daily_rollup",
            (true, false, _) => "invocation",
            (true, true, _) => {
                if include_closed && !include_live && !closed_from_invocation {
                    "daily_rollup"
                } else if (include_live && !include_closed) || closed_from_invocation {
                    "invocation"
                } else {
                    "mixed"
                }
            }
        };

        Ok((merge_usage_buckets(closed, live), source))
    }

    async fn aggregate_usage_daily(
        &self,
        route: Option<&str>,
        tenant_key: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> StoreResult<Vec<Value>> {
        let key_expr = match group_by {
            "route" => "d.route",
            "model" => "d.deployment_id",
            "provider" => {
                "COALESCE((SELECT m.connection_id FROM forge_ai_model_deployment m WHERE m.id = d.deployment_id), d.deployment_id)"
            }
            _ => "d.day::text",
        };
        let sql = format!(
            r#"SELECT {key_expr} AS bucket,
                      COALESCE(SUM(d.invocations),0)::bigint AS invocations,
                      COALESCE(SUM(d.errors),0)::bigint AS errors,
                      COALESCE(SUM(d.input_tokens),0)::bigint AS input_tokens,
                      COALESCE(SUM(d.output_tokens),0)::bigint AS output_tokens,
                      COALESCE(SUM(d.cost_micros),0)::bigint AS cost_micros,
                      COALESCE(SUM(d.media_units),0)::bigint AS media_units
               FROM forge_ai_usage_daily d
               WHERE ($1::text IS NULL OR d.route = $1)
                 AND ($2::text IS NULL OR d.tenant_key = $2)
                 AND ($3::text IS NULL OR d.day >= $3::date)
                 AND ($4::text IS NULL OR d.day <= $4::date)
               GROUP BY 1
               ORDER BY 1 DESC
               LIMIT 500"#
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(route)
            .bind(tenant_key)
            .bind(from_day)
            .bind(to_day)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                serde_json::json!({
                    "bucket": row.get::<Option<String>, _>("bucket"),
                    "group_by": group_by,
                    "invocations": row.get::<i64, _>("invocations"),
                    "errors": row.get::<i64, _>("errors"),
                    "input_tokens": row.get::<i64, _>("input_tokens"),
                    "output_tokens": row.get::<i64, _>("output_tokens"),
                    "cost_micros": row.get::<i64, _>("cost_micros"),
                    "media_units": row.get::<i64, _>("media_units"),
                })
            })
            .collect())
    }

    async fn aggregate_usage_invocations(
        &self,
        route: Option<&str>,
        tenant_id: Option<&str>,
        group_by: &str,
        from_day: Option<&str>,
        to_day: Option<&str>,
    ) -> StoreResult<Vec<Value>> {
        // Prefer a successful/accepted attempt; otherwise the latest attempt; '' if none.
        let attributed_deployment = "COALESCE((
                SELECT a.deployment_id
                FROM forge_ai_attempt a
                WHERE a.invocation_id = i.invocation_id
                ORDER BY
                  CASE WHEN a.status IN ('ok', 'accepted', 'completed') THEN 0 ELSE 1 END,
                  a.attempt_index DESC
                LIMIT 1
            ), '')";
        let key_expr = match group_by {
            "route" => "i.route".to_string(),
            "model" => attributed_deployment.to_string(),
            "provider" => format!(
                "COALESCE((
                    SELECT m.connection_id
                    FROM forge_ai_model_deployment m
                    WHERE m.id = ({attributed_deployment})
                ), ({attributed_deployment}))"
            ),
            _ => "to_char(to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC', 'YYYY-MM-DD')"
                .to_string(),
        };
        let sql = format!(
            r#"SELECT {key_expr} AS bucket,
                      COUNT(*)::bigint AS invocations,
                      COUNT(*) FILTER (
                        WHERE i.status IN ('failed', 'outcome_unknown')
                      )::bigint AS errors,
                      COALESCE(SUM(i.input_tokens),0)::bigint AS input_tokens,
                      COALESCE(SUM(i.output_tokens),0)::bigint AS output_tokens,
                      COALESCE(SUM(i.cost_micros),0)::bigint AS cost_micros,
                      COALESCE(SUM(i.media_units),0)::bigint AS media_units
               FROM forge_ai_invocation i
               WHERE i.finished_at_unix_ms IS NOT NULL
                 AND ($1::text IS NULL OR i.route = $1)
                 AND ($2::text IS NULL OR i.tenant_id = $2)
                 AND ($3::bigint IS NULL OR i.created_at_unix_ms >= $3)
                 AND ($4::bigint IS NULL OR i.created_at_unix_ms <= $4)
               GROUP BY 1
               ORDER BY 1 DESC
               LIMIT 500"#
        );
        let from_ms = from_day.and_then(parse_day_start_ms);
        let to_ms = to_day.and_then(parse_day_end_ms);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(route)
            .bind(tenant_id)
            .bind(from_ms)
            .bind(to_ms)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_db)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                serde_json::json!({
                    "bucket": row.get::<Option<String>, _>("bucket"),
                    "group_by": group_by,
                    "invocations": row.get::<i64, _>("invocations"),
                    "errors": row.get::<i64, _>("errors"),
                    "input_tokens": row.get::<i64, _>("input_tokens"),
                    "output_tokens": row.get::<i64, _>("output_tokens"),
                    "cost_micros": row.get::<i64, _>("cost_micros"),
                    "media_units": row.get::<i64, _>("media_units"),
                })
            })
            .collect())
    }

    /// Idempotent closed-day rollup into `forge_ai_usage_daily` through `through_day` (inclusive).
    ///
    /// Recomputes from `max(existing daily day) - 1` (or epoch on first run) through `through_day`
    /// so late finishes are corrected without rescanning the full history every night.
    pub async fn rollup_usage_daily(&self, through_day: &str) -> StoreResult<u64> {
        let result = sqlx::query(
            r#"
            INSERT INTO forge_ai_usage_daily AS d
                (day, tenant_key, route, deployment_id, tenant_product_id, invocations, errors, input_tokens, output_tokens, cost_micros, media_units)
            SELECT
                (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date AS day,
                COALESCE(i.tenant_id, '') AS tenant_key,
                i.route,
                COALESCE(a.deployment_id, ''),
                i.tenant_product_id,
                COUNT(*)::bigint,
                COUNT(*) FILTER (
                  WHERE i.status IN ('failed', 'outcome_unknown')
                )::bigint,
                COALESCE(SUM(i.input_tokens),0)::bigint,
                COALESCE(SUM(i.output_tokens),0)::bigint,
                COALESCE(SUM(i.cost_micros),0)::bigint,
                COALESCE(SUM(i.media_units),0)::bigint
            FROM forge_ai_invocation i
            LEFT JOIN LATERAL (
                SELECT deployment_id
                FROM forge_ai_attempt a
                WHERE a.invocation_id = i.invocation_id
                ORDER BY
                  CASE WHEN a.status IN ('ok', 'accepted', 'completed') THEN 0 ELSE 1 END,
                  a.attempt_index DESC
                LIMIT 1
            ) a ON true
            WHERE i.finished_at_unix_ms IS NOT NULL
              AND (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date <= $1::date
              AND (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date
                    < (CURRENT_TIMESTAMP AT TIME ZONE 'UTC')::date
              AND (to_timestamp(i.created_at_unix_ms/1000.0) AT TIME ZONE 'UTC')::date
                    >= COALESCE(
                         (SELECT MAX(day) - 1 FROM forge_ai_usage_daily),
                         DATE '1970-01-01'
                       )
            GROUP BY 1, 2, 3, 4, 5
            ON CONFLICT (day, tenant_key, route, deployment_id, tenant_product_id) DO UPDATE SET
                invocations = EXCLUDED.invocations,
                errors = EXCLUDED.errors,
                input_tokens = EXCLUDED.input_tokens,
                output_tokens = EXCLUDED.output_tokens,
                cost_micros = EXCLUDED.cost_micros,
                media_units = EXCLUDED.media_units
            "#,
        )
        .bind(through_day)
        .execute(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(result.rows_affected())
    }
}
