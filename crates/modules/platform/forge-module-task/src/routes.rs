//! Task / jobs Admin HTTP routes.

use crate::{JobAdminState, SharedJobAdmin};
use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{require_permission as require_perm, CurrentUser};
use forge_contracts::capability::TenantScope;
use forge_jobs::{
    parse_timezone, CronSchedule, JobActor, JobEnvelope, JobPrincipal, JobRunListQuery,
    JobRunStatus, ScheduleSpec,
};
use forge_web_axum::{
    record_domain_event, record_job_enqueued, set_jobs_backlog, set_oldest_pending_seconds,
    set_schedule_lag_seconds, RouteCatalog, RouterContribution, WebError, DOMAIN_JOB,
};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize)]
struct EnqueueIn {
    name: String,
    payload: Option<Value>,
}

/// Job envelope tenant from the session's effective tenant binding (ADR-031 §7).
/// An invalid bound tenant id fails closed instead of guessing a scope.
fn envelope_tenant(user: &CurrentUser) -> Result<TenantScope, WebError> {
    TenantScope::from_raw(user.tenant.as_tenant_id())
        .map_err(|error| WebError::Internal(format!("invalid tenant binding: {error}")))
}

async fn list_runs(
    user: CurrentUser,
    State(admin): State<SharedJobAdmin>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let status = match params.get("status").map(String::as_str) {
        None | Some("") => None,
        Some(raw) => Some(
            JobRunStatus::parse(raw)
                .ok_or_else(|| WebError::BadRequest(format!("invalid run status: {raw}")))?,
        ),
    };
    let page = forge_admin_runtime::parse_page_request(&params, 50, 200)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let list = admin
        .runs
        .list(JobRunListQuery {
            status,
            name: params.get("name").cloned().filter(|s| !s.is_empty()),
            job_id: params.get("job_id").cloned().filter(|s| !s.is_empty()),
            limit: page.page_size as usize,
            offset: page.offset() as usize,
        })
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    Ok(Json(
        json!({ "data": { "total": list.total, "items": list.items } }),
    ))
}

async fn get_run(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let run = admin
        .runs
        .get(id)
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?
        .ok_or(WebError::NotFound)?;
    Ok(Json(json!({ "data": run })))
}

async fn list_jobs(
    user: CurrentUser,
    State(admin): State<SharedJobAdmin>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let recent = admin.recent.lock().expect("poison").clone();
    let backlog = admin
        .queue
        .stats()
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    set_jobs_backlog(
        backlog.pending,
        backlog.running,
        backlog.retrying,
        backlog.failed,
    );
    if let Ok(oldest) = admin.queue.oldest_pending_age_secs().await {
        set_oldest_pending_seconds(oldest);
    }
    let dead = admin
        .queue
        .dead_letters()
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    let schedules = admin.schedules.list().await.map_err(WebError::Internal)?;
    let scheduler_failures = admin.scheduler_failures.lock().expect("poison").clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    for schedule in &schedules {
        if !schedule.enabled {
            continue;
        }
        let lag = schedule
            .next_fire_at_unix
            .map(|next| now.saturating_sub(next) as f64)
            .unwrap_or(0.0);
        set_schedule_lag_seconds(&schedule.id, lag);
    }
    let schedules_out: Vec<Value> = schedules.into_iter().map(|s| schedule_json(&s)).collect();
    let definitions: Vec<Value> = admin
        .registry
        .definitions()
        .into_iter()
        .map(|d| {
            json!({
                "name": d.name,
                "permission": d.permission,
                "max_attempts": d.max_attempts,
                "retryable": d.retryable,
            })
        })
        .collect();
    Ok(Json(json!({
        "data": {
            "definitions": definitions,
            "schedules": schedules_out,
            "recent": recent,
            "backlog": backlog,
            "scheduler_failures": scheduler_failures,
            "dead_letters": dead.iter().map(|d| json!({
                "envelope": d.envelope,
                "message": d.error,
            })).collect::<Vec<_>>(),
        }
    })))
}

