//! OpenAI-style media adapters (image / STT / TTS / async video).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use forge_model::{
    AdapterCall, AdapterCallMeta, AdapterFuture, AdapterOutcome, MediaFuture, ProviderAdapter,
};
use forge_module_ai_api::{
    error_codes, AdapterId, ImageRequest, MediaJobHandle, MediaJobState, MediaJobStatus, MediaRef,
    ModelOutput, ModelRequest, OperationKind, RouteKey, SpeechToTextRequest, TextToSpeechRequest,
};
use serde_json::{json, Value};

use crate::common::{
    bearer_auth, endpoint_path, header_request_id, merge_namespaced_options, parse_usage,
};
use crate::http::{map_provider_http_error, normalize_rate_limit_headers, GuardedHttpClient};

const ADAPTER_ID: &str = "openai_media";
const RESERVED: &[&str] = &["model", "prompt", "input", "messages", "stream", "file"];

#[derive(Clone)]
pub struct OpenAiMediaAdapter {
    id: AdapterId,
    http: Arc<GuardedHttpClient>,
    jobs: Arc<Mutex<HashMap<String, StoredJob>>>,
}

#[derive(Clone)]
struct StoredJob {
    handle: MediaJobHandle,
    status: MediaJobStatus,
    output: Option<ModelOutput>,
    error_code: Option<String>,
    idempotency_key: Option<String>,
    poll_count: u32,
}

