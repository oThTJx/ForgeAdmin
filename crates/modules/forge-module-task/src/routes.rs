//! Task / jobs Admin HTTP routes.

use crate::{JobAdminState, SharedJobAdmin};
use axum::extract::{Path, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_jobs::{parse_timezone, CronSchedule, JobActor, JobEnvelope, JobPrincipal, ScheduleSpec};
use forge_kernel::core::permissions_grant;
use forge_web_axum::{record_domain_event, RouteCatalog, RouterContribution, WebError, DOMAIN_JOB};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

#[derive(Deserialize)]
struct EnqueueIn {
    name: String,
    payload: Option<Value>,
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
    let schedules_out: Vec<Value> = schedules
        .into_iter()
        .map(|s| {
            let next_run_unix = s.next_after(now, 7 * 24 * 60).ok().flatten();
            json!({
                "id": s.id,
                "job": s.job,
                "cron": s.cron,
                "payload": s.payload,
                "enabled": s.enabled,
                "timezone": s.timezone,
                "next_run_unix": next_run_unix,
            })
        })
        .collect();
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
    let envelope =
        JobEnvelope::new(input.name, input.payload.unwrap_or(json!({}))).with_actor(JobActor {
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
    Ok(ScheduleSpec {
        id,
        job: input.job,
        cron: input.cron,
        payload: input.payload.unwrap_or_else(|| json!({})),
        enabled: input.enabled.unwrap_or(true),
        timezone,
    })
}

async fn list_schedules(
    user: CurrentUser,
    State(admin): State<SharedJobAdmin>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let rows = admin.schedules.list().await.map_err(WebError::Internal)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let data: Vec<Value> = rows
        .into_iter()
        .map(|s| {
            let next_run_unix = s.next_after(now, 7 * 24 * 60).ok().flatten();
            json!({
                "id": s.id,
                "job": s.job,
                "cron": s.cron,
                "payload": s.payload,
                "enabled": s.enabled,
                "timezone": s.timezone,
                "next_run_unix": next_run_unix,
            })
        })
        .collect();
    let total = data.len();
    Ok(Json(json!({ "data": data, "total": total })))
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
    admin
        .schedules
        .save(spec.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": spec })))
}

async fn update_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    State(admin): State<SharedJobAdmin>,
    State(audit): State<SharedAudit>,
    Json(input): Json<ScheduleWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    let principal = JobPrincipal {
        identity: user.identity.clone(),
        permissions: user.user.permissions.clone(),
    };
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
    admin
        .schedules
        .save(spec.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": spec })))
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
    };
    let next_run_unix = spec
        .next_after(from, 7 * 24 * 60)
        .map_err(WebError::BadRequest)?;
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
    let envelope = JobEnvelope::new(spec.job.clone(), spec.payload.clone()).with_actor(JobActor {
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
}
