//! Codex Flow cards: the Codex workers an agent dispatches with
//! `codex-flow-lite` (the gongtou workflow: the agent writes task cards, a
//! Codex worker implements each card in its own worktree, and Sol reviews and
//! tests the result).
//!
//! A dispatch is a shell command on the dispatching chat's transcript, such as
//! `codex-flow-lite task <sol|astra> <card.md> [--base <ref>]` or
//! `codex-flow-lite resume <id> <feedback.md>`. The desktop finds the
//! dispatches in a chat's transcript, then watches their cards on the chat's
//! host with `WatchCodexFlowCards` ([`WatchCodexFlowCardsParams`]). The host
//! resolves each dispatch to its card. It finds codex-flow-lite's state
//! directory for the project, then uses the card's frontmatter `id` or file
//! stem. Whenever a card's record moves, the host streams a
//! [`CodexFlowSnapshot`]. `WatchCodexFlowTranscript`
//! ([`WatchCodexFlowTranscriptParams`]) streams one card's worker transcript
//! as [`CodexFlowTranscriptFrame`]s.
//!
//! codex-flow-lite keeps one record per card at
//! `<state root>/projects/<project key>/cards/<id>/record.json`. The state
//! root is `$CODEX_FLOW_STATE_HOME`, else `$XDG_STATE_HOME/codex-flow-lite`,
//! else `~/.local/state/codex-flow-lite`. The project key is the first 20 hex
//! digits of the SHA-256 of the checkout's absolute, resolved Git common
//! directory.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// What a dispatch command asks codex-flow-lite to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodexFlowAction {
    /// `task <role> <card>`: start a card in a new worktree.
    Task,
    /// `resume <id> <feedback>`: continue a card's worker with feedback.
    Resume,
}

/// One `codex-flow-lite task|resume` invocation, as written in a command
/// line. Paths keep their spelling: the host resolves relative paths, `~`,
/// `$HOME` and the gongtou `$drafts` convention against the chat's checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFlowInvocation {
    pub action: CodexFlowAction,
    /// `sol` or `astra`, lowercase, for a task; `None` for a resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The card file (task) or the feedback file (resume).
    pub file: String,
    /// The card a resume continues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
    /// `-C <dir>` or `--repo <dir>` given before the subcommand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The directory a literal `cd <dir>` earlier in the same command line
    /// moved to. Relative paths resolve from it, and so does the repository
    /// when no `-C` is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
    /// `--base <ref>` of a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

/// A dispatch on a transcript: one invocation and the tool call that ran it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFlowDispatch {
    /// The dispatch's stable key: `<tool part id>#<n>`, for the n-th
    /// (0-based) invocation in that tool call's command.
    pub key: String,
    pub invocation: CodexFlowInvocation,
    /// When the transcript entry holding the tool call was written (epoch
    /// ms).
    pub dispatched_at_ms: i64,
}

/// `WatchCodexFlowCards` params. The method is relay-forwardable: a desktop
/// watching a remote chat adds `targetDeviceId` (the chat's host).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchCodexFlowCardsParams {
    pub chat_id: String,
    /// The chat's dispatches, in transcript order.
    pub dispatches: Vec<CodexFlowDispatch>,
}

/// `WatchCodexFlowTranscript` params: one card, as a [`CodexFlowCard`]
/// named it. Relay-forwardable like [`WatchCodexFlowCardsParams`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchCodexFlowTranscriptParams {
    pub chat_id: String,
    /// [`CodexFlowCard::project_key`]; the host accepts only a
    /// [`valid_project_key`].
    pub project_key: String,
    /// [`CodexFlowCard::id`]; the host accepts only a [`valid_card_id`].
    pub card_id: String,
}

/// Where a card is in its lifecycle, derived from its record (see
/// [`CodexFlowPhase::from_record`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodexFlowPhase {
    /// The worker (Sol or Astra) is implementing the card.
    Working,
    /// The worker returned `done` with a commit; the card tests and Sol's
    /// review are running.
    Reviewing,
    /// Tests and review passed at the card's tip: ready to merge.
    Passed,
    /// The worker made no changes, so there is nothing to merge.
    NoChanges,
    /// Sol's review found problems to fix.
    NeedsChanges,
    /// The configured card tests failed.
    TestsFailed,
    /// The run produced no verifiable test evidence.
    TestsUnverified,
    /// The worker stopped partway. Its worktree and thread are kept, so it can
    /// resume.
    Partial,
    /// The worker reported a blocker.
    Blocked,
    /// The run or its review failed with an error.
    Error,
    /// The record says the card is still running, but no process holds the
    /// card's lock any more (the run was killed before it could finish).
    Interrupted,
    /// No record yet (just dispatched, or it never started), or a state this
    /// build does not know.
    #[serde(other)]
    Pending,
}