async fn enqueue_job(
    user: CurrentUser,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
    Json(input): Json<EnqueueIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    // Reject unknown job names and per-job permission failures before enqueue.
    let principal = JobPrincipal {
        identity: user.identity.clone(),
        permissions: user.user.permissions.clone(),
    };
    let decision = admin.registry.can_enqueue(&principal, &input.name);
    if !decision.allowed() {
        return Err(WebError::Forbidden(decision.reason_code.into()));
    }
    let attrs = user
        .identity
        .attrs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    // Envelope tenant is authoritative and comes from the session binding, not
    // from the request body (ADR-031 §7).
    let tenant = envelope_tenant(&user)?;
    let envelope = JobEnvelope::new(tenant, input.name, input.payload.unwrap_or(json!({})))
        .with_actor(JobActor {
            user_id: Some(user.user.id.clone()),
            entry: user.identity.entry.as_ref().map(|e| e.0.clone()),
            permissions: user.user.permissions.clone(),
            perm_version: user.user.perm_version,
            attrs,
        });
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.jobs",
        Some(&envelope.id),
        "enqueue",
        None,
        None,
    )
    .await?;
    admin
        .queue
        .enqueue(envelope.clone())
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    record_domain_event(DOMAIN_JOB, "enqueued");
    let job_label = if admin.registry.get(&envelope.name).is_some() {
        envelope.name.as_str()
    } else {
        "unknown"
    };
    record_job_enqueued(job_label);
    {
        let mut g = admin.recent.lock().expect("poison");
        g.insert(0, envelope.clone());
        g.truncate(100);
    }
    Ok(Json(json!({ "data": envelope })))
}

#[derive(Deserialize)]
struct ScheduleWrite {
    id: Option<String>,
    job: String,
    cron: String,
    payload: Option<Value>,
    enabled: Option<bool>,
    timezone: Option<String>,
    priority: Option<i32>,
    misfire_policy: Option<forge_jobs::MisfirePolicy>,
}

