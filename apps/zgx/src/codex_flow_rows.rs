//! Read-only interpretation of codex-flow dispatches and card snapshots.
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use zeron_proto::codex_flow::{
    CodexFlowCard, CodexFlowDispatch, CodexFlowPhase, CodexFlowSnapshot,
};
use zeron_proto::codex_flow_command::parse_invocations;

/// Extract shell invocations from one serialized transcript entry.
pub(crate) fn dispatches(entry: &Value) -> Vec<CodexFlowDispatch> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let timestamp = entry["createdAt"].as_i64().unwrap_or_default();
    for part in entry["parts"].as_array().into_iter().flatten() {
        if part["kind"].as_str() != Some("tool") || part["call"]["kind"].as_str() != Some("exec") {
            continue;
        }
        let (Some(id), Some(command)) = (part["id"].as_str(), part["call"]["command"].as_str())
        else {
            continue;
        };
        if !command.contains("codex-flow") {
            continue;
        }
        for (index, invocation) in parse_invocations(command).into_iter().enumerate() {
            let key = format!("{id}#{index}");
            if seen.insert(key.clone()) {
                found.push(CodexFlowDispatch {
                    key,
                    invocation,
                    dispatched_at_ms: timestamp,
                });
            }
        }
    }
    found
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodexFlowRow {
    pub key: String,
    pub title: String,
    pub phase: CodexFlowPhase,
    pub card: Option<CodexFlowCard>,
    pub started_at_ms: i64,
    pub updated_at_ms: i64,
    pub detail: Option<String>,
}

#[derive(Default)]
pub(crate) struct CodexFlowLane {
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
                // A newer invocation may not be in this snapshot yet. Let it
                // share this unresolved row only when its repo and workdir also
                // match; unresolved rows in the snapshot remain independent.
                placed.insert(scope(dispatch, &title));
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
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn extracts_shell_dispatches_once_per_tool_id() {
        let entry = serde_json::json!({"createdAt": 42, "parts": [
            {"id":"t", "kind":"tool", "call":{"kind":"exec", "command":"codex-flow-lite task sol cards/a.md & codex-flow-lite resume a feedback.md"}},
            {"id":"t", "kind":"tool", "call":{"kind":"exec", "command":"codex-flow-lite task sol cards/a.md & codex-flow-lite resume a feedback.md"}},
            {"id":"other", "kind":"tool", "call":{"kind":"read", "command":"codex-flow-lite task sol cards/x.md"}}
        ]});
        let found = dispatches(&entry);
        assert_eq!(
            found.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
            ["t#0", "t#1"]
        );
        assert_eq!(found[0].dispatched_at_ms, 42);
    }

    #[test]
    fn extracts_wrappers_but_not_status_review_or_ship() {
        let entry = serde_json::json!({"createdAt": 8, "parts": [
            {"id":"x", "kind":"tool", "call":{"kind":"exec", "command":"cd /tmp && env X=1 nohup bash -lc 'codex-flow-lite -C repo task sol cards/x.md' & codex-flow status && codex-flow review x && codex-flow ship x"}}
        ]});
        let found = dispatches(&entry);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].key, "x#0");
    }

    #[test]
    fn extracts_supported_wrappers_and_invocation_scope() {
        let command = "cd /repo && env X=1 command exec nohup time timeout 30 setsid nice -n 10 bash -lc 'codex-flow-lite --repo=sub task sol cards/x.md' & codex-flow -C /other resume y feedback.md";
        let entry = serde_json::json!({"createdAt": 1_762_000_000_000_i64, "parts": [
            {"id": "bash", "kind": "tool", "call": {"kind": "exec", "command": command}}
        ]});
        let found = dispatches(&entry);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].key, "bash#0");
        assert_eq!(found[0].invocation.repo.as_deref(), Some("sub"));
        assert_eq!(found[0].invocation.workdir.as_deref(), Some("/repo"));
        assert_eq!(found[1].key, "bash#1");
        assert_eq!(found[1].invocation.repo.as_deref(), Some("/other"));
        assert_eq!(found[1].invocation.card_id.as_deref(), Some("y"));
        assert!(
            found
                .iter()
                .all(|d| d.dispatched_at_ms == 1_762_000_000_000)
        );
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

    #[test]
    fn unresolved_id_merges_only_with_the_same_project() {
        let dispatches = vec![dispatch("a", "shared", 1), dispatch("b", "shared", 2)];
        let mut resolved = card("shared", CodexFlowPhase::Working, 5, &["a"]);
        resolved.project_key = "aaaaaaaaaaaaaaaaaaaa".into();
        let mut snapshot = CodexFlowSnapshot {
            cards: vec![resolved],
            unresolved: vec![CodexFlowUnresolved {
                key: "b".into(),
                card_id: Some("shared".into()),
                project_key: Some("bbbbbbbbbbbbbbbbbbbb".into()),
                reason: "Not a Git checkout".into(),
            }],
        };
        let lane = CodexFlowLane::new(&dispatches, Some(&snapshot), 10);
        assert_eq!(lane.active.len(), 1);
        assert_eq!(lane.attention.len(), 1);
        snapshot.unresolved[0].project_key = Some("aaaaaaaaaaaaaaaaaaaa".into());
        let lane = CodexFlowLane::new(&dispatches, Some(&snapshot), 10);
        assert_eq!(lane.active.len(), 1);
        assert!(lane.attention.is_empty());
    }

    #[test]
    fn uncovered_resume_shares_an_unresolved_row_only_in_its_scope() {
        let first = dispatch("task", "shared", 1);
        let mut resume = dispatch("resume", "feedback", 2);
        resume.invocation.action = CodexFlowAction::Resume;
        resume.invocation.card_id = Some("shared".into());
        let mut other = resume.clone();
        other.key = "other".into();
        other.invocation.workdir = Some("/another-checkout".into());
        let snapshot = CodexFlowSnapshot {
            cards: vec![],
            unresolved: vec![CodexFlowUnresolved {
                key: "task".into(),
                card_id: Some("shared".into()),
                project_key: None,
                reason: "No record yet".into(),
            }],
        };
        let lane = CodexFlowLane::new(&[first, resume, other], Some(&snapshot), 10);
        let keys: Vec<_> = lane.active.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, ["task", "other"]);
    }
}