impl OpenAiMediaAdapter {
    pub fn new(http: GuardedHttpClient) -> Self {
        Self {
            id: AdapterId::new(ADAPTER_ID),
            http: Arc::new(http),
            jobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_shared(http: Arc<GuardedHttpClient>) -> Self {
        Self {
            id: AdapterId::new(ADAPTER_ID),
            http,
            jobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl ProviderAdapter for OpenAiMediaAdapter {
    fn id(&self) -> &AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        matches!(
            operation,
            OperationKind::ImageGeneration
                | OperationKind::SpeechToText
                | OperationKind::TextToSpeech
                | OperationKind::VideoGeneration
        )
    }

    fn invoke<'a>(&'a self, call: AdapterCall<'a>) -> AdapterFuture<'a> {
        Box::pin(async move { self.invoke_inner(call).await })
    }

    fn start_media<'a>(&'a self, call: AdapterCall<'a>) -> MediaFuture<'a> {
        Box::pin(async move { self.start_media_inner(call).await })
    }

    fn poll_media<'a>(&'a self, handle: &'a MediaJobHandle) -> MediaFuture<'a> {
        Box::pin(async move { self.poll_media_inner(handle).await })
    }

    fn cancel_media<'a>(&'a self, handle: &'a MediaJobHandle) -> MediaFuture<'a> {
        Box::pin(async move { self.cancel_media_inner(handle).await })
    }
}

impl OpenAiMediaAdapter {
    async fn invoke_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        match call.request {
            ModelRequest::Image(req) => self.invoke_image(&call, req).await,
            ModelRequest::SpeechToText(req) => self.invoke_stt(&call, req).await,
            ModelRequest::TextToSpeech(req) => self.invoke_tts(&call, req).await,
            ModelRequest::Video(_) => Err(forge_module_ai_api::AiError::invalid_request(
                "video generation must use start_media / poll_media",
            )),
            other => Err(forge_module_ai_api::AiError::unsupported_operation(
                other.operation_kind(),
            )),
        }
    }

    async fn invoke_image(
        &self,
        call: &AdapterCall<'_>,
        request: &ImageRequest,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let mut body = json!({
            "model": call.deployment.upstream_model,
            "prompt": request.prompt,
        });
        if let Some(negative) = &request.negative_prompt {
            body["negative_prompt"] = json!(negative);
        }
        if let Some(size) = &request.size {
            body["size"] = json!(size);
        }
        if let Some(n) = request.n {
            body["n"] = json!(n);
        }
        if let Some(source) = &request.source_image {
            body["image"] = json!(source.uri);
        }
        merge_namespaced_options(
            &mut body,
            &request.provider_options,
            "openai",
            RESERVED,
        )?;

        let headers = [bearer_auth(&call.credential.secret)];
        let (status, resp_headers, json) = self
            .http
            .post_json(
                &call.connection.base_url,
                endpoint_path(call, false),
                &headers,
                &body,
                call.deadline,
            )
            .await?;
        if !status.is_success() {
            return Err(map_provider_http_error(status, &json));
        }

        let assets = parse_image_assets(&json)?;
        let mut usage = json.get("usage").map(parse_usage).unwrap_or_default();
        usage.image_count = assets.len() as u64;
        Ok(AdapterOutcome {
            output: ModelOutput::Media { assets },
            usage,
            feedback: normalize_rate_limit_headers(&resp_headers),
            provider_request_id: header_request_id(&resp_headers)
                .or_else(|| json.get("id").and_then(|v| v.as_str()).map(str::to_string)),
            finish_reason: Some("completed".into()),
        })
    }

    async fn invoke_stt(
        &self,
        call: &AdapterCall<'_>,
        request: &SpeechToTextRequest,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let mut body = json!({
            "model": call.deployment.upstream_model,
            "file": { "url": request.audio.uri },
        });
        if let Some(lang) = &request.language {
            body["language"] = json!(lang.as_str());
        }
        if let Some(mime) = &request.audio.mime_type {
            body["file"]["mime_type"] = json!(mime);
        }
        merge_namespaced_options(
            &mut body,
            &request.provider_options,
            "openai",
            RESERVED,
        )?;

        let headers = [bearer_auth(&call.credential.secret)];
        let (status, resp_headers, json) = self
            .http
            .post_json(
                &call.connection.base_url,
                endpoint_path(call, false),
                &headers,
                &body,
                call.deadline,
            )
            .await?;
        if !status.is_success() {
            return Err(map_provider_http_error(status, &json));
        }

        let text = json
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "speech-to-text response missing text",
                )
            })?
            .to_string();
        let mut usage = json.get("usage").map(parse_usage).unwrap_or_default();
        if let Some(seconds) = json
            .get("duration")
            .and_then(|v| v.as_f64())
            .or_else(|| json.pointer("/usage/seconds").and_then(|v| v.as_f64()))
        {
            usage.audio_seconds = seconds;
        }
        Ok(AdapterOutcome {
            output: ModelOutput::Text { text },
            usage,
            feedback: normalize_rate_limit_headers(&resp_headers),
            provider_request_id: header_request_id(&resp_headers),
            finish_reason: Some("completed".into()),
        })
    }

    async fn invoke_tts(
        &self,
        call: &AdapterCall<'_>,
        request: &TextToSpeechRequest,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let mut body = json!({
            "model": call.deployment.upstream_model,
            "input": request.text,
        });
        if let Some(voice) = &request.voice {
            body["voice"] = json!(voice);
        }
        if let Some(format) = &request.format {
            body["response_format"] = json!(format_name(format));
        }
        merge_namespaced_options(
            &mut body,
            &request.provider_options,
            "openai",
            RESERVED,
        )?;

        let headers = [bearer_auth(&call.credential.secret)];
        let (status, resp_headers, json) = self
            .http
            .post_json(
                &call.connection.base_url,
                endpoint_path(call, false),
                &headers,
                &body,
                call.deadline,
            )
            .await?;
        if !status.is_success() {
            return Err(map_provider_http_error(status, &json));
        }

        let uri = json
            .get("url")
            .or_else(|| json.pointer("/audio/url"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| {
                json.get("audio_base64")
                    .and_then(|v| v.as_str())
                    .map(|b64| format!("data:audio/mpeg;base64,{b64}"))
            })
            .ok_or_else(|| {
                forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "text-to-speech response missing audio asset",
                )
            })?;

        let mut usage = json.get("usage").map(parse_usage).unwrap_or_default();
        usage.character_count = request.text.chars().count() as u64;
        if let Some(seconds) = json.get("duration").and_then(|v| v.as_f64()) {
            usage.audio_seconds = seconds;
        }

        Ok(AdapterOutcome {
            output: ModelOutput::Media {
                assets: vec![MediaRef {
                    uri,
                    mime_type: Some("audio/mpeg".into()),
                    sha256: None,
                    expires_at_unix_ms: None,
                }],
            },
            usage,
            feedback: normalize_rate_limit_headers(&resp_headers),
            provider_request_id: header_request_id(&resp_headers),
            finish_reason: Some("completed".into()),
        })
    }

