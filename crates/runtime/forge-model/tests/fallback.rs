//! RetryClass taxonomy table.

use forge_model::{classify_provider_error, RetryClass};
use forge_module_ai_api::error_codes;

#[test]
fn classify_table() {
    let cases = [
        (
            error_codes::AI_PROVIDER_UNAVAILABLE,
            RetryClass::RetryNextDeployment,
        ),
        (error_codes::AI_RATE_LIMITED, RetryClass::CooldownKey),
        (error_codes::AI_PROVIDER_AUTH, RetryClass::RetrySameKey),
        (
            error_codes::AI_PROVIDER_POLICY_DENIED,
            RetryClass::Terminal,
        ),
        (
            error_codes::AI_DEADLINE_EXCEEDED,
            RetryClass::OutcomeUnknown,
        ),
        (
            error_codes::AI_INVALID_PROVIDER_RESPONSE,
            RetryClass::RetryNextDeployment,
        ),
        (error_codes::AI_INVALID_REQUEST, RetryClass::Terminal),
        (
            error_codes::AI_OUTCOME_UNKNOWN,
            RetryClass::OutcomeUnknown,
        ),
    ];
    for (code, expected) in cases {
        assert_eq!(classify_provider_error(code), expected, "code={code}");
    }
}
