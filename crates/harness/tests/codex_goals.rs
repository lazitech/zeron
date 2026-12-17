//! Native Codex goal lifecycle against a deterministic app-server peer.

#![cfg(unix)]

use std::path::PathBuf;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{
    CancellationToken, CodexHarness, Harness, HarnessError, RunControls, SteerMessage, TurnControl,
};
use zeron_proto::{AccessMode, AgentEvent, DoneStatus, ReasoningLevel, RunRequest, SandboxLevel};

fn harness() -> CodexHarness {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-codex-goals.py");
    CodexHarness::new().with_executable(fixture)
}

fn request(prompt: &str, scenario: &str) -> RunRequest {
    let mut req = RunRequest {
        mcp: None,
        prompt: prompt.into(),
        harness: None,
        model: Some("gpt-5.6-sol".into()),
        reasoning: Some(ReasoningLevel::Ultra),
        model_options: serde_json::Map::new(),
        cwd: String::new(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: AccessMode::AutoAcceptEdits,
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env: Default::default(),
        extra_mcp: Vec::new(),
        code_mode: false,
        zeron_mcp_only: false,
        system_instructions: None,
        disable_native_subagents: false,
    };
    req.model_options
        .insert("serviceTier".into(), "priority".into());
    req.env.insert("FAKE_GOAL_SCENARIO".into(), scenario.into());
    req
}

fn controls() -> (
    RunControls,
    mpsc::Sender<SteerMessage>,
    CancellationToken,
    TurnControl,
) {
    let (sender, steering) = mpsc::channel(8);
    let interrupt = CancellationToken::new();
    let turn = TurnControl::default();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Vec::new());
            rx
        }),
        steering,
        interrupt: interrupt.clone(),
        turn: turn.clone(),
    };
    (controls, sender, interrupt, turn)
}

type EventStream = futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>;

async fn next(stream: &mut EventStream) -> AgentEvent {
    tokio::time::timeout(Duration::from_secs(4), stream.next())
        .await
        .expect("goal event timed out")
        .expect("goal stream ended unexpectedly")
        .expect("goal stream error")
}

async fn until_done(stream: &mut EventStream) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    loop {
        let event = next(stream).await;
        let done = matches!(event, AgentEvent::Done { .. });
        events.push(event);
        if done {
            return events;
        }
    }
}

fn output(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta { text } | AgentEvent::NativeCommandResult { text, .. } => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect()
}

fn assert_completed(events: &[AgentEvent]) {
    assert!(
        events.iter().any(|event| matches!(
            event,
            AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            }
        )),
        "expected successful completion: {events:?}"
    );
}

#[tokio::test]
async fn goal_is_discoverable_in_codex_command_catalog() {
    let commands = harness().commands().await.unwrap();
    assert!(
        commands.iter().any(|command| command.name == "goal"),
        "{commands:?}"
    );
}

#[tokio::test]
async fn idle_goal_controls_render_and_finish_without_starting_a_turn() {
    for (prompt, scenario) in [
        ("/goal", "empty"),
        ("/goal pause", "existing"),
        ("/goal clear", "existing"),
    ] {
        let (controls, _steer, interrupt, _) = controls();
        let mut stream = harness()
            .run(request(prompt, scenario), controls)
            .await
            .unwrap();
        let events = until_done(&mut stream).await;
        assert_completed(&events);
        assert!(events.iter().any(|event| matches!(event, AgentEvent::GoalSnapshot { goal: None })) || prompt == "/goal pause", "{prompt}: {events:?}");
        if prompt == "/goal pause" {
            assert!(events.iter().any(|event| matches!(event, AgentEvent::GoalSnapshot { goal: Some(goal) } if goal.status == "paused" && goal.objective == "existing objective")));
        }
        assert!(
            output(&events).to_lowercase().contains("goal"),
            "{prompt}: {events:?}"
        );
        interrupt.cancel();
    }
}