impl CodexFlowPhase {
    /// The phase a card record describes: its `status` and, once the worker
    /// is done, its `card_review.status` (absent while the review runs).
    pub fn from_record(status: &str, card_review: Option<&str>) -> Self {
        match status {
            "new" | "running" => Self::Working,
            "done" => match card_review {
                None => Self::Reviewing,
                Some("passed") => Self::Passed,
                Some("no_changes") => Self::NoChanges,
                Some("needs_changes") => Self::NeedsChanges,
                Some("tests_failed") => Self::TestsFailed,
                Some("tests_unverified") => Self::TestsUnverified,
                Some("error") => Self::Error,
                Some(_) => Self::Pending,
            },
            "partial" => Self::Partial,
            "blocked" => Self::Blocked,
            "error" => Self::Error,
            _ => Self::Pending,
        }
    }

    /// Work is still in progress: the worker, its tests or its review.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Working | Self::Reviewing | Self::Pending)
    }

    /// Settled cleanly: nothing left for the dispatcher to do but merge.
    pub fn is_success(self) -> bool {
        matches!(self, Self::Passed | Self::NoChanges)
    }

    /// Settled with something the dispatcher must look at.
    pub fn needs_attention(self) -> bool {
        !self.is_active() && !self.is_success()
    }

    /// A short label for the phase, in sentence case.
    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Reviewing => "Reviewing",
            Self::Passed => "Passed",
            Self::NoChanges => "No changes",
            Self::NeedsChanges => "Needs changes",
            Self::TestsFailed => "Tests failed",
            Self::TestsUnverified => "Tests unverified",
            Self::Partial => "Partial",
            Self::Blocked => "Blocked",
            Self::Error => "Error",
            Self::Interrupted => "Interrupted",
            Self::Pending => "Starting",
        }
    }
}

/// One card as its host reads it from codex-flow-lite's record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFlowCard {
    /// codex-flow-lite's project key (20 lowercase hex digits). The card's
    /// state lives under `projects/<key>/cards/<id>/`.
    pub project_key: String,
    /// The card ID (`[A-Za-z0-9][A-Za-z0-9_-]{0,62}`).
    pub id: String,
    /// The dispatches that resolved to this card (a task and its resumes),
    /// in transcript order.
    pub dispatch_keys: Vec<String>,
    pub phase: CodexFlowPhase,
    /// `sol` or `astra`.
    pub role: String,
    /// The worker's reasoning effort (`low` … `ultra`), when recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Worker runs so far: 1 for the first task, plus one per resume.
    pub attempts: u32,
    /// The card's branch, `codex-flow/card/<id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The card's base commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The card's tip commit (equal to `base` until the worker commits).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// When the card was created (the record's `created`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    /// When the latest attempt started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_started_at: Option<DateTime<Utc>>,
    /// When the card last showed progress: the newest of its record and
    /// the latest attempt's files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
    /// Whole seconds the latest finished attempt took (the record's
    /// `seconds`), including tests and review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_secs: Option<u64>,
    /// What the card is doing right now while it is active, as one line:
    /// the worker's latest command or message, `Running card tests`, or
    /// `Sol is reviewing`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// The worker's receipt summary, once it returned (at most a few
    /// hundred characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// `card_review.test_status`: `passed`, `failed`, `skipped`, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_status: Option<String>,
    /// `card_review.review_status`: `passed`, `needs_changes`, `skipped`, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_status: Option<String>,
    /// How many findings Sol's review reported, when its report lists them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub findings: Option<u32>,
    /// An error the run or its review recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// [`CodexFlowUnresolved::reason`] when the card has no `record.json` yet.
/// Shortly after a dispatch that is normal: the run has not written it.
pub const UNRESOLVED_NO_RECORD: &str = "No record yet";
/// [`CodexFlowUnresolved::reason`] when a `task` dispatch finds a record
/// created well before it: an earlier batch's card that this dispatch could
/// not have started (codex-flow-lite refuses a duplicate card ID).
pub const UNRESOLVED_CARD_IN_USE: &str = "Card ID already in use";

/// A dispatch the host could not match to a card record yet, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFlowUnresolved {
    /// [`CodexFlowDispatch::key`].
    pub key: String,
    /// The best guess at the card ID: a resume's ID, or the card file's
    /// frontmatter `id` or stem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
    /// The project the dispatch resolved to, when resolution got that far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_key: Option<String>,
    /// Why it is unresolved, e.g. `No record yet` or `Not a Git checkout`.
    pub reason: String,
}

/// One frame of `WatchCodexFlowCards`: every watched dispatch's card. A
/// new frame follows whenever any of them changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFlowSnapshot {
    /// One entry per resolved card, in order of first dispatch.
    pub cards: Vec<CodexFlowCard>,
    /// Dispatches without a readable record, in transcript order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<CodexFlowUnresolved>,
}

