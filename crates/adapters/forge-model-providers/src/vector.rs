//! Embedding and OpenAI-style rerank adapters.

use std::sync::Arc;

use forge_model::{
    AdapterCall, AdapterFuture, AdapterOutcome, ProviderAdapter,
};
use forge_module_ai_api::{
    error_codes, AdapterId, EmbeddingRequest, ModelOutput, ModelRequest, OperationKind, RerankHit,
    RerankRequest, Usage,
};
use serde_json::{json, Value};

use crate::common::{
    bearer_auth, endpoint_path, header_request_id, merge_namespaced_options, parse_usage,
};
use crate::http::{map_provider_http_error, normalize_rate_limit_headers, GuardedHttpClient};

const EMBEDDING_ID: &str = "openai_embeddings";
const RERANK_ID: &str = "openai_rerank";
const EMBEDDING_RESERVED: &[&str] = &["model", "input", "messages", "prompt", "stream"];
const RERANK_RESERVED: &[&str] = &[
    "model",
    "query",
    "documents",
    "input",
    "messages",
    "prompt",
    "stream",
];

#[derive(Clone)]
pub struct OpenAiEmbeddingAdapter {
    id: AdapterId,
    http: Arc<GuardedHttpClient>,
}

impl OpenAiEmbeddingAdapter {
    pub fn new(http: GuardedHttpClient) -> Self {
        Self {
            id: AdapterId::new(EMBEDDING_ID),
            http: Arc::new(http),
        }
    }

    pub fn with_shared(http: Arc<GuardedHttpClient>) -> Self {
        Self {
            id: AdapterId::new(EMBEDDING_ID),
            http,
        }
    }
}

impl ProviderAdapter for OpenAiEmbeddingAdapter {
    fn id(&self) -> &AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Embedding
    }

    fn invoke<'a>(&'a self, call: AdapterCall<'a>) -> AdapterFuture<'a> {
        Box::pin(async move { self.invoke_inner(call).await })
    }
}

impl OpenAiEmbeddingAdapter {
    async fn invoke_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let request = expect_embedding(call.request)?;
        if request.texts.is_empty() {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "embedding request has no texts",
            ));
        }
        let body = build_embedding_body(&call, request)?;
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
        let parsed = parse_embeddings(&json, request.texts.len(), request.dimensions)?;
        Ok(AdapterOutcome {
            output: parsed.output,
            usage: parsed.usage,
            feedback: normalize_rate_limit_headers(&resp_headers),
            provider_request_id: header_request_id(&resp_headers)
                .or_else(|| json.get("id").and_then(|v| v.as_str()).map(str::to_string)),
            finish_reason: None,
        })
    }
}

#[derive(Clone)]
pub struct OpenAiStyleRerankAdapter {
    id: AdapterId,
    http: Arc<GuardedHttpClient>,
}

impl OpenAiStyleRerankAdapter {
    pub fn new(http: GuardedHttpClient) -> Self {
        Self {
            id: AdapterId::new(RERANK_ID),
            http: Arc::new(http),
        }
    }

    pub fn with_shared(http: Arc<GuardedHttpClient>) -> Self {
        Self {
            id: AdapterId::new(RERANK_ID),
            http,
        }
    }
}

impl ProviderAdapter for OpenAiStyleRerankAdapter {
    fn id(&self) -> &AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Rerank
    }

    fn invoke<'a>(&'a self, call: AdapterCall<'a>) -> AdapterFuture<'a> {
        Box::pin(async move { self.invoke_inner(call).await })
    }
}

impl OpenAiStyleRerankAdapter {
    async fn invoke_inner(
        &self,
        call: AdapterCall<'_>,
    ) -> Result<AdapterOutcome, forge_module_ai_api::AiError> {
        let request = expect_rerank(call.request)?;
        if request.query.trim().is_empty() {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "rerank query must not be empty",
            ));
        }
        if request.documents.is_empty() {
            return Err(forge_module_ai_api::AiError::invalid_request(
                "rerank request has no documents",
            ));
        }
        if let Some(top_n) = request.top_n {
            if top_n == 0 {
                return Err(forge_module_ai_api::AiError::invalid_request(
                    "rerank top_n must be greater than zero",
                ));
            }
            if top_n as usize > request.documents.len() {
                return Err(forge_module_ai_api::AiError::invalid_request(
                    "rerank top_n exceeds document count",
                ));
            }
        }
        if let Some(max_docs) = call.deployment.capabilities.rerank_max_docs {
            if request.documents.len() as u32 > max_docs {
                return Err(forge_module_ai_api::AiError::invalid_request(format!(
                    "rerank document count exceeds deployment limit ({max_docs})"
                )));
            }
        }

        let body = build_rerank_body(&call, request)?;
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
        let parsed = parse_rerank(&json, request)?;
        Ok(AdapterOutcome {
            output: parsed.output,
            usage: parsed.usage,
            feedback: normalize_rate_limit_headers(&resp_headers),
            provider_request_id: header_request_id(&resp_headers)
                .or_else(|| json.get("id").and_then(|v| v.as_str()).map(str::to_string)),
            finish_reason: None,
        })
    }
}

fn expect_embedding(request: &ModelRequest) -> Result<&EmbeddingRequest, forge_module_ai_api::AiError> {
    match request {
        ModelRequest::Embedding(req) => Ok(req),
        other => Err(forge_module_ai_api::AiError::unsupported_operation(
            other.operation_kind(),
        )),
    }
}

