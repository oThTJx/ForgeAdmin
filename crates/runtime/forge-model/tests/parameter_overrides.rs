use forge_model::ParameterOverrides;
use serde_json::json;

#[test]
fn merge_prefers_override_scalars_and_shallow_merges_extra() {
    let base = ParameterOverrides {
        temperature: Some(0.2),
        top_p: Some(0.9),
        max_output_tokens: Some(1024),
        reasoning: Some(json!({"enabled": false})),
        extra: Some(json!({"a": 1, "b": 2})),
        ..Default::default()
    };
    let over = ParameterOverrides {
        temperature: Some(0.7),
        reasoning: Some(json!({"enabled": true, "effort": "high"})),
        extra: Some(json!({"b": 3, "c": 4})),
        ..Default::default()
    };
    let merged = base.merge(&over);
    assert_eq!(merged.temperature, Some(0.7));
    assert_eq!(merged.top_p, Some(0.9));
    assert_eq!(merged.max_output_tokens, Some(1024));
    assert_eq!(
        merged.reasoning,
        Some(json!({"enabled": true, "effort": "high"}))
    );
    assert_eq!(merged.extra, Some(json!({"a": 1, "b": 3, "c": 4})));
}

#[test]
fn merge_nonempty_stop_overrides() {
    let base = ParameterOverrides {
        stop: vec!["a".into()],
        ..Default::default()
    };
    let over = ParameterOverrides {
        stop: vec!["b".into()],
        ..Default::default()
    };
    assert_eq!(base.merge(&over).stop, vec!["b".to_string()]);
    assert_eq!(
        base.merge(&ParameterOverrides::default()).stop,
        vec!["a".to_string()]
    );
}

#[test]
fn old_three_field_json_still_deserializes() {
    let value: ParameterOverrides = serde_json::from_value(json!({
        "temperature": 0.5,
        "max_output_tokens": 256,
        "extra": {"k": "v"}
    }))
    .unwrap();
    assert_eq!(value.temperature, Some(0.5));
    assert_eq!(value.max_output_tokens, Some(256));
    assert!(value.top_p.is_none());
    assert!(value.seed.is_none());
    assert!(value.reasoning.is_none());
    assert!(value.stop.is_empty());
}