/// One frame of `WatchCodexFlowTranscript`: the card's whole worker
/// transcript, re-sent whenever it grows. Each entry is a
/// `zeron_doc::SessionMessageEntry` in its serde shape (proto does not depend
/// on the doc crate). The entries are the card text or feedback that opened
/// each attempt (role `user`), followed by that attempt's worker messages,
/// reasoning and tool calls (role `assistant`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFlowTranscriptFrame {
    pub entries: Vec<serde_json::Value>,
    /// The card's worktree, when its state records one. File links use this
    /// directory through the dispatching chat, never the synthetic doc ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// The card is still active, so more may follow.
    pub live: bool,
}

/// A codex-flow-lite project key: exactly 20 lowercase hex digits.
pub fn valid_project_key(key: &str) -> bool {
    key.len() == 20
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A codex-flow-lite card ID: `[A-Za-z0-9][A-Za-z0-9_-]{0,62}`.
pub fn valid_card_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_follow_the_record_lifecycle() {
        use CodexFlowPhase as P;
        assert_eq!(P::from_record("new", None), P::Working);
        assert_eq!(P::from_record("running", None), P::Working);
        // Done without a review: the tests and Sol are still running.
        assert_eq!(P::from_record("done", None), P::Reviewing);
        assert_eq!(P::from_record("done", Some("passed")), P::Passed);
        assert_eq!(P::from_record("done", Some("no_changes")), P::NoChanges);
        assert_eq!(
            P::from_record("done", Some("needs_changes")),
            P::NeedsChanges
        );
        assert_eq!(P::from_record("done", Some("tests_failed")), P::TestsFailed);
        assert_eq!(
            P::from_record("done", Some("tests_unverified")),
            P::TestsUnverified
        );
        assert_eq!(P::from_record("done", Some("error")), P::Error);
        assert_eq!(P::from_record("partial", None), P::Partial);
        assert_eq!(P::from_record("blocked", None), P::Blocked);
        assert_eq!(P::from_record("error", None), P::Error);
        assert_eq!(P::from_record("someday", None), P::Pending);
        assert_eq!(P::from_record("done", Some("someday")), P::Pending);
    }

    #[test]
    fn phase_groups_partition_every_phase() {
        use CodexFlowPhase as P;
        for phase in [
            P::Working,
            P::Reviewing,
            P::Passed,
            P::NoChanges,
            P::NeedsChanges,
            P::TestsFailed,
            P::TestsUnverified,
            P::Partial,
            P::Blocked,
            P::Error,
            P::Interrupted,
            P::Pending,
        ] {
            let groups = [
                phase.is_active(),
                phase.is_success(),
                phase.needs_attention(),
            ];
            assert_eq!(groups.iter().filter(|g| **g).count(), 1, "{phase:?}");
            assert!(!phase.label().is_empty());
        }
    }

    #[test]
    fn an_unknown_phase_from_a_newer_host_reads_as_pending() {
        let phase: CodexFlowPhase = serde_json::from_str(r#""merging""#).unwrap();
        assert_eq!(phase, CodexFlowPhase::Pending);
        assert_eq!(
            serde_json::to_string(&CodexFlowPhase::NeedsChanges).unwrap(),
            r#""needsChanges""#
        );
    }

    #[test]
    fn snapshots_round_trip_in_camel_case() {
        let snapshot = CodexFlowSnapshot {
            cards: vec![CodexFlowCard {
                project_key: "ce825d28e48449065779".into(),
                id: "lane-ui".into(),
                dispatch_keys: vec!["toolu_1#0".into()],
                phase: CodexFlowPhase::Working,
                role: "sol".into(),
                effort: Some("medium".into()),
                attempts: 1,
                branch: Some("codex-flow/card/lane-ui".into()),
                base: None,
                head: None,
                created_at: None,
                attempt_started_at: None,
                updated_at: None,
                elapsed_secs: None,
                activity: Some("Running cargo test".into()),
                summary: None,
                test_status: None,
                review_status: None,
                findings: None,
                error: None,
            }],
            unresolved: vec![CodexFlowUnresolved {
                key: "toolu_2#0".into(),
                card_id: Some("engine".into()),
                project_key: None,
                reason: "No record yet".into(),
            }],
        };
        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["cards"][0]["projectKey"], "ce825d28e48449065779");
        assert_eq!(json["cards"][0]["dispatchKeys"][0], "toolu_1#0");
        assert_eq!(json["unresolved"][0]["cardId"], "engine");
        let back: CodexFlowSnapshot = serde_json::from_value(json).unwrap();
        assert_eq!(back, snapshot);
    }

    #[test]
    fn keys_and_ids_follow_codex_flow_lite() {
        assert!(valid_project_key("ce825d28e48449065779"));
        assert!(!valid_project_key("CE825D28E48449065779"));
        assert!(!valid_project_key("ce825d28e4844906577"));
        assert!(!valid_project_key("../../../../etc/pass"));
        assert!(valid_card_id("empty-input"));
        assert!(valid_card_id("A_1"));
        assert!(!valid_card_id(""));
        assert!(!valid_card_id("-lead"));
        assert!(!valid_card_id("../x"));
        assert!(!valid_card_id(&"a".repeat(64)));
        assert!(valid_card_id(&"a".repeat(63)));
    }
}
