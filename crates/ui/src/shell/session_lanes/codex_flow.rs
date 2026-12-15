use std::collections::{HashMap, HashSet};
use std::path::Path;

use zeron_doc::MessagePart;
use zeron_proto::ToolCall;
use zeron_proto::codex_flow::{
    CodexFlowCard, CodexFlowDispatch, CodexFlowPhase, CodexFlowSnapshot,
};
use zeron_proto::codex_flow_command::parse_invocations;

use crate::state::AppState;

pub(super) fn codex_flow_dispatches(state: &AppState, chat_id: &str) -> Vec<CodexFlowDispatch> {
    if state.selected_chat.as_deref() != Some(chat_id) {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut dispatches = Vec::new();
    for entry in &state.transcript {
        for part in &entry.parts {
            let MessagePart::Tool {
                id,
                call: ToolCall::Exec { command },
                ..
            } = part
            else {
                continue;
            };
            if !command.contains("codex-flow") {
                continue;
            }
            for (index, invocation) in parse_invocations(command).into_iter().enumerate() {
                let key = format!("{id}#{index}");
                if seen.insert(key.clone()) {
                    dispatches.push(CodexFlowDispatch {
                        key,
                        invocation,
                        dispatched_at_ms: entry.created_at,
                    });
                }
            }
        }
    }
    dispatches
}

#[derive(Debug, Clone)]
pub(super) struct CodexFlowRow {
    pub key: String,
    pub title: String,
    pub phase: CodexFlowPhase,
    pub card: Option<CodexFlowCard>,
    pub started_at_ms: i64,
    pub updated_at_ms: i64,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatusClass {
    Active,
    Success,
    Warning,
    Error,
}

pub(super) fn status_class(phase: CodexFlowPhase) -> StatusClass {
    match phase {
        CodexFlowPhase::Working | CodexFlowPhase::Reviewing | CodexFlowPhase::Pending => {
            StatusClass::Active
        }
        CodexFlowPhase::Passed | CodexFlowPhase::NoChanges => StatusClass::Success,
        CodexFlowPhase::NeedsChanges
        | CodexFlowPhase::TestsFailed
        | CodexFlowPhase::TestsUnverified
        | CodexFlowPhase::Partial => StatusClass::Warning,
        CodexFlowPhase::Blocked | CodexFlowPhase::Error | CodexFlowPhase::Interrupted => {
            StatusClass::Error
        }
    }
}

impl CodexFlowRow {
    pub fn tooltip(&self, now_ms: i64) -> String {
        let Some(card) = &self.card else {
            return [Some(self.phase.label()), self.detail.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n");
        };
        let role = match card.role.as_str() {
            "sol" => "Sol",
            "astra" => "Astra",
            other => other,
        };
        let mut heading = format!("{} · {role}", self.phase.label());
        if let Some(effort) = &card.effort {
            heading.push_str(&format!(" ({effort})"));
        }
        heading.push_str(&format!(" · attempt {}", card.attempts));
        let elapsed = if card.phase.is_active() && card.attempt_started_at.is_some() {
            Some((now_ms - self.started_at_ms).max(0) / 1000)
        } else {
            card.elapsed_secs
                .map(|secs| secs.min(i64::MAX as u64) as i64)
        };
        if let Some(elapsed) = elapsed {
            heading.push_str(&format!(
                " · {}",
                crate::transcript::format_elapsed(elapsed)
            ));
        }
        let mut lines = vec![heading];
        if let Some(activity) = card.activity.as_ref().or(card.summary.as_ref()) {
            lines.push(activity.lines().collect::<Vec<_>>().join(" "));
        }
        if let Some(error) = &card.error {
            lines.push(error.lines().collect::<Vec<_>>().join(" "));
        } else if let Some(findings) = card.findings.filter(|count| *count > 0) {
            lines.push(format!(
                "Review: {findings} finding{}",
                if findings == 1 { "" } else { "s" }
            ));
        } else {
            let mut results = Vec::new();
            if let Some(status) = &card.test_status {
                results.push(format!("Tests {}", status.replace('_', " ")));
            }
            if let Some(status) = &card.review_status {
                results.push(format!("Review {}", status.replace('_', " ")));
            }
            if !results.is_empty() {
                lines.push(results.join(" · "));
            }
        }
        if let Some(branch) = &card.branch {
            lines.push(branch.lines().collect::<Vec<_>>().join(" "));
        }
        lines.join("\n")
    }
}

#[derive(Default)]
pub(super) struct CodexFlowLane {
    pub active: Vec<CodexFlowRow>,
    pub attention: Vec<CodexFlowRow>,
    pub passed: Vec<CodexFlowRow>,
}

fn guessed_id(dispatch: &CodexFlowDispatch) -> String {
    dispatch.invocation.card_id.clone().unwrap_or_else(|| {
        Path::new(&dispatch.invocation.file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(&dispatch.invocation.file)
            .to_owned()
    })
}

/// Where a dispatch points, for merging rows that carry no project key.
fn scope(dispatch: &CodexFlowDispatch, id: &str) -> (Option<String>, Option<String>, String) {
    (
        dispatch.invocation.repo.clone(),
        dispatch.invocation.workdir.clone(),
        id.to_owned(),
    )
}

impl CodexFlowLane {
    #[cfg(test)]
    pub fn new(
        dispatches: &[CodexFlowDispatch],
        snapshot: Option<&CodexFlowSnapshot>,
        now_ms: i64,
    ) -> Self {
        Self::new_with_first_seen(dispatches, snapshot, now_ms, None)
    }

    pub fn new_with_first_seen(
        dispatches: &[CodexFlowDispatch],
        snapshot: Option<&CodexFlowSnapshot>,
        now_ms: i64,
        first_seen: Option<&HashMap<String, i64>>,
    ) -> Self {
        let by_key: HashMap<_, _> = dispatches.iter().map(|d| (d.key.as_str(), d)).collect();
        let mut rows = Vec::new();
        // Card IDs are unique only per project. The same `(repo, workdir)` from
        // this chat resolves to the same project, so a transient row (before
        // the first snapshot, or a dispatch the snapshot does not cover yet)
        // merges only with a worker dispatched from the same place.
        let mut placed = HashSet::new();
        if let Some(snapshot) = snapshot {
            for card in &snapshot.cards {
                let dispatch_time = card
                    .dispatch_keys
                    .iter()
                    .filter_map(|key| by_key.get(key.as_str()))
                    .map(|d| d.dispatched_at_ms)
                    .min()
                    .unwrap_or(now_ms);
                let started_at_ms = card
                    .attempt_started_at
                    .map(|time| time.timestamp_millis())
                    .unwrap_or(dispatch_time);
                let updated_at_ms = card
                    .updated_at
                    .map(|time| time.timestamp_millis())
                    .unwrap_or(dispatch_time);
                for key in &card.dispatch_keys {
                    if let Some(dispatch) = by_key.get(key.as_str()) {
                        placed.insert(scope(dispatch, &card.id));
                    }
                }
                rows.push(CodexFlowRow {
                    key: format!("{}:{}", card.project_key, card.id),
                    title: card.id.clone(),
                    phase: card.phase,
                    card: Some(card.clone()),
                    started_at_ms,
                    updated_at_ms,
                    detail: None,
                });
            }
            for unresolved in &snapshot.unresolved {
                let Some(dispatch) = by_key.get(unresolved.key.as_str()) else {
                    continue;
                };
                let title = unresolved
                    .card_id
                    .clone()
                    .unwrap_or_else(|| guessed_id(dispatch));
                if snapshot.cards.iter().any(|card| {
                    card.id == title
                        && unresolved.project_key.as_deref() == Some(card.project_key.as_str())
                }) {
                    continue;
                }
                let seen_at = first_seen
                    .and_then(|times| times.get(&dispatch.key).copied())
                    .unwrap_or(dispatch.dispatched_at_ms);
                let pending = unresolved.reason == zeron_proto::codex_flow::UNRESOLVED_NO_RECORD
                    && now_ms.saturating_sub(dispatch.dispatched_at_ms.max(seen_at)) <= 120_000;
                rows.push(CodexFlowRow {
                    key: dispatch.key.clone(),
                    title,
                    phase: if pending {
                        CodexFlowPhase::Pending
                    } else {
                        CodexFlowPhase::Error
                    },
                    card: None,
                    started_at_ms: dispatch.dispatched_at_ms,
                    updated_at_ms: dispatch.dispatched_at_ms,
                    detail: Some(unresolved.reason.clone()),
                });
            }
        } else {
            for dispatch in dispatches {
                let title = guessed_id(dispatch);
                if !placed.insert(scope(dispatch, &title)) {
                    continue;
                }
                rows.push(CodexFlowRow {
                    key: dispatch.key.clone(),
                    title,
                    phase: CodexFlowPhase::Pending,
                    card: None,
                    started_at_ms: dispatch.dispatched_at_ms,
                    updated_at_ms: dispatch.dispatched_at_ms,
                    detail: None,
                });
            }
        }
        if snapshot.is_some() {
            let covered: HashSet<&str> = snapshot
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .cards
                        .iter()
                        .flat_map(|card| card.dispatch_keys.iter().map(String::as_str))
                        .chain(snapshot.unresolved.iter().map(|item| item.key.as_str()))
                })
                .collect();
            for dispatch in dispatches
                .iter()
                .filter(|dispatch| !covered.contains(dispatch.key.as_str()))
            {
                let title = guessed_id(dispatch);
                if !placed.insert(scope(dispatch, &title)) {
                    continue;
                }
                rows.push(CodexFlowRow {
                    key: dispatch.key.clone(),
                    title,
                    phase: CodexFlowPhase::Pending,
                    card: None,
                    started_at_ms: dispatch.dispatched_at_ms,
                    updated_at_ms: dispatch.dispatched_at_ms,
                    detail: None,
                });
            }
        }
        let mut lane = Self::default();
        for row in rows {
            if row.phase.is_active() {
                lane.active.push(row);
            } else if row.phase.is_success() {
                lane.passed.push(row);
            } else {
                lane.attention.push(row);
            }
        }
        lane.active.sort_by_key(|row| row.started_at_ms);
        lane.attention
            .sort_by_key(|row| std::cmp::Reverse(row.updated_at_ms));
        lane.passed
            .sort_by_key(|row| std::cmp::Reverse(row.updated_at_ms));
        lane
    }

    pub fn tally(&self) -> String {
        [
            (self.active.len(), "running"),
            (self.passed.len(), "passed"),
            (self.attention.len(), "to check"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, label)| format!("{count} {label}"))
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeron_doc::{MessageRole, SessionMessageEntry};
    use zeron_proto::codex_flow::{CodexFlowAction, CodexFlowInvocation, CodexFlowUnresolved};

    fn dispatch(key: &str, id: &str, time: i64) -> CodexFlowDispatch {
        CodexFlowDispatch {
            key: key.into(),
            dispatched_at_ms: time,
            invocation: CodexFlowInvocation {
                action: CodexFlowAction::Task,
                role: Some("sol".into()),
                file: format!("cards/{id}.md"),
                card_id: None,
                repo: None,
                workdir: None,
                base: None,
            },
        }
    }

    fn card(id: &str, phase: CodexFlowPhase, time: i64, dispatch_keys: &[&str]) -> CodexFlowCard {
        let time = chrono::DateTime::from_timestamp_millis(time).unwrap();
        CodexFlowCard {
            project_key: "ce825d28e48449065779".into(),
            id: id.into(),
            dispatch_keys: dispatch_keys.iter().map(|s| (*s).into()).collect(),
            phase,
            role: "sol".into(),
            effort: Some("medium".into()),
            attempts: 2,
            branch: Some(format!("codex-flow/card/{id}")),
            base: None,
            head: None,
            created_at: Some(time),
            attempt_started_at: Some(time),
            updated_at: Some(time),
            elapsed_secs: None,
            activity: None,
            summary: None,
            test_status: None,
            review_status: None,
            findings: None,
            error: None,
        }
    }

    fn tool(id: &str, command: &str) -> MessagePart {
        MessagePart::Tool {
            id: id.into(),
            call: ToolCall::Exec {
                command: command.into(),
            },
            is_error: false,
            resolved: true,
            output: None,
            diff: None,
            output_ref: None,
            output_bytes: None,
            diff_ref: None,
            diff_stats: None,
            subagent_ref: None,
            subagent_status: None,
            subagent_tail: None,
            preview_paths: Vec::new(),
            exit_code: None,
            output_truncated: false,
            output_lines: None,
            review: None,
        }
    }

    #[test]
    fn extracts_dispatches_for_selected_chat_once() {
        let mut state = AppState::new();
        state.selected_chat = Some("chat".into());
        let part = tool(
            "t",
            "codex-flow-lite task sol cards/a.md & codex-flow-lite resume a feedback.md",
        );
        state.transcript = vec![SessionMessageEntry {
            id: "e".into(),
            role: MessageRole::Assistant,
            parts: vec![part.clone(), part],
            created_at: 42,
            device_id: "dev".into(),
            status: None,
            duration_ms: None,
            continuation_of: None,
        }];
        let dispatches = codex_flow_dispatches(&state, "chat");
        assert_eq!(
            dispatches
                .iter()
                .map(|d| d.key.as_str())
                .collect::<Vec<_>>(),
            ["t#0", "t#1"]
        );
        assert_eq!(dispatches[0].dispatched_at_ms, 42);
        assert!(codex_flow_dispatches(&state, "other").is_empty());
    }

    #[test]
    fn groups_and_orders_cards_and_merges_resumes() {
        use CodexFlowPhase as P;
        let dispatches = vec![dispatch("a", "a", 1), dispatch("resume", "a", 2)];
        let snapshot = CodexFlowSnapshot {
            cards: vec![
                card("new", P::Working, 20_000, &[]),
                card("a", P::Working, 10_000, &["a", "resume"]),
                card("old-error", P::Error, 3_000, &[]),
                card("new-error", P::Partial, 5_000, &[]),
                card("old-pass", P::NoChanges, 4_000, &[]),
                card("new-pass", P::Passed, 6_000, &[]),
            ],
            unresolved: vec![],
        };
        let lane = CodexFlowLane::new(&dispatches, Some(&snapshot), 30_000);
        let titles =
            |rows: &[CodexFlowRow]| rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&lane.active), ["a", "new"]);
        assert_eq!(titles(&lane.attention), ["new-error", "old-error"]);
        assert_eq!(titles(&lane.passed), ["new-pass", "old-pass"]);
        assert_eq!(lane.tally(), "2 running · 2 passed · 2 to check");
    }

    #[test]
    fn unresolved_and_fallback_states() {
        let dispatches = vec![
            dispatch("fresh", "fresh", 100_000),
            dispatch("old", "old", 1),
            dispatch("conflict", "conflict", 100_000),
        ];
        let snapshot = CodexFlowSnapshot {
            cards: vec![],
            unresolved: vec![
                CodexFlowUnresolved {
                    key: "fresh".into(),
                    card_id: None,
                    project_key: None,
                    reason: "No record yet".into(),
                },
                CodexFlowUnresolved {
                    key: "old".into(),
                    card_id: None,
                    project_key: None,
                    reason: "No record yet".into(),
                },
                CodexFlowUnresolved {
                    key: "conflict".into(),
                    card_id: None,
                    project_key: None,
                    reason: "Card ID already in use".into(),
                },
            ],
        };
        let lane = CodexFlowLane::new(&dispatches, Some(&snapshot), 130_000);
        assert_eq!(lane.active[0].title, "fresh");
        assert_eq!(lane.attention.len(), 2);
        assert!(
            lane.attention
                .iter()
                .any(|r| r.detail.as_deref() == Some("Card ID already in use"))
        );
        let conflict_dispatch = dispatch("conflict-2", "conflict", 100_000);
        let conflict_snapshot = CodexFlowSnapshot {
            cards: vec![],
            unresolved: vec![
                CodexFlowUnresolved {
                    key: "conflict".into(),
                    card_id: Some("shared".into()),
                    project_key: None,
                    reason: "Card ID already in use".into(),
                },
                CodexFlowUnresolved {
                    key: "conflict-2".into(),
                    card_id: Some("shared".into()),
                    project_key: None,
                    reason: "Not a Git checkout".into(),
                },
            ],
        };
        let conflict_lane = CodexFlowLane::new(
            &[dispatches[2].clone(), conflict_dispatch],
            Some(&conflict_snapshot),
            130_000,
        );
        assert_eq!(conflict_lane.attention.len(), 2);
        let mut duplicate = dispatch("resume", "feedback", 110_000);
        duplicate.invocation.action = CodexFlowAction::Resume;
        duplicate.invocation.card_id = Some("fresh".into());
        let lane = CodexFlowLane::new(&[dispatches[0].clone(), duplicate], None, 130_000);
        assert_eq!(lane.active.len(), 1);
        assert_eq!(lane.active[0].title, "fresh");
    }

    #[test]
    fn phase_classes_and_tooltip() {
        use CodexFlowPhase as P;
        for phase in [P::Working, P::Reviewing, P::Pending] {
            assert_eq!(status_class(phase), StatusClass::Active);
        }
        for phase in [P::Passed, P::NoChanges] {
            assert_eq!(status_class(phase), StatusClass::Success);
        }
        for phase in [
            P::NeedsChanges,
            P::TestsFailed,
            P::TestsUnverified,
            P::Partial,
        ] {
            assert_eq!(status_class(phase), StatusClass::Warning);
        }
        for phase in [P::Blocked, P::Error, P::Interrupted] {
            assert_eq!(status_class(phase), StatusClass::Error);
        }
        let mut item = card("a", P::Working, 1_000, &[]);
        item.activity = Some("Doing\nwork".into());
        item.test_status = Some("passed".into());
        item.review_status = Some("passed".into());
        let lane = CodexFlowLane::new(
            &[],
            Some(&CodexFlowSnapshot {
                cards: vec![item],
                unresolved: vec![],
            }),
            241_000,
        );
        let tooltip = lane.active[0].tooltip(241_000);
        assert_eq!(tooltip.lines().count(), 4);
        assert!(tooltip.contains("Working · Sol (medium) · attempt 2"));
        assert!(tooltip.contains("Tests passed · Review passed"));
    }

    #[test]
    fn first_seen_keeps_late_turn_dispatch_pending_and_uncovered_dispatches_visible() {
        let late = dispatch("late", "late", 0);
        let now = 600_000;
        let snapshot = CodexFlowSnapshot {
            cards: vec![],
            unresolved: vec![CodexFlowUnresolved {
                key: "late".into(),
                card_id: None,
                project_key: None,
                reason: "No record yet".into(),
            }],
        };
        let first_seen = HashMap::from([(String::from("late"), now - 1_000)]);
        let lane = CodexFlowLane::new_with_first_seen(
            &[late.clone()],
            Some(&snapshot),
            now,
            Some(&first_seen),
        );
        assert_eq!(lane.active[0].phase, CodexFlowPhase::Pending);

        let uncovered = dispatch("uncovered", "uncovered", now);
        let lane = CodexFlowLane::new(&[uncovered], Some(&CodexFlowSnapshot::default()), now);
        assert_eq!(lane.active[0].title, "uncovered");
        assert_eq!(lane.active[0].phase, CodexFlowPhase::Pending);
    }

    #[test]
    fn transient_rows_merge_only_within_one_repo_and_workdir() {
        let mut other_repo = dispatch("other", "shared", 2);
        other_repo.invocation.repo = Some("../other".into());
        let mut resume = dispatch("resume", "feedback", 3);
        resume.invocation.action = CodexFlowAction::Resume;
        resume.invocation.card_id = Some("shared".into());
        let dispatches = vec![dispatch("task", "shared", 1), other_repo, resume];
        // Before any snapshot, the task and its resume share a row; the other
        // repository's same-ID dispatch keeps its own.
        let lane = CodexFlowLane::new(&dispatches, None, 10);
        let keys: Vec<_> = lane.active.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, ["task", "other"]);
        // Once the task is a card, the uncovered resume from the same place
        // belongs to it, while the other repository's dispatch still shows.
        let snapshot = CodexFlowSnapshot {
            cards: vec![card("shared", CodexFlowPhase::Working, 5, &["task"])],
            unresolved: vec![],
        };
        let lane = CodexFlowLane::new(&dispatches, Some(&snapshot), 10);
        let keys: Vec<_> = lane.active.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys.len(), 2, "{keys:?}");
        assert!(
            keys.contains(&"other") && !keys.contains(&"resume"),
            "{keys:?}"
        );
    }
}
