//! Native Codex goal commands and their app-server representation.

use serde_json::{Value, json};
use zeron_proto::invocation::{Invocation, invocation_links, invocation_prompt, leading_command};

use crate::HarnessError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GoalCommand {
    Get,
    Set { objective: String },
    Pause,
    Resume,
    Clear,
}

pub(super) fn parse(text: &str) -> Result<Option<GoalCommand>, HarnessError> {
    let decoded = invocation_prompt(text);
    let Some(("goal", args)) = leading_command(&decoded) else {
        return Ok(None);
    };
    if invocation_links(text)
        .iter()
        .any(|(_, invocation)| matches!(invocation, Invocation::Skill { .. }))
    {
        return Err(HarnessError::Protocol(
            "Codex goals cannot include skill selections; send them in a separate prompt".into(),
        ));
    }
    let command = if args.is_empty() {
        GoalCommand::Get
    } else if args.eq_ignore_ascii_case("pause") {
        GoalCommand::Pause
    } else if args.eq_ignore_ascii_case("resume") {
        GoalCommand::Resume
    } else if args.eq_ignore_ascii_case("clear") {
        GoalCommand::Clear
    } else if args.eq_ignore_ascii_case("edit") {
        return Err(HarnessError::Protocol(
            "Use /goal <new objective> to edit the goal in Zeron".into(),
        ));
    } else {
        if args.chars().count() > 4_000 {
            return Err(HarnessError::Protocol(
                "Codex goal objectives must be at most 4,000 characters".into(),
            ));
        }
        GoalCommand::Set {
            objective: args.to_owned(),
        }
    };
    Ok(Some(command))
}

impl GoalCommand {
    pub(super) fn request(&self, thread_id: &str) -> (&'static str, Value) {
        match self {
            Self::Get => ("thread/goal/get", json!({ "threadId": thread_id })),
            Self::Set { objective } => (
                "thread/goal/set",
                json!({ "threadId": thread_id, "objective": objective, "status": "active", "origin": "user" }),
            ),
            Self::Pause => (
                "thread/goal/set",
                json!({ "threadId": thread_id, "status": "paused", "origin": "user" }),
            ),
            Self::Resume => (
                "thread/goal/set",
                json!({ "threadId": thread_id, "status": "active", "origin": "user" }),
            ),
            Self::Clear => (
                "thread/goal/clear",
                json!({ "threadId": thread_id, "origin": "user" }),
            ),
        }
    }

    pub(super) fn starts_work(&self) -> bool {
        matches!(self, Self::Set { .. } | Self::Resume)
    }
}

/// Decode only explicit goal snapshots; malformed responses must not clear state.
pub(super) fn snapshot(value: &Value) -> Option<Option<zeron_proto::GoalSnapshot>> {
    let goal = value.get("goal")?;
    if goal.is_null() {
        Some(None)
    } else {
        serde_json::from_value(goal.clone()).ok().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_controls_and_objective_without_reinterpreting_flags() {
        assert_eq!(parse("/goal").unwrap(), Some(GoalCommand::Get));
        assert_eq!(parse(" /goal PAUSE ").unwrap(), Some(GoalCommand::Pause));
        assert_eq!(parse("/goal Resume").unwrap(), Some(GoalCommand::Resume));
        assert_eq!(parse("/goal CLEAR").unwrap(), Some(GoalCommand::Clear));
        assert!(parse("/goal edit").is_err());
        assert_eq!(
            parse("/goal --tokens 98.5K improve coverage").unwrap(),
            Some(GoalCommand::Set {
                objective: "--tokens 98.5K improve coverage".into(),
            })
        );
        assert_eq!(
            parse("/goal pause later").unwrap(),
            Some(GoalCommand::Set {
                objective: "pause later".into(),
            })
        );
        for text in ["other /goal work", "    /goal work", "/goals work"] {
            assert_eq!(parse(text).unwrap(), None, "{text:?}");
        }
    }

    #[test]
    fn counts_unicode_characters_and_rejects_selected_skills() {
        let objective = "月".repeat(4_000);
        assert!(matches!(
            parse(&format!("/goal {objective}")).unwrap(),
            Some(GoalCommand::Set { .. })
        ));
        assert!(parse(&format!("/goal {objective}月")).is_err());
        let skill = Invocation::Skill {
            name: "test".into(),
            path: "/repo/test/SKILL.md".into(),
            command: None,
        };
        assert!(parse(&format!("/goal use {}", skill.link())).is_err());
        let command = Invocation::Command {
            name: "goal".into(),
        };
        assert!(matches!(
            parse(&format!("{} work", command.link())).unwrap(),
            Some(GoalCommand::Set { .. })
        ));
    }

    #[test]
    fn requests_include_user_provenance_and_expected_status() {
        let cases = [
            (
                GoalCommand::Get,
                "thread/goal/get",
                json!({"threadId":"t"}),
                false,
            ),
            (
                GoalCommand::Set {
                    objective: "finish".into(),
                },
                "thread/goal/set",
                json!({"threadId":"t","objective":"finish","status":"active","origin":"user"}),
                true,
            ),
            (
                GoalCommand::Pause,
                "thread/goal/set",
                json!({"threadId":"t","status":"paused","origin":"user"}),
                false,
            ),
            (
                GoalCommand::Resume,
                "thread/goal/set",
                json!({"threadId":"t","status":"active","origin":"user"}),
                true,
            ),
            (
                GoalCommand::Clear,
                "thread/goal/clear",
                json!({"threadId":"t","origin":"user"}),
                false,
            ),
        ];
        for (command, method, params, starts_work) in cases {
            assert_eq!(command.request("t"), (method, params));
            assert_eq!(command.starts_work(), starts_work);
        }
    }

    #[test]
    fn parses_goal_snapshot_and_explicit_clear() {
        let value = json!({"goal":{"objective":"finish","status":"active","tokensUsed":10,"tokenBudget":100,"timeUsedSeconds":2}});
        let goal = snapshot(&value).unwrap().unwrap();
        assert_eq!((goal.tokens_used, goal.token_budget, goal.time_used_seconds), (10, Some(100), 2));
        assert_eq!(snapshot(&json!({"goal":null})), Some(None));
        assert_eq!(snapshot(&json!({})), None);
    }
}
