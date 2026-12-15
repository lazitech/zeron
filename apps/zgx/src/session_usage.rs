//! Cumulative session token snapshots carried by transcript frames.
use serde_json::Value as Json;
use zeron_proto::SessionUsage;
use zgx_script::Value;

/// Context snapshots follow the same absent-versus-null semantics.
pub(crate) fn apply_context(
    context: &mut Option<f64>,
    current: &mut (Option<f64>, Option<f64>),
    frame: &Json,
) -> bool {
    let before = (*context, *current);
    if let Some(usage) = frame.get("contextUsage") {
        let (tokens, window) = (usage["tokens"].as_f64(), usage["window"].as_f64());
        *context = tokens
            .zip(window)
            .filter(|(_, w)| *w > 0.)
            .map(|(t, w)| (t / w).min(1.));
        *current = (tokens, window);
    }
    before != (*context, *current)
}

/// An omitted field leaves the last snapshot alone; an explicit null clears it.
pub(crate) fn apply_frame(current: &mut Option<SessionUsage>, frame: &Json) -> bool {
    let before = *current;
    if let Some(usage) = frame.get("sessionUsage") {
        if usage.is_null() {
            *current = None;
        } else if let Ok(parsed) = serde_json::from_value(usage.clone()) {
            *current = Some(parsed);
        }
    }
    before != *current
}

pub(crate) fn value(usage: Option<SessionUsage>) -> Value {
    let Some(usage) = usage else {
        return Value::Nil;
    };
    let count = |n: Option<u64>| n.map(|n| Value::Num(n as f64)).unwrap_or(Value::Nil);
    Value::record(vec![
        ("input_tokens", count(usage.input_tokens)),
        ("output_tokens", count(usage.output_tokens)),
        ("cached_input_tokens", count(usage.cached_input_tokens)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn present_usage_replaces_the_snapshot() {
        let mut current = None;
        apply_frame(
            &mut current,
            &json!({"sessionUsage": {
                "inputTokens": 1000, "outputTokens": 200, "cachedInputTokens": 800
            }}),
        );
        assert_eq!(
            current,
            Some(SessionUsage {
                input_tokens: Some(1000),
                output_tokens: Some(200),
                cached_input_tokens: Some(800),
            })
        );
    }

    #[test]
    fn absent_usage_keeps_the_snapshot() {
        let saved = Some(SessionUsage {
            input_tokens: Some(1),
            ..Default::default()
        });
        let mut current = saved;
        apply_frame(&mut current, &json!({"reset": []}));
        assert_eq!(current, saved);
    }

    #[test]
    fn null_usage_clears_the_snapshot() {
        let mut current = Some(SessionUsage::default());
        assert!(apply_frame(&mut current, &json!({"sessionUsage": null})));
        assert_eq!(current, None);
        assert!(!apply_frame(&mut current, &json!({"sessionUsage": null})));
    }

    #[test]
    fn repeated_or_invalid_reports_do_not_replace_or_republish_usage() {
        let mut current = None;
        let frame = json!({"sessionUsage": {"inputTokens": 10, "outputTokens": 0}});
        assert!(apply_frame(&mut current, &frame));
        let saved = current;
        assert!(!apply_frame(&mut current, &frame));
        assert!(!apply_frame(&mut current, &json!({"sessionUsage": {"inputTokens": -1}})));
        assert!(!apply_frame(&mut current, &json!({})));
        assert_eq!(current, saved);
    }

    #[test]
    fn partial_and_empty_snapshots_remain_present_and_expose_fields() {
        let mut current = None;
        apply_frame(&mut current, &json!({"sessionUsage": {"outputTokens": 42}}));
        let exposed = value(current);
        assert_eq!(exposed.field("output_tokens"), Some(&Value::Num(42.0)));
        assert_eq!(exposed.field("input_tokens"), Some(&Value::Nil));
        apply_frame(&mut current, &json!({"sessionUsage": {}}));
        assert_eq!(current, Some(SessionUsage::default()));
        assert_ne!(value(current), Value::Nil);
        apply_frame(&mut current, &json!({"sessionUsage": null}));
        assert_eq!(value(current), Value::Nil);
    }

    #[test]
    fn context_absent_keeps_and_null_clears() {
        let mut fraction = None;
        let mut counts = (None, None);
        apply_context(
            &mut fraction,
            &mut counts,
            &json!({"contextUsage": {"tokens": 25, "window": 100}}),
        );
        assert_eq!((fraction, counts), (Some(0.25), (Some(25.0), Some(100.0))));
        apply_context(&mut fraction, &mut counts, &json!({}));
        assert_eq!((fraction, counts), (Some(0.25), (Some(25.0), Some(100.0))));
        apply_context(&mut fraction, &mut counts, &json!({"contextUsage": null}));
        assert_eq!((fraction, counts), (None, (None, None)));
    }
}