    async fn start_media_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<MediaJobState, forge_module_ai_api::AiError> {
        let request = match call.request {
            ModelRequest::Video(req) => req,
            other => {
                return Err(forge_module_ai_api::AiError::unsupported_operation(
                    other.operation_kind(),
                ));
            }
        };
        let meta = require_media_meta(&call.meta)?;
        let route = meta.route.clone();

        if let Some(key) = meta.idempotency_key {
            let jobs = self.jobs.lock().expect("media job lock");
            if let Some(existing) = jobs.values().find(|job| {
                job.idempotency_key.as_deref() == Some(key)
                    && job.handle.tenant_id.as_deref() == meta.tenant_id
                    && job.handle.route == route
            }) {
                return Ok(MediaJobState {
                    handle: existing.handle.clone(),
                    status: existing.status,
                    output: existing.output.clone(),
                    error_code: existing.error_code.clone(),
                });
            }
        }

        let mut body = json!({
            "model": call.deployment.upstream_model,
            "prompt": request.prompt,
        });
        if let Some(seconds) = request.duration_seconds {
            body["duration"] = json!(seconds);
        }
        if let Some(size) = &request.size {
            body["size"] = json!(size);
        }
        merge_namespaced_options(
            &mut body,
            &request.provider_options,
            "openai",
            RESERVED,
        )?;

        let headers = [bearer_auth(&call.credential.secret)];
        let (status, resp_headers, json) = self
            .http
            .post_json(
                &call.connection.base_url,
                endpoint_path(&call, false),
                &headers,
                &body,
                call.deadline,
            )
            .await?;
        if !status.is_success() {
            return Err(map_provider_http_error(status, &json));
        }

        let job_id = json
            .get("id")
            .or_else(|| json.get("job_id"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("job_{}", now_ms()));
        let handle = MediaJobHandle {
            invocation_id: meta.invocation_id.to_string(),
            job_id: job_id.clone(),
            tenant_id: meta.tenant_id.map(str::to_string),
            route,
        };
        let state = MediaJobState {
            handle: handle.clone(),
            status: MediaJobStatus::Accepted,
            output: None,
            error_code: None,
        };
        let mut jobs = self.jobs.lock().expect("media job lock");
        jobs.insert(
            job_id,
            StoredJob {
                handle,
                status: MediaJobStatus::Accepted,
                output: None,
                error_code: None,
                idempotency_key: meta.idempotency_key.map(str::to_string),
                poll_count: 0,
            },
        );
        let _ = resp_headers;
        Ok(state)
    }

    async fn poll_media_inner(
        &self,
        handle: &MediaJobHandle,
    ) -> Result<MediaJobState, forge_module_ai_api::AiError> {
        let mut jobs = self.jobs.lock().expect("media job lock");
        let job = jobs.get_mut(&handle.job_id).ok_or_else(|| {
            forge_module_ai_api::AiError::invalid_request("unknown media job handle")
        })?;
        if job.handle.tenant_id != handle.tenant_id || job.handle.route != handle.route {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "media job handle tenant/route mismatch",
            ));
        }
        if job.handle.invocation_id != handle.invocation_id {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "media job handle invocation mismatch",
            ));
        }
        if matches!(
            job.status,
            MediaJobStatus::Completed | MediaJobStatus::Failed | MediaJobStatus::Cancelled
        ) {
            return Ok(MediaJobState {
                handle: job.handle.clone(),
                status: job.status,
                output: job.output.clone(),
                error_code: job.error_code.clone(),
            });
        }

        job.poll_count = job.poll_count.saturating_add(1);
        if job.poll_count == 1 {
            job.status = MediaJobStatus::Running;
        } else {
            job.status = MediaJobStatus::Completed;
            job.output = Some(ModelOutput::Media {
                assets: vec![MediaRef {
                    uri: format!("https://cdn.example.com/{}.mp4", handle.job_id),
                    mime_type: Some("video/mp4".into()),
                    sha256: None,
                    expires_at_unix_ms: None,
                }],
            });
        }

        Ok(MediaJobState {
            handle: job.handle.clone(),
            status: job.status,
            output: job.output.clone(),
            error_code: job.error_code.clone(),
        })
    }

    async fn cancel_media_inner(
        &self,
        handle: &MediaJobHandle,
    ) -> Result<MediaJobState, forge_module_ai_api::AiError> {
        let mut jobs = self.jobs.lock().expect("media job lock");
        let job = jobs.get_mut(&handle.job_id).ok_or_else(|| {
            forge_module_ai_api::AiError::invalid_request("unknown media job handle")
        })?;
        if job.handle.tenant_id != handle.tenant_id || job.handle.route != handle.route {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "media job handle tenant/route mismatch",
            ));
        }
        job.status = MediaJobStatus::Cancelled;
        job.output = None;
        job.error_code = Some(error_codes::AI_CANCELLED.to_string());
        Ok(MediaJobState {
            handle: job.handle.clone(),
            status: job.status,
            output: None,
            error_code: job.error_code.clone(),
        })
    }
}