fn build_schedule(
    admin: &JobAdminState,
    principal: &JobPrincipal,
    id: String,
    input: ScheduleWrite,
) -> Result<ScheduleSpec, WebError> {
    if admin.registry.get(&input.job).is_none() {
        return Err(WebError::BadRequest("unknown job".into()));
    }
    // A schedule executes later under the system worker identity, so creation
    // must prove the author is allowed to enqueue that job now.
    let decision = admin.registry.can_enqueue(principal, &input.job);
    if !decision.allowed() {
        return Err(WebError::Forbidden(decision.reason_code.into()));
    }
    CronSchedule::parse(&input.cron).map_err(WebError::BadRequest)?;
    let timezone = input
        .timezone
        .unwrap_or_else(|| "UTC".into())
        .trim()
        .to_string();
    parse_timezone(&timezone).map_err(WebError::BadRequest)?;
    let priority = input.priority.unwrap_or(0);
    if !(-1000..=1000).contains(&priority) {
        return Err(WebError::BadRequest(
            "priority must be between -1000 and 1000".into(),
        ));
    }
    let spec = ScheduleSpec {
        id,
        job: input.job,
        cron: input.cron,
        payload: input.payload.unwrap_or_else(|| json!({})),
        enabled: input.enabled.unwrap_or(true),
        timezone,
        priority,
        misfire_policy: input
            .misfire_policy
            .unwrap_or(forge_jobs::MisfirePolicy::CatchUpOnce),
        next_fire_at_unix: None,
        last_fire_at_unix: None,
        last_error: None,
        enqueued_by: Some(JobActor::from_principal(principal)),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    match spec.next_occurrence(now) {
        Ok(Some(_)) => Ok(spec),
        Ok(None) => Err(WebError::BadRequest(
            "cron has no occurrence within 8 years".into(),
        )),
        Err(error) => Err(WebError::BadRequest(error)),
    }
}

fn schedule_json(spec: &ScheduleSpec) -> Value {
    json!({
        "id": spec.id,
        "job": spec.job,
        "cron": spec.cron,
        "payload": spec.payload,
        "enabled": spec.enabled,
        "timezone": spec.timezone,
        "priority": spec.priority,
        "misfire_policy": spec.misfire_policy,
        "next_run_unix": spec.next_fire_at_unix,
        "last_fire_at_unix": spec.last_fire_at_unix,
        "last_error": spec.last_error,
    })
}

/// Preserve server-owned runtime fields when the definition is unchanged.
fn merge_unchanged_runtime(existing: &ScheduleSpec, spec: &mut ScheduleSpec) {
    if existing.cron == spec.cron
        && existing.timezone == spec.timezone
        && existing.enabled == spec.enabled
    {
        spec.next_fire_at_unix = existing.next_fire_at_unix;
        spec.last_fire_at_unix = existing.last_fire_at_unix;
        spec.last_error = existing.last_error.clone();
    }
}

/// PUT with omitted optional fields keeps the existing definition rather than
/// silently resetting priority/misfire/payload to defaults.
fn apply_update_defaults(existing: &ScheduleSpec, input: &mut ScheduleWrite) {
    if input.payload.is_none() {
        input.payload = Some(existing.payload.clone());
    }
    if input.enabled.is_none() {
        input.enabled = Some(existing.enabled);
    }
    if input.timezone.is_none() {
        input.timezone = Some(existing.timezone.clone());
    }
    if input.priority.is_none() {
        input.priority = Some(existing.priority);
    }
    if input.misfire_policy.is_none() {
        input.misfire_policy = Some(existing.misfire_policy);
    }
}

async fn list_schedules(
    user: CurrentUser,
    State(admin): State<SharedJobAdmin>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let rows = admin.schedules.list().await.map_err(WebError::Internal)?;
    let data: Vec<Value> = rows.into_iter().map(|s| schedule_json(&s)).collect();
    let total = data.len();
    Ok(Json(json!({ "data": data, "total": total })))
}

async fn reject_existing_schedule_id(admin: &JobAdminState, id: &str) -> Result<(), WebError> {
    if admin
        .schedules
        .get(id.to_string())
        .await
        .map_err(WebError::Internal)?
        .is_some()
    {
        return Err(WebError::Conflict(format!(
            "schedule id already exists: {id}"
        )));
    }
    Ok(())
}

async fn require_existing_schedule(
    admin: &JobAdminState,
    id: &str,
) -> Result<ScheduleSpec, WebError> {
    admin
        .schedules
        .get(id.to_string())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)
}

async fn create_schedule(
    user: CurrentUser,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
    Json(input): Json<ScheduleWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    let id = input
        .id
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let principal = JobPrincipal {
        identity: user.identity.clone(),
        permissions: user.user.permissions.clone(),
    };
    reject_existing_schedule_id(&admin, &id).await?;
    let spec = build_schedule(&admin, &principal, id, input)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        "save",
        None,
        serde_json::to_value(&spec).ok(),
    )
    .await?;
    let id = spec.id.clone();
    admin
        .schedules
        .save(spec)
        .await
        .map_err(WebError::Internal)?;
    let saved = admin
        .schedules
        .get(id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::Internal("schedule missing after save".into()))?;
    Ok(Json(json!({ "data": saved })))
}

async fn update_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
    Json(input): Json<ScheduleWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    let mut input = input;
    let principal = JobPrincipal {
        identity: user.identity.clone(),
        permissions: user.user.permissions.clone(),
    };
    let existing = require_existing_schedule(&admin, &id).await?;
    apply_update_defaults(&existing, &mut input);
    let mut spec = build_schedule(&admin, &principal, id, input)?;
    merge_unchanged_runtime(&existing, &mut spec);
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        "save",
        None,
        serde_json::to_value(&spec).ok(),
    )
    .await?;
    let id = spec.id.clone();
    admin
        .schedules
        .save(spec)
        .await
        .map_err(WebError::Internal)?;
    let saved = admin
        .schedules
        .get(id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::Internal("schedule missing after save".into()))?;
    Ok(Json(json!({ "data": saved })))
}

