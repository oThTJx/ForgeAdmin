//! Billing scheme estimate / settle against normalized `Usage`.

use forge_module_ai_api::{error_codes, AiError, BillingComponent, BillingScheme, Usage};

/// Cost in micros (1e-6 currency units).
pub type CostMicros = u64;

pub fn estimate_cost(scheme: &BillingScheme, usage: &Usage) -> Result<CostMicros, AiError> {
    match scheme {
        BillingScheme::Tokens {
            input_per_million,
            output_per_million,
            cached_input_per_million,
        } => {
            require_token_usage(usage)?;
            let cached = usage.cached_input_tokens.min(usage.input_tokens);
            let billable_input = usage.input_tokens.saturating_sub(cached);
            let mut cost = tokens_cost(billable_input, *input_per_million)
                .saturating_add(tokens_cost(usage.output_tokens, *output_per_million));
            if let Some(cached_price) = cached_input_per_million {
                cost = cost.saturating_add(tokens_cost(cached, *cached_price));
            } else if cached > 0 {
                cost = cost.saturating_add(tokens_cost(cached, *input_per_million));
            }
            // Reasoning tokens are part of output for settlement when present.
            let _ = usage.reasoning_tokens;
            Ok(cost)
        }
        BillingScheme::PerImage { price_per_image } => {
            if usage.image_count == 0 {
                return Err(unpriced("image_count"));
            }
            Ok(unit_cost(usage.image_count, *price_per_image))
        }
        BillingScheme::PerSecond { price_per_second } => {
            let seconds = usage.audio_seconds.max(usage.video_seconds);
            if seconds <= 0.0 {
                return Err(unpriced("audio_seconds/video_seconds"));
            }
            Ok(float_unit_cost(seconds, *price_per_second))
        }
        BillingScheme::PerCharacter {
            price_per_character,
        } => {
            if usage.character_count == 0 {
                return Err(unpriced("character_count"));
            }
            Ok(unit_cost(usage.character_count, *price_per_character))
        }
        BillingScheme::Hybrid(components) => {
            if components.is_empty() {
                return Err(AiError::new(
                    error_codes::AI_UNPRICED_OPERATION,
                    "hybrid billing scheme has no components",
                ));
            }
            let mut total = 0u64;
            for component in components {
                total = total.saturating_add(estimate_component(component, usage)?);
            }
            Ok(total)
        }
    }
}

pub fn settle_cost(scheme: &BillingScheme, usage: &Usage) -> Result<CostMicros, AiError> {
    estimate_cost(scheme, usage)
}

fn estimate_component(component: &BillingComponent, usage: &Usage) -> Result<CostMicros, AiError> {
    match component {
        BillingComponent::Tokens {
            input_per_million,
            output_per_million,
        } => {
            require_token_usage(usage)?;
            Ok(tokens_cost(usage.input_tokens, *input_per_million)
                .saturating_add(tokens_cost(usage.output_tokens, *output_per_million)))
        }
        BillingComponent::PerImage { price_per_image } => {
            if usage.image_count == 0 {
                return Err(unpriced("image_count"));
            }
            Ok(unit_cost(usage.image_count, *price_per_image))
        }
        BillingComponent::PerSecond { price_per_second } => {
            let seconds = usage.audio_seconds.max(usage.video_seconds);
            if seconds <= 0.0 {
                return Err(unpriced("audio_seconds/video_seconds"));
            }
            Ok(float_unit_cost(seconds, *price_per_second))
        }
        BillingComponent::PerCharacter {
            price_per_character,
        } => {
            if usage.character_count == 0 {
                return Err(unpriced("character_count"));
            }
            Ok(unit_cost(usage.character_count, *price_per_character))
        }
    }
}

fn require_token_usage(usage: &Usage) -> Result<(), AiError> {
    if usage.input_tokens == 0 && usage.output_tokens == 0 {
        return Err(unpriced("input_tokens/output_tokens"));
    }
    Ok(())
}

fn tokens_cost(tokens: u64, price_per_million: f64) -> CostMicros {
    if tokens == 0 || price_per_million <= 0.0 {
        return 0;
    }
    // dollars = tokens/1e6 * price; micros = dollars * 1e6 = tokens * price
    (tokens as f64 * price_per_million).ceil() as u64
}

fn unit_cost(units: u64, price: f64) -> CostMicros {
    if units == 0 || price <= 0.0 {
        return 0;
    }
    (units as f64 * price * 1_000_000.0).ceil() as u64
}

fn float_unit_cost(units: f64, price: f64) -> CostMicros {
    if units <= 0.0 || price <= 0.0 {
        return 0;
    }
    (units * price * 1_000_000.0).ceil() as u64
}

fn unpriced(unit: &str) -> AiError {
    AiError::new(
        error_codes::AI_UNPRICED_OPERATION,
        format!("missing usage unit `{unit}` for billing scheme"),
    )
}
