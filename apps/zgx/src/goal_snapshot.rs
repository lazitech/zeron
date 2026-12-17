//! The native goal carried by transcript watch frames for one chat.
use serde_json::Value as Json;
use zeron_proto::GoalSnapshot;
use zgx_script::Value;

/// Native control results can push an active reply outside the retained tail.
pub(crate) fn entry_in_flight(entry: &Json) -> bool {
    entry["status"].as_str() == Some("streaming")
        || entry["parts"].as_array().into_iter().flatten().any(|part| {
            part["kind"].as_str() == Some("tool") && part["resolved"].as_bool() == Some(false)
        })
}

pub(crate) const ATTACHMENTS_ERROR: &str = "Codex goal commands cannot include attachments; send them in a separate prompt";
pub(crate) const SKILLS_ERROR: &str = "Codex goals cannot include skill selections; send them in a separate prompt";

pub(crate) fn is_goal(harness: Option<&str>, prompt: &str) -> bool {
    if harness != Some("codex") { return false; }
    let decoded = zeron_proto::invocation::invocation_prompt(prompt);
    matches!(zeron_proto::invocation::leading_command(&decoded), Some(("goal", _)))
}

pub(crate) fn validate(prompt: &str, has_attachments: bool) -> Result<(), &'static str> {
    if has_attachments { return Err(ATTACHMENTS_ERROR); }
    if zeron_proto::invocation::invocation_links(prompt).iter().any(|(_, invocation)|
        matches!(invocation, zeron_proto::invocation::Invocation::Skill { .. })) {
        return Err(SKILLS_ERROR);
    }
    Ok(())
}

pub(crate) fn should_queue(
    running: bool,
    fresh: bool,
    is_goal: bool,
    running_harness: Option<&str>,
    requested_harness: Option<&str>,
) -> bool {
    let live_codex_goal = is_goal
        && running_harness == Some("codex")
        && requested_harness == running_harness;
    running && if is_goal { !live_codex_goal } else { !fresh }
}

#[derive(Default)]
pub(crate) struct Goal(Option<GoalSnapshot>);

impl Goal {
    /// Missing fields leave the last snapshot alone; explicit null clears it.
    pub(crate) fn apply_frame(&mut self, frame: &Json) -> bool {
        let Some(snapshot) = frame.get("goalSnapshot") else { return false };
        let next = if snapshot.is_null() {
            None
        } else if let Ok(goal) = serde_json::from_value(snapshot.clone()) {
            Some(goal)
        } else {
            return false;
        };
        if self.0 == next { return false; }
        self.0 = next;
        true
    }

    pub(crate) fn value(&self) -> Value {
        let Some(goal) = &self.0 else { return Value::Nil };
        Value::record(vec![
            ("objective", Value::from(goal.objective.as_str())),
            ("status", Value::from(goal.status.as_str())),
            ("tokens_used", Value::Num(goal.tokens_used as f64)),
            ("token_budget", goal.token_budget.map(|n| Value::Num(n as f64)).unwrap_or(Value::Nil)),
            ("time_used_seconds", Value::Num(goal.time_used_seconds as f64)),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot(status: &str, tokens: u64) -> Json {
        json!({"goalSnapshot": {"objective": "Ship it", "status": status,
            "tokensUsed": tokens, "tokenBudget": 100, "timeUsedSeconds": 12}})
    }

    #[test]
    fn snapshot_is_applied_updated_and_cleared() {
        let mut goal = Goal::default();
        goal.apply_frame(&snapshot("active", 5));
        assert_eq!(goal.0.as_ref().unwrap().tokens_used, 5);
        goal.apply_frame(&snapshot("paused", 9));
        assert_eq!(goal.0.as_ref().unwrap().status, "paused");
        assert_eq!(goal.0.as_ref().unwrap().tokens_used, 9);
        goal.apply_frame(&json!({"goalSnapshot": {"invalid": true}}));
        assert_eq!(goal.0.as_ref().unwrap().tokens_used, 9);
        goal.apply_frame(&json!({"goalSnapshot": null}));
        assert!(goal.0.is_none());
    }

    #[test]
    fn reopening_restores_snapshot_and_unrelated_frames_preserve_it() {
        let frame = snapshot("active", 42);
        let mut reopened = Goal::default();
        reopened.apply_frame(&frame);
        reopened.apply_frame(&json!({"since": true}));
        assert_eq!(reopened.0.as_ref().unwrap().tokens_used, 42);
        reopened.apply_frame(&json!({"goalSnapshot": {"objective": "x", "status": "paused", "tokensUsed": 1, "timeUsedSeconds": 2}}));
        assert_eq!(reopened.0.as_ref().unwrap().token_budget, None);
    }

    #[test]
    fn goal_commands_bypass_queue_but_other_prompts_do_not() {
        for prompt in ["/goal", "/goal pause", "/goal resume", "/goal clear", "/goal work"] {
            assert!(is_goal(Some("codex"), prompt));
            assert!(!should_queue(true, false, is_goal(Some("codex"), prompt), Some("codex"), Some("codex")));
        }
        assert!(should_queue(true, false, is_goal(Some("codex"), "ordinary prompt"), Some("codex"), Some("codex")));
        assert!(should_queue(true, false, is_goal(Some("claudeCode"), "/goal pause"), Some("claudeCode"), Some("claudeCode")));
        assert!(!is_goal(Some("codex"), "    /goal pause"));
        assert_eq!(validate("/goal", true), Err(ATTACHMENTS_ERROR));
        let skill = zeron_proto::invocation::Invocation::Skill {
            name: "test".into(), path: "/repo/test/SKILL.md".into(), command: None,
        };
        assert_eq!(validate(&format!("/goal use {}", skill.link()), false), Err(SKILLS_ERROR));
        let command = zeron_proto::invocation::Invocation::Command { name: "goal".into() };
        assert!(is_goal(Some("codex"), &format!("{} pause", command.link())));
    }

    #[test]
    fn goal_does_not_interrupt_a_different_or_unknown_running_provider() {
        let goal = is_goal(Some("codex"), "/goal pause");
        // The queued request retains the Codex config and waits for Claude's turn.
        assert!(should_queue(true, false, goal, Some("claude-code"), Some("codex")));
        assert!(should_queue(true, true, goal, Some("claude-code"), Some("codex")));
        assert!(should_queue(true, false, goal, None, Some("codex")));
        // A pending switch away from Codex must also wait for the current turn.
        assert!(should_queue(true, false, true, Some("codex"), Some("claude-code")));
        assert!(!should_queue(false, false, goal, Some("claude-code"), Some("codex")));
        assert!(!should_queue(true, true, false, Some("claude-code"), Some("codex")));
    }
}