async fn delete_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    admin
        .schedules
        .delete(id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

async fn requeue_dead(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    let envelope = admin
        .queue
        .requeue_dead_letter(&id)
        .await
        .map_err(|e| match e {
            forge_jobs::JobError::Denied(code) => WebError::Forbidden(code.into()),
            other => WebError::BadRequest(other.to_string()),
        })?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.jobs",
        Some(&envelope.id),
        "requeue",
        None,
        None,
    )
    .await?;
    {
        let mut g = admin.recent.lock().expect("poison");
        g.insert(0, envelope.clone());
        g.truncate(100);
    }
    Ok(Json(json!({ "data": envelope })))
}

async fn discard_dead(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    admin
        .queue
        .discard_dead_letter(&id)
        .await
        .map_err(|e| match e {
            forge_jobs::JobError::Denied(code) => WebError::Forbidden(code.into()),
            other => WebError::BadRequest(other.to_string()),
        })?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.jobs",
        Some(&id),
        "discard",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn set_schedule_enabled(
    user: CurrentUser,
    id: String,
    admin: SharedJobAdmin,
    audit: SharedAudit,
    enabled: bool,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    let mut spec = admin
        .schedules
        .get(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("schedule not found".into()))?;
    spec.enabled = enabled;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        if enabled { "resume" } else { "pause" },
        None,
        serde_json::to_value(&spec).ok(),
    )
    .await?;
    admin
        .schedules
        .save(spec.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": spec })))
}

async fn pause_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    set_schedule_enabled(user, id, admin, audit, false).await
}

async fn resume_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    set_schedule_enabled(user, id, admin, audit, true).await
}

#[derive(Deserialize)]
struct PreviewIn {
    cron: String,
    timezone: Option<String>,
    /// Unix seconds to start search from (default: now).
    from_unix: Option<u64>,
}

async fn preview_schedule(
    user: CurrentUser,
    Json(input): Json<PreviewIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    CronSchedule::parse(&input.cron).map_err(WebError::BadRequest)?;
    let timezone = input
        .timezone
        .unwrap_or_else(|| "UTC".into())
        .trim()
        .to_string();
    parse_timezone(&timezone).map_err(WebError::BadRequest)?;
    let from = input.from_unix.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    });
    let spec = ScheduleSpec {
        id: "preview".into(),
        job: "preview".into(),
        cron: input.cron,
        payload: json!({}),
        enabled: true,
        timezone,
        priority: 0,
        misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
        next_fire_at_unix: None,
        last_fire_at_unix: None,
        last_error: None,
        enqueued_by: None,
    };
    let next_run_unix = spec.next_occurrence(from).map_err(WebError::BadRequest)?;
    Ok(Json(json!({ "data": { "next_run_unix": next_run_unix } })))
}

async fn run_schedule_now(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    let spec = admin
        .schedules
        .get(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("schedule not found".into()))?;
    if admin.registry.get(&spec.job).is_none() {
        return Err(WebError::BadRequest("unknown job".into()));
    }
    let principal = JobPrincipal {
        identity: user.identity.clone(),
        permissions: user.user.permissions.clone(),
    };
    let decision = admin.registry.can_enqueue(&principal, &spec.job);
    if !decision.allowed() {
        return Err(WebError::Forbidden(decision.reason_code.into()));
    }
    let attrs = user
        .identity
        .attrs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let tenant = envelope_tenant(&user)?;
    let envelope =
        JobEnvelope::new(tenant, spec.job.clone(), spec.payload.clone()).with_actor(JobActor {
            user_id: Some(user.user.id.clone()),
            entry: user.identity.entry.as_ref().map(|e| e.0.clone()),
            permissions: user.user.permissions.clone(),
            perm_version: user.user.perm_version,
            attrs,
        });
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        "run_now",
        None,
        serde_json::to_value(&envelope).ok(),
    )
    .await?;
    admin
        .queue
        .enqueue(envelope.clone())
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    {
        let mut g = admin.recent.lock().expect("poison");
        g.insert(0, envelope.clone());
        g.truncate(100);
    }
    Ok(Json(json!({ "data": envelope })))
}