#[tokio::test]
async fn goal_runs_autonomous_turns_and_holds_runtime_between_them() {
    let (controls, _steer, interrupt, turn) = controls();
    let mut stream = harness()
        .run(request("/goal finish the migration", "sequence"), controls)
        .await
        .unwrap();
    let mut first = until_done(&mut stream).await;
    if !output(&first).contains("first goal turn") {
        assert_completed(&first);
        assert!(
            turn.background_live(),
            "active goal must hold the runtime after command confirmation"
        );
        first = until_done(&mut stream).await;
    }
    assert_completed(&first);
    assert!(output(&first).contains("first goal turn"), "{first:?}");
    assert!(
        turn.background_live(),
        "active goal must keep the runtime alive between turns"
    );
    let second = until_done(&mut stream).await;
    assert_completed(&second);
    assert!(
        second.iter().any(|event| matches!(
            event,
            AgentEvent::Steered {
                assistant_message_id: None,
                ..
            }
        )),
        "{second:?}"
    );
    assert!(output(&second).contains("second goal turn"), "{second:?}");
    loop {
        if matches!(next(&mut stream).await, AgentEvent::GoalSnapshot { goal: Some(goal) } if goal.status == "complete" && goal.tokens_used == 12345 && goal.time_used_seconds == 67) {
            break;
        }
    }
    tokio::time::timeout(Duration::from_secs(3), async {
        while turn.background_live() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("completed goal must release the runtime hold");
    interrupt.cancel();
}

#[tokio::test]
async fn active_pause_is_processed_before_running_turn_completes() {
    let (controls, steer, interrupt, _) = controls();
    let mut stream = harness()
        .run(request("/goal perform work", "hold"), controls)
        .await
        .unwrap();
    let mut events = Vec::new();
    loop {
        let event = next(&mut stream).await;
        let working = matches!(&event, AgentEvent::TextDelta { text } if text == "working");
        events.push(event);
        if working {
            break;
        }
    }
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::ToolCall { id, .. } if id == "in-flight")),
        "{events:?}"
    );
    events.clear();
    steer
        .send(SteerMessage {
            prompt: "/review".into(),
            message_id: Some("earlier-review".into()),
            attachments: Vec::new(),
            config: None,
        })
        .await
        .unwrap();
    steer
        .send(SteerMessage {
            prompt: "/goal pause".into(),
            message_id: Some("pause-message".into()),
            attachments: Vec::new(),
            config: None,
        })
        .await
        .unwrap();
    events.extend(until_done(&mut stream).await);
    let ack = events
        .iter()
        .position(|event| {
            matches!(
                event,
                AgentEvent::NativeCommandResult {
                    user_message_id: Some(id),
                    is_error: false,
                    text,
                } if id == "pause-message"
                    && text.to_lowercase().contains("paused")
            )
        })
        .expect("pause must acknowledge user message");
    let done = events
        .iter()
        .position(|event| matches!(event, AgentEvent::Done { .. }))
        .unwrap();
    assert!(
        ack < done,
        "pause waited for the turn to complete: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentEvent::Steered { .. })),
        "goal control split the active turn: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::ToolResult { id, .. } if id == "in-flight")),
        "in-flight tool result missing after pause: {events:?}"
    );
    assert!(
        output(&events).to_lowercase().contains("paused"),
        "{events:?}"
    );
    assert_completed(&events);
    interrupt.cancel();
}

#[tokio::test]
async fn active_status_and_clear_do_not_wait_for_turn_completion() {
    let (controls, steer, interrupt, _) = controls();
    let mut stream = harness()
        .run(request("/goal perform work", "hold"), controls)
        .await
        .unwrap();
    loop {
        if matches!(next(&mut stream).await, AgentEvent::TextDelta { text } if text == "working") {
            break;
        }
    }
    for (prompt, id) in [
        ("/goal", "status-message"),
        ("/goal clear", "clear-message"),
    ] {
        steer
            .send(SteerMessage {
                prompt: prompt.into(),
                message_id: Some(id.into()),
                attachments: Vec::new(),
                config: None,
            })
            .await
            .unwrap();
        loop {
            let event = next(&mut stream).await;
            assert!(
                !matches!(event, AgentEvent::Done { .. }),
                "{prompt} waited for turn completion"
            );
            assert!(
                !matches!(event, AgentEvent::Steered { .. }),
                "{prompt} split the active turn: {event:?}"
            );
            if matches!(event, AgentEvent::NativeCommandResult { user_message_id: Some(ref actual), is_error: false, ref text } if actual == id && text.to_lowercase().contains("goal"))
            {
                break;
            }
        }
    }
    assert_completed(&until_done(&mut stream).await);
    interrupt.cancel();
}

