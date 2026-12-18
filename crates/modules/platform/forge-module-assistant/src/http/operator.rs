//! Operator assistant HTTP: turns, history, events, approval, cancel.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_assistant::{
    read_tenant_scope_from_identity, AssistantAuthority, AssistantFeedback, AssistantPageContext,
    AssistantRunEventKind, AssistantStoreError, AssistantTurnError, Audience, TenantScope,
    TurnAccept, TurnInput,
};
use forge_auth::has_permission;
use forge_auth::CurrentUser;
use forge_contracts::agent::{ApprovalDecision, ToolCallKey};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use futures_util::stream::unfold;
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::runtime::AssistantRuntimeSlot;

pub const PERMISSION_CHAT: &str = "assistant.chat";
/// Independent-review gate for destructive tools (checked by driver authority).
pub const PERMISSION_APPROVAL_REVIEW: &str = forge_assistant::PERMISSION_APPROVAL_REVIEW;

#[derive(Debug, Deserialize)]
pub struct StartTurnBody {
    pub message: String,
    #[serde(default)]
    pub context: Option<AssistantPageContext>,
    #[serde(default)]
    pub client_turn_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ApprovalBody {
    pub tool_call_key: String,
    pub decision: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EventsQuery {
    #[serde(default)]
    pub after: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct RenameConversationBody {
    pub summary: String,
}

#[derive(Debug, Deserialize)]
pub struct FeedbackBody {
    pub rating: i16,
    #[serde(default)]
    pub comment: Option<String>,
}

const SUMMARY_MAX_CHARS: usize = 120;
const FEEDBACK_COMMENT_MAX_CHARS: usize = 1000;

#[derive(Debug, Deserialize)]
pub struct ReconcileBody {
    pub tool_call_key: String,
    pub result: Value,
}

fn require_chat(user: &CurrentUser) -> Result<(), WebError> {
    if has_permission(user, PERMISSION_CHAT) {
        Ok(())
    } else {
        Err(WebError::Forbidden("assistant.chat required".into()))
    }
}

fn require_review(user: &CurrentUser) -> Result<(), WebError> {
    if has_permission(user, PERMISSION_APPROVAL_REVIEW) {
        Ok(())
    } else {
        Err(WebError::Forbidden(format!(
            "{PERMISSION_APPROVAL_REVIEW} required"
        )))
    }
}

fn map_turn_err(err: AssistantTurnError) -> WebError {
    match err {
        AssistantTurnError::Forbidden => WebError::Forbidden("forbidden".into()),
        AssistantTurnError::NotFound => WebError::NotFound,
        AssistantTurnError::Conflict(msg) => {
            let code = if msg.contains("active") {
                "run_active"
            } else if msg.contains("approval") || msg.contains("waiting") || msg.contains("decided")
            {
                "run_waiting_approval"
            } else {
                "conflict"
            };
            WebError::Conflict(json!({ "code": code, "message": msg }).to_string())
        }
        AssistantTurnError::Invalid(m) => WebError::BadRequest(m),
        other => WebError::Internal(other.to_string()),
    }
}

fn map_store_err(err: AssistantStoreError) -> WebError {
    map_turn_err(AssistantTurnError::from(err))
}

fn authority_for(
    user: &CurrentUser,
    profile_id: &str,
    audience: Audience,
    allowed_tools: &[String],
    tenant_scoped: bool,
) -> Result<AssistantAuthority, WebError> {
    let mode = if tenant_scoped {
        forge_contracts::capability::TenantMode::Multi
    } else {
        forge_contracts::capability::TenantMode::Single
    };
    let tenant = if has_permission(user, "*") {
        match forge_kernel::core::identity_tenant_context(&user.identity) {
            Some(raw) => TenantScope::Tenant(
                forge_kernel::core::TenantId::new(raw)
                    .map_err(|error| WebError::BadRequest(error.to_string()))?,
            ),
            // Platform operator with no selected tenant: Global in multi, default in single.
            None if tenant_scoped => TenantScope::Global,
            None => TenantScope::default_tenant(),
        }
    } else {
        read_tenant_scope_from_identity(&user.identity, mode).map_err(WebError::BadRequest)?
    };
    Ok(AssistantAuthority {
        actor_user_id: user.user.id.clone(),
        tenant,
        permission_version: user.user.perm_version,
        permissions: user.permission_codes().to_vec(),
        allowed_tools: allowed_tools.to_vec(),
        profile_id: profile_id.to_string(),
        audience,
    })
}

fn parse_tool_call_key(raw: &str) -> Result<ToolCallKey, WebError> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 256 {
        return Err(WebError::BadRequest("invalid tool_call_key".into()));
    }
    // Canonical `turn:{N}:call:{id}` only; a bare provider id is ambiguous across turns.
    let mut parts = raw.splitn(4, ':');
    let valid = matches!(parts.next(), Some("turn"))
        && parts
            .next()
            .is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
        && matches!(parts.next(), Some("call"))
        && parts.next().is_some_and(|id| !id.is_empty());
    if !valid {
        return Err(WebError::BadRequest("invalid tool_call_key".into()));
    }
    Ok(ToolCallKey(raw.to_string()))
}

pub async fn start_turn(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(conversation_id): Path<String>,
    Json(body): Json<StartTurnBody>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let turns = Arc::clone(&state.operator.turns);
    let accept: TurnAccept = turns
        .accept_turn(TurnInput {
            authority: auth,
            conversation_id,
            message: body.message,
            tenant_product_id: user.tenant_product_id().map(str::to_string),
            page_context: body.context,
            system_prompt: state.operator.profile.instructions.clone(),
            client_turn_id: body.client_turn_id,
            append_user: true,
        })
        .await
        .map_err(map_turn_err)?;
    let run_id = accept.run_id.clone();
    let owner = format!("http-turn:{run_id}");
    tokio::spawn(async move {
        if let Err(err) = turns.resume_run(&run_id, &owner).await {
            tracing::warn!(run_id = %run_id, error = %err, "assistant turn drive failed");
        }
    });
    Ok(Json(json!({
        "conversation_id": accept.conversation_id,
        "run_id": accept.run_id,
        "status": accept.status,
    })))
}

pub async fn regenerate_conversation(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(conversation_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let turns = Arc::clone(&state.operator.turns);
    let accept: TurnAccept = turns
        .regenerate(
            auth,
            conversation_id,
            state.operator.profile.instructions.clone(),
        )
        .await
        .map_err(map_turn_err)?;
    let run_id = accept.run_id.clone();
    let owner = format!("http-regen:{run_id}");
    tokio::spawn(async move {
        if let Err(err) = turns.resume_run(&run_id, &owner).await {
            tracing::warn!(run_id = %run_id, error = %err, "assistant regenerate drive failed");
        }
    });
    Ok(Json(json!({
        "conversation_id": accept.conversation_id,
        "run_id": accept.run_id,
        "status": accept.status,
    })))
}

pub async fn list_conversations(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let page = forge_admin_runtime::parse_page_request(&params, 50, 100)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    let before = params
        .get("before")
        .map(|raw| {
            raw.parse::<u64>()
                .map_err(|_| WebError::BadRequest("before must be an integer".into()))
        })
        .transpose()?;
    let limit = page.page_size as usize;
    let items = state
        .operator
        .turns
        .store
        .list_threads(&scope, &auth.actor_user_id, auth.audience, limit, before)
        .await
        .map_err(map_store_err)?;
    let next_before = if items.len() == limit {
        items.last().map(|i| i.updated_at_unix)
    } else {
        None
    };
    Ok(Json(json!({
        "items": items,
        "next_before": next_before,
        "pageSize": page.page_size,
    })))
}

pub async fn rename_conversation(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(conversation_id): Path<String>,
    Json(body): Json<RenameConversationBody>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let summary = body.summary.trim();
    if summary.is_empty() || summary.chars().count() > SUMMARY_MAX_CHARS {
        return Err(WebError::BadRequest(format!(
            "summary must be 1..{SUMMARY_MAX_CHARS} chars"
        )));
    }
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    state
        .operator
        .turns
        .store
        .rename_thread(
            &scope,
            &auth.actor_user_id,
            auth.audience,
            &conversation_id,
            summary,
        )
        .await
        .map_err(map_store_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_conversation(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(conversation_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    state
        .operator
        .turns
        .store
        .delete_thread(&scope, &auth.actor_user_id, auth.audience, &conversation_id)
        .await
        .map_err(map_store_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn submit_feedback(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
    Json(body): Json<FeedbackBody>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    if body.rating != 1 && body.rating != -1 {
        return Err(WebError::BadRequest("rating must be 1 or -1".into()));
    }
    let comment = match body.comment {
        Some(c) => {
            let trimmed = c.trim();
            if trimmed.chars().count() > FEEDBACK_COMMENT_MAX_CHARS {
                return Err(WebError::BadRequest("comment too long".into()));
            }
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        None => None,
    };
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    let (_version, run_state) = state
        .operator
        .turns
        .store
        .load_run_state(&auth.actor_user_id, &scope, &run_id)
        .await
        .map_err(map_store_err)?
        .ok_or(WebError::NotFound)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let saved = state
        .operator
        .turns
        .store
        .upsert_feedback(AssistantFeedback {
            run_id: run_id.clone(),
            conversation_id: run_state.conversation_id.clone(),
            actor_user_id: auth.actor_user_id.clone(),
            scope_key: scope,
            rating: body.rating,
            comment,
            created_at_unix: now,
        })
        .await
        .map_err(map_store_err)?;
    Ok(Json(json!({
        "run_id": saved.run_id,
        "conversation_id": saved.conversation_id,
        "rating": saved.rating,
        "comment": saved.comment,
        "created_at_unix": saved.created_at_unix,
    })))
}

pub async fn get_feedback(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    let feedback = state
        .operator
        .turns
        .store
        .get_feedback(&auth.actor_user_id, &scope, &run_id)
        .await
        .map_err(map_store_err)?;
    match feedback {
        Some(row) => Ok(Json(json!({
            "run_id": row.run_id,
            "conversation_id": row.conversation_id,
            "rating": row.rating,
            "comment": row.comment,
            "created_at_unix": row.created_at_unix,
        }))),
        None => Ok(Json(json!({ "run_id": run_id, "rating": null }))),
    }
}

pub async fn get_run_summary(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    let (_version, run_state) = state
        .operator
        .turns
        .store
        .load_run_state(&auth.actor_user_id, &scope, &run_id)
        .await
        .map_err(map_store_err)?
        .ok_or(WebError::NotFound)?;
    let meta = &run_state.metadata;
    let model = meta.get("model").cloned();
    let route = meta.get("route").cloned();
    let prompt_version = meta.get("prompt_version").cloned();
    let latency_ms = meta.get("latency_ms").cloned();
    let cost_micros = meta
        .get("last_invocation_id")
        .and_then(|v| v.as_str())
        .and_then(|id| {
            state
                .operator
                .invocations
                .as_ref()
                .and_then(|sink| sink.lookup(id))
                .map(|f| f.cost_micros)
        });
    Ok(Json(json!({
        "run_id": run_id,
        "status": run_state.status,
        "usage": run_state.usage,
        "model": model,
        "route": route,
        "prompt_version": prompt_version,
        "latency_ms": latency_ms,
        "cost_micros": cost_micros,
    })))
}

pub async fn get_conversation(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(conversation_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    let thread = state
        .operator
        .turns
        .store
        .load_thread(&auth.actor_user_id, &scope, auth.audience, &conversation_id)
        .await
        .map_err(map_store_err)?
        .ok_or(WebError::NotFound)?;
    let messages = state
        .operator
        .turns
        .store
        .load_messages(&auth.actor_user_id, &scope, &conversation_id, 0, 256)
        .await
        .map_err(map_store_err)?;
    let active_run_status = if let Some(run_id) = &thread.active_run_id {
        state
            .operator
            .turns
            .store
            .load_run_state(&auth.actor_user_id, &scope, run_id)
            .await
            .map_err(map_store_err)?
            .map(|(_, s)| s.status)
    } else {
        None
    };
    Ok(Json(json!({
        "conversation_id": thread.conversation_id,
        "summary": thread.summary,
        "active_run_id": thread.active_run_id,
        "active_run_status": active_run_status,
        "messages": messages,
    })))
}

fn wants_sse(headers: &http::HeaderMap) -> bool {
    headers
        .get(http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|part| part.trim().starts_with("text/event-stream"))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleAction {
    None,
    Ping,
    Timeout,
}

const SSE_PING_POLLS: u32 = 75;
/// 15 minutes at the 200 ms poll cadence, matching the approval TTL.
const SSE_TIMEOUT_POLLS: u32 = 4_500;

fn idle_action(idle_polls: u32) -> IdleAction {
    if idle_polls >= SSE_TIMEOUT_POLLS {
        IdleAction::Timeout
    } else if idle_polls > 0 && idle_polls.is_multiple_of(SSE_PING_POLLS) {
        IdleAction::Ping
    } else {
        IdleAction::None
    }
}

fn is_terminal_kind(kind: &AssistantRunEventKind) -> bool {
    matches!(
        kind,
        AssistantRunEventKind::RunFinished
            | AssistantRunEventKind::RunCancelled
            | AssistantRunEventKind::RunFailed { .. }
    )
}

pub async fn list_events(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
    Query(q): Query<EventsQuery>,
    headers: http::HeaderMap,
) -> Result<Response, WebError> {
    require_chat(&user)?;
    let after_query = q.after;
    let after_header = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    let after = match (after_query, after_header) {
        (Some(a), Some(b)) if a != b => {
            return Err(WebError::BadRequest(
                "conflicting after and Last-Event-ID".into(),
            ));
        }
        (Some(a), _) => a,
        (None, Some(b)) => b,
        (None, None) => 0,
    };
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let scope = auth.tenant.scope_key();
    let actor = auth.actor_user_id.clone();
    let store = Arc::clone(&state.operator.turns.store);

    if !wants_sse(&headers) {
        let events = store
            .events_after(&actor, &scope, &run_id, after, 500)
            .await
            .map_err(map_store_err)?;
        return Ok(Json(json!({ "events": events })).into_response());
    }

    // SSE: DB watermark/gap-fill. Run wake uses `NOTIFY assistant_run_wake` separately.
    struct SseState {
        after: u64,
        pending: VecDeque<Event>,
        done: bool,
        idle_polls: u32,
    }
    let initial = SseState {
        after,
        pending: VecDeque::new(),
        done: false,
        idle_polls: 0,
    };
    let run_id_stream = run_id.clone();
    let stream = unfold(initial, move |mut st| {
        let store = Arc::clone(&store);
        let actor = actor.clone();
        let scope = scope.clone();
        let run_id = run_id_stream.clone();
        async move {
            if let Some(ev) = st.pending.pop_front() {
                return Some((Ok::<Event, Infallible>(ev), st));
            }
            if st.done {
                return None;
            }
            match store
                .events_after(&actor, &scope, &run_id, st.after, 100)
                .await
            {
                Ok(batch) if !batch.is_empty() => {
                    st.idle_polls = 0;
                    for ev in batch {
                        if ev.seq > st.after + 1 {
                            st.done = true;
                            st.pending.push_back(
                                Event::default()
                                    .event("gap")
                                    .data(format!(r#"{{"after":{},"got":{}}}"#, st.after, ev.seq)),
                            );
                            break;
                        }
                        st.after = ev.seq;
                        if is_terminal_kind(&ev.kind) {
                            st.done = true;
                        }
                        let payload = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".into());
                        st.pending.push_back(
                            Event::default()
                                .id(ev.seq.to_string())
                                .event("assistant")
                                .data(payload),
                        );
                    }
                    let first = st
                        .pending
                        .pop_front()
                        .unwrap_or_else(|| Event::default().comment("empty"));
                    Some((Ok(first), st))
                }
                Ok(_) => {
                    st.idle_polls = st.idle_polls.saturating_add(1);
                    match idle_action(st.idle_polls) {
                        IdleAction::Timeout => {
                            st.done = true;
                            Some((
                                Ok(Event::default()
                                    .event("error")
                                    .data(r#"{"code":"stream_timeout"}"#)),
                                st,
                            ))
                        }
                        IdleAction::Ping => {
                            Some((Ok(Event::default().event("ping").data("{}")), st))
                        }
                        IdleAction::None => {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            Some((Ok(Event::default().comment("ping")), st))
                        }
                    }
                }
                Err(err) => {
                    st.done = true;
                    Some((
                        Ok(Event::default()
                            .event("error")
                            .data(json!({ "message": err.to_string() }).to_string())),
                        st,
                    ))
                }
            }
        }
    });

    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response())
}

pub async fn submit_approval(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
    Json(body): Json<ApprovalBody>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let decision = match body.decision.as_str() {
        "approve" | "approved" => ApprovalDecision::Approved,
        "reject" | "denied" | "deny" => ApprovalDecision::Denied,
        _ => {
            return Err(WebError::BadRequest(
                "decision must be approve|reject".into(),
            ))
        }
    };
    let key = parse_tool_call_key(&body.tool_call_key)?;
    state
        .operator
        .turns
        .submit_approval(auth, &run_id, key, decision, body.reason)
        .await
        .map_err(map_turn_err)?;
    // Drive continues only via host LISTEN/recovery after store notify_run_wake.
    Ok(Json(json!({ "ok": true })))
}

pub async fn cancel_run(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_chat(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    state
        .operator
        .turns
        .cancel(auth, &run_id)
        .await
        .map_err(map_turn_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn reconcile_run(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
    Json(body): Json<ReconcileBody>,
) -> Result<Json<Value>, WebError> {
    require_review(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    let key = parse_tool_call_key(&body.tool_call_key)?;
    state
        .operator
        .turns
        .reconcile_unknown(auth, &run_id, key, body.result)
        .await
        .map_err(map_turn_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn abandon_run(
    user: CurrentUser,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_review(&user)?;
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let auth = authority_for(
        &user,
        &state.operator.profile.id,
        state.operator.profile.audience,
        &state.operator.profile.tools,
        slot.tenant_scoped(),
    )?;
    state
        .operator
        .turns
        .abandon_unknown(auth, &run_id)
        .await
        .map_err(map_turn_err)?;
    Ok(Json(json!({ "ok": true })))
}

/// Protected operator assistant routes backed by the deferred runtime slot.
pub fn operator_routes(slot: AssistantRuntimeSlot) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/assistant/conversations")
        .route(
            Method::POST,
            "/admin/assistant/conversations/{conversation_id}/turns",
        )
        .route(
            Method::POST,
            "/admin/assistant/conversations/{conversation_id}/regenerate",
        )
        .route(
            Method::GET,
            "/admin/assistant/conversations/{conversation_id}",
        )
        .route(
            Method::PATCH,
            "/admin/assistant/conversations/{conversation_id}",
        )
        .route(
            Method::DELETE,
            "/admin/assistant/conversations/{conversation_id}",
        )
        .route(Method::GET, "/admin/assistant/runs/{run_id}")
        .route(Method::GET, "/admin/assistant/runs/{run_id}/events")
        .route(Method::GET, "/admin/assistant/runs/{run_id}/feedback")
        .route(Method::POST, "/admin/assistant/runs/{run_id}/feedback")
        .route(Method::POST, "/admin/assistant/runs/{run_id}/approval")
        .route(Method::POST, "/admin/assistant/runs/{run_id}/cancel")
        .route(Method::POST, "/admin/assistant/runs/{run_id}/reconcile")
        .route(Method::POST, "/admin/assistant/runs/{run_id}/abandon");
    let router = Router::new()
        .route("/admin/assistant/conversations", get(list_conversations))
        .route(
            "/admin/assistant/conversations/{conversation_id}/turns",
            post(start_turn),
        )
        .route(
            "/admin/assistant/conversations/{conversation_id}/regenerate",
            post(regenerate_conversation),
        )
        .route(
            "/admin/assistant/conversations/{conversation_id}",
            get(get_conversation)
                .patch(rename_conversation)
                .delete(delete_conversation),
        )
        .route("/admin/assistant/runs/{run_id}", get(get_run_summary))
        .route("/admin/assistant/runs/{run_id}/events", get(list_events))
        .route(
            "/admin/assistant/runs/{run_id}/feedback",
            get(get_feedback).post(submit_feedback),
        )
        .route(
            "/admin/assistant/runs/{run_id}/approval",
            post(submit_approval),
        )
        .route("/admin/assistant/runs/{run_id}/cancel", post(cancel_run))
        .route(
            "/admin/assistant/runs/{run_id}/reconcile",
            post(reconcile_run),
        )
        .route("/admin/assistant/runs/{run_id}/abandon", post(abandon_run))
        .with_state(slot);
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_required_is_not_a_terminal_sse_frame() {
        let kind = AssistantRunEventKind::ApprovalRequired {
            tool_call_key: "k".into(),
            origin: forge_contracts::agent::ToolOrigin::BuiltIn { name: "x".into() },
            effect: forge_contracts::capability::EffectClass::Mutating,
            summary: "s".into(),
            arguments_preview: json!({}),
            expires_at_unix: 0,
        };
        assert!(!is_terminal_kind(&kind));
    }

    #[test]
    fn idle_sse_emits_ping_then_stream_timeout() {
        assert_eq!(idle_action(0), IdleAction::None);
        assert_eq!(idle_action(74), IdleAction::None);
        assert_eq!(idle_action(75), IdleAction::Ping);
        assert_eq!(idle_action(4_499), IdleAction::None);
        assert_eq!(idle_action(4_500), IdleAction::Timeout);
    }
}