#[derive(Deserialize)]
struct PurgeIn {
    /// Drop dead letters older than this many seconds (default 30 days).
    older_than_secs: Option<u64>,
}

async fn purge_dead_letters(
    user: CurrentUser,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
    Json(input): Json<PurgeIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    let older = input.older_than_secs.unwrap_or(30 * 24 * 3600);
    let purged = admin
        .queue
        .purge_dead_letters(older)
        .await
        .map_err(|e| match e {
            forge_jobs::JobError::Denied(code) => WebError::Forbidden(code.into()),
            other => WebError::Internal(other.to_string()),
        })?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "task.jobs",
        None,
        "purge_dead",
        None,
        Some(json!({ "older_than_secs": older, "purged": purged })),
    )
    .await?;
    Ok(Json(json!({ "ok": true, "purged": purged })))
}

#[derive(Clone)]
pub struct TaskHttpState {
    pub admin: SharedJobAdmin,
    pub audit: SharedAudit,
}

impl axum::extract::FromRef<TaskHttpState> for SharedJobAdmin {
    fn from_ref(state: &TaskHttpState) -> Self {
        state.admin.clone()
    }
}

impl axum::extract::FromRef<TaskHttpState> for SharedAudit {
    fn from_ref(state: &TaskHttpState) -> Self {
        state.audit.clone()
    }
}

