use forge_model::{estimate_cost, settle_cost};
use forge_module_ai_api::{BillingComponent, BillingScheme, Usage};

#[test]
fn token_image_second_character_and_hybrid_costs() {
    let tokens = BillingScheme::Tokens {
        input_per_million: 2.0,
        output_per_million: 4.0,
        cached_input_per_million: Some(0.5),
    };
    let usage = Usage {
        input_tokens: 1_000_000,
        output_tokens: 500_000,
        cached_input_tokens: 200_000,
        ..Usage::default()
    };
    // billable input 800k * 2 + cached 200k * 0.5 + output 500k * 4
    // = 1_600_000 + 100_000 + 2_000_000 = 3_700_000 micros
    assert_eq!(estimate_cost(&tokens, &usage).unwrap(), 3_700_000);
    assert_eq!(settle_cost(&tokens, &usage).unwrap(), 3_700_000);

    let images = BillingScheme::PerImage {
        price_per_image: 0.04,
    };
    let usage = Usage {
        image_count: 3,
        ..Usage::default()
    };
    assert_eq!(estimate_cost(&images, &usage).unwrap(), 120_000);

    let seconds = BillingScheme::PerSecond {
        price_per_second: 0.1,
    };
    let usage = Usage {
        audio_seconds: 2.5,
        ..Usage::default()
    };
    assert_eq!(estimate_cost(&seconds, &usage).unwrap(), 250_000);

    let chars = BillingScheme::PerCharacter {
        price_per_character: 0.000_01,
    };
    let usage = Usage {
        character_count: 10_000,
        ..Usage::default()
    };
    assert_eq!(estimate_cost(&chars, &usage).unwrap(), 100_000);

    let hybrid = BillingScheme::Hybrid(vec![
        BillingComponent::Tokens {
            input_per_million: 1.0,
            output_per_million: 1.0,
        },
        BillingComponent::PerCharacter {
            price_per_character: 0.000_001,
        },
    ]);
    let usage = Usage {
        input_tokens: 1_000_000,
        output_tokens: 0,
        character_count: 1_000_000,
        ..Usage::default()
    };
    // 1_000_000 + 1_000_000 = 2_000_000
    assert_eq!(estimate_cost(&hybrid, &usage).unwrap(), 2_000_000);
}

#[test]
fn missing_usage_units_are_unpriced() {
    let tokens = BillingScheme::Tokens {
        input_per_million: 1.0,
        output_per_million: 1.0,
        cached_input_per_million: None,
    };
    let err = estimate_cost(&tokens, &Usage::default()).unwrap_err();
    assert_eq!(err.code(), "AI_UNPRICED_OPERATION");

    let images = BillingScheme::PerImage {
        price_per_image: 0.01,
    };
    let err = estimate_cost(&images, &Usage::default()).unwrap_err();
    assert_eq!(err.code(), "AI_UNPRICED_OPERATION");
}
