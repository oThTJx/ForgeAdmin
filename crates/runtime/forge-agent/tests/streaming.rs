use forge_agent::AgentStreamBuffer;
use forge_agent::AgentStreamEvent;
use serde_json::json;

#[test]
fn stream_preserves_order_and_suppresses_duplicates() {
    let mut buf = AgentStreamBuffer::new();
    assert!(buf.push(AgentStreamEvent::RunStarted {
        run_id: "r1".into()
    }));
    assert!(buf.push(AgentStreamEvent::TextDelta {
        run_id: "r1".into(),
        seq: 1,
        text: "He".into(),
    }));
    assert!(buf.push(AgentStreamEvent::TextDelta {
        run_id: "r1".into(),
        seq: 2,
        text: "llo".into(),
    }));
    // Duplicate tool call id suppressed.
    assert!(buf.push(AgentStreamEvent::ToolCall {
        run_id: "r1".into(),
        seq: 3,
        tool_call_id: "t1".into(),
        name: "echo".into(),
    }));
    assert!(!buf.push(AgentStreamEvent::ToolCall {
        run_id: "r1".into(),
        seq: 4,
        tool_call_id: "t1".into(),
        name: "echo".into(),
    }));
    assert!(buf.push(AgentStreamEvent::ToolResult {
        run_id: "r1".into(),
        seq: 5,
        tool_call_id: "t1".into(),
        output: json!("ok"),
    }));
    assert!(buf.push(AgentStreamEvent::RunFinished {
        run_id: "r1".into(),
        seq: 6,
    }));
    let seqs: Vec<_> = buf.events().iter().filter_map(|e| e.seq()).collect();
    assert_eq!(seqs, vec![0, 1, 2, 3, 5, 6]);
}

#[test]
fn cancellation_stops_further_events() {
    let mut buf = AgentStreamBuffer::new();
    buf.push(AgentStreamEvent::RunStarted {
        run_id: "r1".into(),
    });
    buf.push(AgentStreamEvent::Cancelled {
        run_id: "r1".into(),
        seq: 1,
    });
    assert!(!buf.push(AgentStreamEvent::TextDelta {
        run_id: "r1".into(),
        seq: 2,
        text: "nope".into(),
    }));
    assert!(buf.is_cancelled());
}

#[test]
fn out_of_order_seq_rejected() {
    let mut buf = AgentStreamBuffer::new();
    buf.push(AgentStreamEvent::TextDelta {
        run_id: "r1".into(),
        seq: 5,
        text: "a".into(),
    });
    assert!(!buf.push(AgentStreamEvent::TextDelta {
        run_id: "r1".into(),
        seq: 4,
        text: "b".into(),
    }));
}