/// Protected task/jobs routes (state already applied).
pub fn protected_routes(state: TaskHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/jobs")
        .route(Method::POST, "/admin/jobs")
        .route(Method::GET, "/admin/jobs/runs")
        .route(Method::GET, "/admin/jobs/runs/{id}")
        .route(Method::POST, "/admin/jobs/dead/{id}/requeue")
        .route(Method::DELETE, "/admin/jobs/dead/{id}")
        .route(Method::POST, "/admin/jobs/dead/purge")
        .route(Method::GET, "/admin/job-schedules")
        .route(Method::POST, "/admin/job-schedules")
        .route(Method::PUT, "/admin/job-schedules/{id}")
        .route(Method::DELETE, "/admin/job-schedules/{id}")
        .route(Method::POST, "/admin/job-schedules/{id}/pause")
        .route(Method::POST, "/admin/job-schedules/{id}/resume")
        .route(Method::POST, "/admin/job-schedules/{id}/run-now")
        .route(Method::POST, "/admin/job-schedules/preview");
    let router = Router::new()
        .route("/admin/jobs", get(list_jobs).post(enqueue_job))
        .route("/admin/jobs/runs", get(list_runs))
        .route("/admin/jobs/runs/{id}", get(get_run))
        .route("/admin/jobs/dead/{id}/requeue", post(requeue_dead))
        .route("/admin/jobs/dead/{id}", delete(discard_dead))
        .route("/admin/jobs/dead/purge", post(purge_dead_letters))
        .route(
            "/admin/job-schedules",
            get(list_schedules).post(create_schedule),
        )
        .route(
            "/admin/job-schedules/{id}",
            put(update_schedule).delete(delete_schedule),
        )
        .route("/admin/job-schedules/{id}/pause", post(pause_schedule))
        .route("/admin/job-schedules/{id}/resume", post(resume_schedule))
        .route("/admin/job-schedules/{id}/run-now", post(run_schedule_now))
        .route("/admin/job-schedules/preview", post(preview_schedule))
        .with_state(state);
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryScheduleStore;
    use forge_jobs::{
        JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobRegistry, MemoryJobQueue,
        MemoryJobRunStore,
    };
    use std::sync::Arc;

    struct Noop;

    impl JobHandler for Noop {
        fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
            Box::pin(async move { Ok(ctx.payload) })
        }
    }

    fn admin() -> JobAdminState {
        let mut registry = JobRegistry::new();
        registry
            .register(
                JobDefinition::new("secure").permission("secure.run"),
                Arc::new(Noop),
            )
            .expect("register");
        JobAdminState::new(
            Arc::new(MemoryJobQueue::new()),
            Arc::new(registry),
            Arc::new(MemoryScheduleStore::new()),
            Arc::new(MemoryJobRunStore::new()),
        )
    }

    fn input(job: &str) -> ScheduleWrite {
        ScheduleWrite {
            id: None,
            job: job.into(),
            cron: "* * * * *".into(),
            payload: None,
            enabled: None,
            timezone: None,
            priority: None,
            misfire_policy: None,
        }
    }

    #[test]
    fn schedule_creation_requires_the_job_permission() {
        let admin = admin();
        let denied = JobPrincipal::new("alice", [] as [&str; 0]);
        assert!(matches!(
            build_schedule(&admin, &denied, "s1".into(), input("secure")),
            Err(WebError::Forbidden(_))
        ));

        let allowed = JobPrincipal::new("alice", ["secure.run"]);
        assert!(
            build_schedule(&admin, &allowed, "s1".into(), input("secure")).is_ok(),
            "authorized creators must still be able to schedule"
        );
    }

    #[test]
    fn unknown_job_and_invalid_cron_are_rejected() {
        let admin = admin();
        let principal = JobPrincipal::new("alice", ["secure.run"]);
        assert!(matches!(
            build_schedule(&admin, &principal, "s1".into(), input("missing")),
            Err(WebError::BadRequest(_))
        ));

        let mut bad = input("secure");
        bad.cron = "not a cron".into();
        assert!(matches!(
            build_schedule(&admin, &principal, "s1".into(), bad),
            Err(WebError::BadRequest(_))
        ));
    }

    #[test]
    fn schedule_json_uses_persisted_next_run() {
        let mut spec = build_schedule(
            &admin(),
            &JobPrincipal::new("alice", ["secure.run"]),
            "s1".into(),
            input("secure"),
        )
        .expect("schedule");
        spec.next_fire_at_unix = Some(123);
        spec.last_error = Some("boom".into());
        let value = schedule_json(&spec);
        assert_eq!(value["next_run_unix"], 123);
        assert_eq!(value["last_error"], "boom");
        assert_eq!(value["priority"], 0);
    }

    #[test]
    fn priority_out_of_range_is_rejected() {
        let admin = admin();
        let principal = JobPrincipal::new("alice", ["secure.run"]);
        let mut bad = input("secure");
        bad.priority = Some(1001);
        assert!(matches!(
            build_schedule(&admin, &principal, "s1".into(), bad),
            Err(WebError::BadRequest(_))
        ));
    }

    #[test]
    fn impossible_cron_is_rejected() {
        let admin = admin();
        let principal = JobPrincipal::new("alice", ["secure.run"]);
        let mut bad = input("secure");
        bad.cron = "0 0 30 2 *".into();
        assert!(matches!(
            build_schedule(&admin, &principal, "s1".into(), bad),
            Err(WebError::BadRequest(_))
        ));
    }

    #[test]
    fn leap_day_cron_is_accepted() {
        let admin = admin();
        let principal = JobPrincipal::new("alice", ["secure.run"]);
        let mut leap = input("secure");
        leap.cron = "0 0 29 2 *".into();
        assert!(build_schedule(&admin, &principal, "s1".into(), leap).is_ok());
    }

    #[test]
    fn update_preserves_next_fire_when_definition_is_unchanged() {
        let mut existing = build_schedule(
            &admin(),
            &JobPrincipal::new("alice", ["secure.run"]),
            "s1".into(),
            input("secure"),
        )
        .expect("existing");
        existing.next_fire_at_unix = Some(123);
        existing.last_error = Some("old".into());
        let mut updated = build_schedule(
            &admin(),
            &JobPrincipal::new("alice", ["secure.run"]),
            "s1".into(),
            input("secure"),
        )
        .expect("updated");
        merge_unchanged_runtime(&existing, &mut updated);
        assert_eq!(updated.next_fire_at_unix, Some(123));
        assert_eq!(updated.last_error.as_deref(), Some("old"));
    }

    #[tokio::test]
    async fn list_runs_returns_total_and_filters_by_name() {
        use forge_jobs::{run_id, JobRun, JobRunStatus};
        let admin = admin();
        let id_a = run_id("j1", 1);
        let id_b = run_id("j2", 1);
        admin
            .runs
            .start(JobRun {
                id: id_a.clone(),
                job_id: "j1".into(),
                name: "demo.echo".into(),
                attempt: 1,
                delivery: 1,
                worker_id: "w".into(),
                status: JobRunStatus::Succeeded,
                scheduled_for: None,
                started_at: 20,
                finished_at: Some(21),
                duration_ms: Some(1),
                error: None,
                trace_id: None,
                schedule_id: None,
            })
            .await
            .unwrap();
        admin
            .runs
            .start(JobRun {
                id: id_b,
                job_id: "j2".into(),
                name: "other".into(),
                attempt: 1,
                delivery: 1,
                worker_id: "w".into(),
                status: JobRunStatus::Failed,
                scheduled_for: None,
                started_at: 10,
                finished_at: Some(11),
                duration_ms: Some(1),
                error: Some("x".into()),
                trace_id: None,
                schedule_id: None,
            })
            .await
            .unwrap();
        let list = admin
            .runs
            .list(forge_jobs::JobRunListQuery {
                status: None,
                name: Some("demo.echo".into()),
                job_id: None,
                limit: 50,
                offset: 0,
            })
            .await
            .unwrap();
        assert_eq!(list.total, 1);
        assert_eq!(list.items[0].id, id_a);
    }

    #[tokio::test]
    async fn get_run_missing_is_none() {
        let admin = admin();
        assert!(admin.runs.get("missing".into()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn create_schedule_rejects_duplicate_id() {
        let admin = admin();
        let spec = build_schedule(
            &admin,
            &JobPrincipal::new("alice", ["secure.run"]),
            "dup".into(),
            input("secure"),
        )
        .expect("spec");
        admin.schedules.save(spec).await.unwrap();
        assert!(matches!(
            reject_existing_schedule_id(&admin, "dup").await,
            Err(WebError::Conflict(_))
        ));
    }

    #[tokio::test]
    async fn update_schedule_requires_existing_id() {
        let admin = admin();
        assert!(matches!(
            require_existing_schedule(&admin, "missing").await,
            Err(WebError::NotFound)
        ));
    }

    #[test]
    fn update_defaults_preserve_omitted_definition_fields() {
        let mut existing = build_schedule(
            &admin(),
            &JobPrincipal::new("alice", ["secure.run"]),
            "s1".into(),
            input("secure"),
        )
        .expect("existing");
        existing.priority = 7;
        existing.misfire_policy = forge_jobs::MisfirePolicy::Skip;
        existing.payload = json!({"keep": true});
        let mut omitted = input("secure");
        apply_update_defaults(&existing, &mut omitted);
        assert_eq!(omitted.priority, Some(7));
        assert_eq!(
            omitted.misfire_policy,
            Some(forge_jobs::MisfirePolicy::Skip)
        );
        assert_eq!(omitted.payload, Some(json!({"keep": true})));
    }
}
