//! Shared retry / fallback taxonomy for invoke and stream.

use forge_module_ai_api::error_codes;

/// Classification of a provider / gateway error for the single retry loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryClass {
    /// Rotate credential on the same deployment.
    RetrySameKey,
    /// Drop leases and try the next deployment target.
    RetryNextDeployment,
    /// Cool the credential, then continue with another key.
    CooldownKey,
    /// Do not retry; finish as outcome_unknown.
    OutcomeUnknown,
    /// Terminal failure; stop the loop.
    Terminal,
}

/// Map a stable AI error code onto [`RetryClass`].
pub fn classify_provider_error(code: &str) -> RetryClass {
    match code {
        error_codes::AI_RATE_LIMITED => RetryClass::CooldownKey,
        error_codes::AI_PROVIDER_AUTH => RetryClass::RetrySameKey,
        error_codes::AI_PROVIDER_POLICY_DENIED | error_codes::AI_PROVIDER_CONTENT_FILTER => {
            RetryClass::Terminal
        }
        error_codes::AI_DEADLINE_EXCEEDED | error_codes::AI_OUTCOME_UNKNOWN => {
            RetryClass::OutcomeUnknown
        }
        error_codes::AI_PROVIDER_UNAVAILABLE | error_codes::AI_INVALID_PROVIDER_RESPONSE => {
            RetryClass::RetryNextDeployment
        }
        error_codes::AI_INVALID_REQUEST | error_codes::AI_SCHEMA_VALIDATION_FAILED => {
            RetryClass::Terminal
        }
        _ => RetryClass::Terminal,
    }
}

/// Force [`RetryClass::OutcomeUnknown`] for post-send timeouts without an
/// idempotency key (unsafe to retry).
pub fn classify_with_idempotency(
    code: &str,
    idempotency_key: Option<&str>,
) -> RetryClass {
    let class = classify_provider_error(code);
    if code == error_codes::AI_DEADLINE_EXCEEDED && idempotency_key.is_none() {
        return RetryClass::OutcomeUnknown;
    }
    class
}