fn expect_rerank(request: &ModelRequest) -> Result<&RerankRequest, forge_module_ai_api::AiError> {
    match request {
        ModelRequest::Rerank(req) => Ok(req),
        other => Err(forge_module_ai_api::AiError::unsupported_operation(
            other.operation_kind(),
        )),
    }
}

fn build_embedding_body(
    call: &AdapterCall<'_>,
    request: &EmbeddingRequest,
) -> Result<Value, forge_module_ai_api::AiError> {
    let mut body = json!({
        "model": call.deployment.upstream_model,
        "input": request.texts,
    });
    if let Some(dims) = request.dimensions {
        body["dimensions"] = json!(dims);
    } else if let Some(dims) = call.deployment.capabilities.embedding_dimensions {
        body["dimensions"] = json!(dims);
    }
    merge_namespaced_options(
        &mut body,
        &request.provider_options,
        "openai",
        EMBEDDING_RESERVED,
    )?;
    Ok(body)
}

fn build_rerank_body(
    call: &AdapterCall<'_>,
    request: &RerankRequest,
) -> Result<Value, forge_module_ai_api::AiError> {
    let mut body = json!({
        "model": call.deployment.upstream_model,
        "query": request.query,
        "documents": request.documents,
    });
    if let Some(top_n) = request.top_n {
        body["top_n"] = json!(top_n);
    }
    merge_namespaced_options(
        &mut body,
        &request.provider_options,
        "openai",
        RERANK_RESERVED,
    )?;
    Ok(body)
}

struct ParsedEmbedding {
    output: ModelOutput,
    usage: Usage,
}

fn parse_embeddings(
    json: &Value,
    expected_count: usize,
    requested_dims: Option<u32>,
) -> Result<ParsedEmbedding, forge_module_ai_api::AiError> {
    let data = json
        .get("data")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "embedding response missing data",
            )
        })?;

    let mut indexed: Vec<(usize, Vec<f32>)> = Vec::with_capacity(data.len());
    let mut dimensions = requested_dims.unwrap_or(0);

    for item in data {
        let index = item
            .get("index")
            .and_then(|v| v.as_u64())
            .unwrap_or(indexed.len() as u64) as usize;
        let embedding = item
            .get("embedding")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "embedding item missing vector",
                )
            })?;
        let vector: Result<Vec<f32>, _> = embedding
            .iter()
            .map(|v| {
                v.as_f64()
                    .map(|f| f as f32)
                    .ok_or_else(|| {
                        forge_module_ai_api::AiError::new(
                            error_codes::AI_INVALID_PROVIDER_RESPONSE,
                            "embedding vector contains non-numeric values",
                        )
                    })
            })
            .collect();
        let vector = vector?;
        if dimensions == 0 {
            dimensions = vector.len() as u32;
        } else if vector.len() as u32 != dimensions {
            return Err(forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "embedding vector length mismatch",
            ));
        }
        indexed.push((index, vector));
    }

    if indexed.len() != expected_count {
        return Err(forge_module_ai_api::AiError::new(
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            "embedding result count does not match input count",
        ));
    }

    indexed.sort_by_key(|(idx, _)| *idx);
    for (expected_idx, (idx, _)) in indexed.iter().enumerate() {
        if *idx != expected_idx {
            return Err(forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "embedding indexes are not contiguous",
            ));
        }
    }

    let vectors: Vec<Vec<f32>> = indexed.into_iter().map(|(_, v)| v).collect();
    let mut usage = json.get("usage").map(parse_usage).unwrap_or_default();
    usage.embedding_count = expected_count as u64;
    if usage.input_tokens == 0 {
        usage.input_tokens = json
            .pointer("/usage/prompt_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
    }

    Ok(ParsedEmbedding {
        output: ModelOutput::Embedding {
            vectors,
            dimensions,
        },
        usage,
    })
}

struct ParsedRerank {
    output: ModelOutput,
    usage: Usage,
}

fn parse_rerank(
    json: &Value,
    request: &RerankRequest,
) -> Result<ParsedRerank, forge_module_ai_api::AiError> {
    let results = json
        .get("results")
        .or_else(|| json.get("data"))
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "rerank response missing results",
            )
        })?;

    let mut rankings = Vec::with_capacity(results.len());
    for item in results {
        let index = item
            .get("index")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| {
                forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "rerank result missing index",
                )
            })? as u32;
        if index as usize >= request.documents.len() {
            return Err(forge_module_ai_api::AiError::new(
                error_codes::AI_INVALID_PROVIDER_RESPONSE,
                "rerank result index out of range",
            ));
        }
        let score = item
            .get("relevance_score")
            .or_else(|| item.get("score"))
            .and_then(|v| v.as_f64())
            .ok_or_else(|| {
                forge_module_ai_api::AiError::new(
                    error_codes::AI_INVALID_PROVIDER_RESPONSE,
                    "rerank result missing score",
                )
            })?;
        let document = item
            .get("document")
            .and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.get("text").and_then(|t| t.as_str()).map(str::to_string))
            })
            .or_else(|| request.documents.get(index as usize).cloned());
        rankings.push(RerankHit {
            index,
            score,
            document,
        });
    }

    if let Some(top_n) = request.top_n {
        if rankings.len() as u32 > top_n {
            rankings.truncate(top_n as usize);
        }
    }

    let mut usage = json.get("usage").map(parse_usage).unwrap_or_default();
    usage.document_count = request.documents.len() as u64;

    Ok(ParsedRerank {
        output: ModelOutput::Rerank { rankings },
        usage,
    })
}
