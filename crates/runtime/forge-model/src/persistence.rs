//! Invocation / media-job persistence sinks (memory + future Postgres).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use forge_module_ai_api::{
    error_codes, AiError, MediaJobHandle, MediaJobState, OperationKind, RouteKey, Usage,
};
use serde::{Deserialize, Serialize};

/// Coarse media units for daily rollup / Usage Admin (images + ceil(seconds)).
pub fn media_units_from_usage(usage: &Usage) -> u64 {
    let audio = if usage.audio_seconds.is_finite() && usage.audio_seconds > 0.0 {
        usage.audio_seconds.ceil() as u64
    } else {
        0
    };
    let video = if usage.video_seconds.is_finite() && usage.video_seconds > 0.0 {
        usage.video_seconds.ceil() as u64
    } else {
        0
    };
    usage
        .image_count
        .saturating_add(audio)
        .saturating_add(video)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptSnapshot {
    pub key: Option<String>,
    pub version: Option<String>,
    pub content_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvocationStart {
    pub invocation_id: String,
    pub request_id: String,
    pub route: RouteKey,
    pub operation: OperationKind,
    pub control_plane_version: u64,
    pub route_version: u64,
    pub prompt_snapshot: PromptSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptRecord {
    pub invocation_id: String,
    pub attempt_index: u32,
    pub deployment_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    pub admission_scope: String,
    pub admission_decision: String,
    pub rate_delayed_ms: u64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub latency_ms: u64,
    #[serde(default)]
    pub outcome_unknown: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvocationFinish {
    pub invocation_id: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub cost_micros: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub media_units: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_reason: Option<String>,
}

impl InvocationFinish {
    pub fn usage_fields(usage: &Usage) -> (u64, u64, u64) {
        (
            usage.input_tokens,
            usage.output_tokens,
            media_units_from_usage(usage),
        )
    }
}

pub trait InvocationSink: Send + Sync {
    fn start(&self, start: InvocationStart) -> Result<(), AiError>;
    fn record_attempt(&self, attempt: AttemptRecord) -> Result<(), AiError>;
    fn finish(&self, finish: InvocationFinish) -> Result<(), AiError>;
    /// Lookup a finished invocation for operator run summaries (Plan C Task C2).
    fn lookup(&self, invocation_id: &str) -> Option<InvocationFinish> {
        let _ = invocation_id;
        None
    }
}

pub trait MediaJobSink: Send + Sync {
    fn create(&self, state: MediaJobState) -> Result<(), AiError>;
    fn update(&self, state: MediaJobState) -> Result<(), AiError>;
    fn get(&self, handle: &MediaJobHandle) -> Result<MediaJobState, AiError>;
}

#[derive(Default)]
struct MemoryInvocationState {
    starts: BTreeMap<String, InvocationStart>,
    attempts: BTreeMap<String, Vec<AttemptRecord>>,
    finishes: BTreeMap<String, InvocationFinish>,
}

#[derive(Default)]
pub struct MemoryInvocationSink {
    state: Mutex<MemoryInvocationState>,
}

impl MemoryInvocationSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    pub fn starts(&self) -> Vec<InvocationStart> {
        self.state
            .lock()
            .expect("invocation sink")
            .starts
            .values()
            .cloned()
            .collect()
    }

    pub fn attempts(&self, invocation_id: &str) -> Vec<AttemptRecord> {
        self.state
            .lock()
            .expect("invocation sink")
            .attempts
            .get(invocation_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn finish_of(&self, invocation_id: &str) -> Option<InvocationFinish> {
        self.state
            .lock()
            .expect("invocation sink")
            .finishes
            .get(invocation_id)
            .cloned()
    }
}

impl InvocationSink for MemoryInvocationSink {
    fn start(&self, start: InvocationStart) -> Result<(), AiError> {
        let mut state = self.state.lock().expect("invocation sink");
        if state.starts.contains_key(&start.invocation_id) {
            return Err(AiError::invalid_request(format!(
                "duplicate invocation `{}`",
                start.invocation_id
            )));
        }
        state
            .attempts
            .insert(start.invocation_id.clone(), Vec::new());
        state.starts.insert(start.invocation_id.clone(), start);
        Ok(())
    }

    fn record_attempt(&self, attempt: AttemptRecord) -> Result<(), AiError> {
        let mut state = self.state.lock().expect("invocation sink");
        let attempts = state
            .attempts
            .get_mut(&attempt.invocation_id)
            .ok_or_else(|| {
                AiError::invalid_request(format!("unknown invocation `{}`", attempt.invocation_id))
            })?;
        attempts.push(attempt);
        Ok(())
    }

    fn finish(&self, finish: InvocationFinish) -> Result<(), AiError> {
        let mut state = self.state.lock().expect("invocation sink");
        if !state.starts.contains_key(&finish.invocation_id) {
            return Err(AiError::invalid_request(format!(
                "unknown invocation `{}`",
                finish.invocation_id
            )));
        }
        // First terminal write wins — except `accepted` may be revised when a media job settles.
        if let Some(existing) = state.finishes.get(&finish.invocation_id) {
            if existing.status != "accepted" {
                return Ok(());
            }
        }
        state.finishes.insert(finish.invocation_id.clone(), finish);
        Ok(())
    }

    fn lookup(&self, invocation_id: &str) -> Option<InvocationFinish> {
        self.finish_of(invocation_id)
    }
}

#[derive(Default)]
pub struct MemoryMediaJobSink {
    jobs: Mutex<BTreeMap<String, MediaJobState>>,
}

impl MemoryMediaJobSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    fn key(handle: &MediaJobHandle) -> String {
        format!(
            "{}:{}:{}:{}",
            handle.tenant_id.as_deref().unwrap_or("-"),
            handle.route,
            handle.invocation_id,
            handle.job_id
        )
    }
}

impl MediaJobSink for MemoryMediaJobSink {
    fn create(&self, state: MediaJobState) -> Result<(), AiError> {
        let mut jobs = self.jobs.lock().expect("media sink");
        let key = Self::key(&state.handle);
        if jobs.contains_key(&key) {
            return Err(AiError::invalid_request("duplicate media job"));
        }
        jobs.insert(key, state);
        Ok(())
    }

    fn update(&self, state: MediaJobState) -> Result<(), AiError> {
        let mut jobs = self.jobs.lock().expect("media sink");
        let key = Self::key(&state.handle);
        if !jobs.contains_key(&key) {
            return Err(AiError::invalid_request("unknown media job"));
        }
        jobs.insert(key, state);
        Ok(())
    }

    fn get(&self, handle: &MediaJobHandle) -> Result<MediaJobState, AiError> {
        let jobs = self.jobs.lock().expect("media sink");
        jobs.get(&Self::key(handle)).cloned().ok_or_else(|| {
            AiError::new(
                error_codes::AI_INVALID_REQUEST,
                "media job handle not found for tenant/route",
            )
        })
    }
}

/// Test helper: ordered admission events.
#[derive(Debug, Default)]
pub struct RecordingAdmissionLog {
    events: Mutex<Vec<String>>,
}

impl RecordingAdmissionLog {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn push(&self, event: impl Into<String>) {
        self.events
            .lock()
            .expect("admission log")
            .push(event.into());
    }

    pub fn events(&self) -> Vec<String> {
        self.events.lock().expect("admission log").clone()
    }
}