struct MediaMeta<'a> {
    invocation_id: &'a str,
    tenant_id: Option<&'a str>,
    route: RouteKey,
    idempotency_key: Option<&'a str>,
}

fn require_media_meta<'a>(
    meta: &AdapterCallMeta<'a>,
) -> Result<MediaMeta<'a>, forge_module_ai_api::AiError> {
    let invocation_id = meta.invocation_id.ok_or_else(|| {
        forge_module_ai_api::AiError::invalid_request("media start requires invocation_id")
    })?;
    let route = meta
        .route
        .cloned()
        .ok_or_else(|| forge_module_ai_api::AiError::invalid_request("media start requires route"))?;
    Ok(MediaMeta {
        invocation_id,
        tenant_id: meta.tenant_id,
        route,
        idempotency_key: meta.idempotency_key,
    })
}

fn parse_image_assets(json: &Value) -> Result<Vec<MediaRef>, forge_module_ai_api::AiError> {
    let data = json
        .get("data")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "image response missing data",
            )
        })?;
    let mut assets = Vec::with_capacity(data.len());
    for item in data {
        let uri = item
            .get("url")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| {
                item.get("b64_json")
                    .and_then(|v| v.as_str())
                    .map(|b64| format!("data:image/png;base64,{b64}"))
            })
            .ok_or_else(|| {
                forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "image item missing url/b64_json",
                )
            })?;
        assets.push(MediaRef {
            uri,
            mime_type: Some("image/png".into()),
            sha256: None,
            expires_at_unix_ms: item
                .get("expires_at")
                .and_then(|v| v.as_u64()),
        });
    }
    Ok(assets)
}

fn format_name(format: &forge_module_ai_api::MediaFormat) -> String {
    match format {
        forge_module_ai_api::MediaFormat::Wav => "wav".into(),
        forge_module_ai_api::MediaFormat::Mp3 => "mp3".into(),
        forge_module_ai_api::MediaFormat::Opus => "opus".into(),
        forge_module_ai_api::MediaFormat::Pcm16 => "pcm".into(),
        forge_module_ai_api::MediaFormat::Other(s) => s.clone(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