#[tokio::test]
async fn resume_reapplies_settings_and_starts_the_goal() {
    let (controls, steer, interrupt, _) = controls();
    let mut stream = harness()
        .run(request("/goal resume", "resume"), controls)
        .await
        .unwrap();
    loop {
        let event = next(&mut stream).await;
        if let AgentEvent::Done { ref status, .. } = event {
            assert_eq!(*status, DoneStatus::Completed, "resume failed: {event:?}");
        }
        if matches!(event, AgentEvent::TextDelta { text } if text == "working") {
            break;
        }
    }
    steer.send(SteerMessage::text("/goal pause")).await.unwrap();
    assert_completed(&until_done(&mut stream).await);
    interrupt.cancel();
}

#[tokio::test]
async fn stop_pauses_goal_before_interrupting_the_running_turn() {
    let (controls, _steer, interrupt, turn) = controls();
    let mut stream = harness()
        .run(request("/goal perform work", "stop"), controls)
        .await
        .unwrap();
    loop {
        if matches!(next(&mut stream).await, AgentEvent::TextDelta { text } if text == "working") {
            turn.stop_turn();
            break;
        }
    }
    let events = until_done(&mut stream).await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            AgentEvent::Done {
                status: DoneStatus::Interrupted,
                ..
            }
        )),
        "{events:?}"
    );
    assert!(events.iter().any(|event| matches!(event, AgentEvent::GoalSnapshot { goal: Some(goal) } if goal.status == "paused")), "{events:?}");
    assert!(
        !turn.background_live(),
        "paused goal must release runtime hold"
    );
    interrupt.cancel();
}

#[tokio::test]
async fn cancellation_pauses_goal_before_interrupting_the_running_turn() {
    let (controls, _steer, interrupt, _) = controls();
    let mut stream = harness()
        .run(request("/goal perform work", "stop"), controls)
        .await
        .unwrap();
    loop {
        if matches!(next(&mut stream).await, AgentEvent::TextDelta { text } if text == "working") {
            interrupt.cancel();
            break;
        }
    }
    let events = until_done(&mut stream).await;
    assert!(
        output(&events).contains("goal paused before interrupt"),
        "server did not confirm pause before turn interrupt: {events:?}"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            AgentEvent::Done {
                status: DoneStatus::Interrupted,
                error: None,
                ..
            }
        )),
        "{events:?}"
    );
}

#[tokio::test]
async fn unsupported_goal_rpc_reports_an_error() {
    for scenario in ["unsupported", "disabled"] {
        let (controls, _steer, interrupt, _) = controls();
        let mut stream = harness()
            .run(request("/goal", scenario), controls)
            .await
            .unwrap();
        let events = until_done(&mut stream).await;
        assert!(
            events.iter().any(|event| matches!(
                event,
                AgentEvent::Done {
                    status: DoneStatus::Errored,
                    error: Some(_),
                    ..
                }
            )),
            "{scenario}: {events:?}"
        );
        interrupt.cancel();
    }
}

#[tokio::test]
async fn goal_rejects_attachments_skills_and_oversized_objective() {
    let (ctl, _, _, _) = controls();
    let mut req = request("/goal inspect", "empty");
    req.attachments.push("/tmp/image.png".into());
    assert!(harness().run(req, ctl).await.is_err());

    let (ctl, _, _, _) = controls();
    assert!(
        harness()
            .run(
                request(&format!("/goal {}", "x".repeat(4001)), "empty"),
                ctl
            )
            .await
            .is_err()
    );

    let skill = zeron_proto::invocation::Invocation::Skill {
        command: None,
        name: "test".into(),
        path: "/tmp/test/SKILL.md".into(),
    };
    let (ctl, _, _, _) = controls();
    assert!(
        harness()
            .run(request(&format!("/goal {}", skill.link()), "empty"), ctl)
            .await
            .is_err()
    );
}
