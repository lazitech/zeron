use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;
use zeron_doc::{MessagePart, MessageRole, MessageStatus, SessionMessageEntry};
use zeron_proto::agent::ToolCall;
use zeron_proto::codex_flow::{CodexFlowPhase, CodexFlowTranscriptFrame};

use super::{
    CARD_LIMIT, EVENT_LIMIT, JSON_LIMIT, Roots, card_dir, read_bounded, read_record, read_tail,
    safe_path, unwrap_command,
};

fn string<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The most attempts one transcript frame shows, newest last.
const ATTEMPT_LIMIT: u32 = 20;

fn timestamp(path: &Path, fallback: i64) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).timestamp_millis())
        .unwrap_or(fallback)
}

fn entry(
    id: String,
    role: MessageRole,
    created_at: i64,
    status: MessageStatus,
    parts: Vec<MessagePart>,
) -> SessionMessageEntry {
    SessionMessageEntry {
        id,
        role,
        parts,
        created_at,
        device_id: String::new(),
        status: Some(status),
        continuation_of: None,
        duration_ms: None,
    }
}

fn tool(
    id: String,
    call: ToolCall,
    completed: bool,
    failed: bool,
    output: Option<String>,
) -> MessagePart {
    MessagePart::Tool {
        id,
        call,
        is_error: failed,
        resolved: completed,
        output,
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
        chats: Vec::new(),
        privacy_suppressed: false,
        execution_key: None,
    }
}

fn receipt_text(text: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        let label = match string(&v, "status") {
            "done" => "Done",
            "partial" => "Partial",
            "blocked" => "Blocked",
            _ => return text.to_owned(),
        };
        let summary = string(&v, "summary");
        return if summary.is_empty() {
            label.to_owned()
        } else {
            format!("{label}: {summary}")
        };
    }
    text.to_owned()
}

fn relative_path(path: &str, worktree: &str) -> String {
    if !worktree.is_empty() {
        if let Ok(relative) = Path::new(path).strip_prefix(worktree) {
            return relative.to_string_lossy().into_owned();
        }
    }
    path.to_owned()
}

fn events_to_parts(events: &str, entry_id: &str, worktree: &str) -> Vec<MessagePart> {
    let mut parts = Vec::new();
    let mut positions = HashMap::<String, usize>::new();
    let mut started = false;
    for (line_no, line) in events.lines().enumerate() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let event_type = string(&event, "type");
        if event_type == "turn.started" {
            started = true;
            continue;
        }
        if event_type == "turn.failed" {
            let message = event
                .get("error")
                .map(|e| string(e, "message"))
                .unwrap_or("");
            parts.push(MessagePart::Text {
                id: format!("{entry_id}-turn-error-{line_no}"),
                text: format!("Error: {message}"),
            });
            continue;
        }
        if !event_type.starts_with("item.")
            && !matches!(
                event_type,
                "mcp_tool_call" | "web_search" | "todo_list" | "error"
            )
        {
            continue;
        }
        // Most events carry an `item`; the workflow also emits mcp/search,
        // todo and error records at the event root.
        let item = event.get("item").unwrap_or(&event);
        let item_id = if event.get("item").is_some() {
            string(item, "id").to_owned()
        } else {
            // Root events have no stable item id, so their line number keeps
            // the transcript parts deterministic across polls.
            format!("event-{line_no}")
        };
        if item_id.is_empty() {
            continue;
        }
        let id = format!("{entry_id}-{item_id}");
        let kind = string(item, "type");
        let completed = event_type == "item.completed" || string(item, "status") == "completed";
        let failed = string(item, "status") == "failed"
            || item
                .get("exit_code")
                .and_then(Value::as_i64)
                .is_some_and(|n| n != 0);
        let mut mapped = Vec::new();
        match kind {
            "agent_message" => mapped.push(MessagePart::Text {
                id: id.clone(),
                text: receipt_text(string(item, "text")),
            }),
            "reasoning" => mapped.push(MessagePart::Reasoning {
                id: id.clone(),
                text: string(item, "text").to_owned(),
            }),
            "command_execution" => mapped.push(tool(
                id.clone(),
                ToolCall::Exec {
                    command: unwrap_command(string(item, "command")),
                },
                completed,
                failed,
                zeron_doc::parts::summarize_tool_output(string(item, "aggregated_output")),
            )),
            "file_change" => {
                if let Some(changes) = item.get("changes").and_then(Value::as_array) {
                    for (index, change) in changes.iter().enumerate() {
                        let path = relative_path(string(change, "path"), worktree);
                        let call = match string(change, "kind") {
                            "add" => ToolCall::WriteFile {
                                path,
                                content: None,
                            },
                            "update" => ToolCall::EditFile {
                                path,
                                old_string: None,
                                new_string: None,
                            },
                            "delete" => ToolCall::ApplyPatch { path: Some(path) },
                            _ => continue,
                        };
                        mapped.push(tool(format!("{id}-{index}"), call, completed, failed, None));
                    }
                }
            }
            "mcp_tool_call" => mapped.push(tool(
                id.clone(),
                ToolCall::Mcp {
                    server: string(item, "server").to_owned(),
                    tool: string(item, "tool").to_owned(),
                    input: item.get("arguments").cloned(),
                },
                completed,
                failed,
                None,
            )),
            "web_search" => mapped.push(tool(
                id.clone(),
                ToolCall::WebSearch {
                    query: string(item, "query").to_owned(),
                },
                completed,
                failed,
                None,
            )),
            "error" if started => mapped.push(MessagePart::Text {
                id: id.clone(),
                text: format!("Error: {}", string(item, "message")),
            }),
            _ => {}
        }
        if event.get("item").is_none() {
            match event_type {
                "mcp_tool_call" => mapped.push(tool(
                    id.clone(),
                    ToolCall::Mcp {
                        server: string(&event, "server").to_owned(),
                        tool: string(&event, "tool").to_owned(),
                        input: event.get("arguments").cloned(),
                    },
                    completed,
                    failed,
                    None,
                )),
                "web_search" => mapped.push(tool(
                    id.clone(),
                    ToolCall::WebSearch {
                        query: string(&event, "query").to_owned(),
                    },
                    completed,
                    failed,
                    None,
                )),
                _ => {}
            }
        }
        for part in mapped {
            let key = match &part {
                MessagePart::Text { id, .. }
                | MessagePart::Reasoning { id, .. }
                | MessagePart::Tool { id, .. } => id.clone(),
                _ => unreachable!(),
            };
            if let Some(index) = positions.get(&key) {
                parts[*index] = part;
            } else {
                positions.insert(key, parts.len());
                parts.push(part);
            }
        }
    }
    parts
}

fn review_text(project: &Path, record: &Value) -> Option<String> {
    let review = record.get("card_review")?;
    let verdict = if !string(review, "review_status").is_empty() {
        string(review, "review_status")
    } else {
        string(review, "status")
    };
    let mut text = format!("Review: {verdict}");
    if let Some(path) = review
        .get("report")
        .and_then(Value::as_str)
        .and_then(|p| safe_path(project, Path::new(p)))
    {
        if let Some(report) =
            read_bounded(&path, JSON_LIMIT).and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            if let Some(findings) = report.get("findings").and_then(Value::as_array) {
                for finding in findings {
                    let claim = string(finding, "claim").trim();
                    if claim.is_empty() {
                        continue;
                    }
                    let id = string(finding, "id").trim();
                    let file = string(finding, "file").trim();
                    let location = if file.is_empty() {
                        None
                    } else if let Some(line) = finding.get("line").and_then(Value::as_i64) {
                        Some(format!("{file}:{line}"))
                    } else if let Some(line) = finding.get("line").and_then(Value::as_u64) {
                        Some(format!("{file}:{line}"))
                    } else {
                        Some(file.to_owned())
                    };
                    let mut item = String::from("\n- ");
                    if !id.is_empty() {
                        item.push_str(&format!("**{id}**"));
                    }
                    if let Some(location) = location {
                        if !id.is_empty() {
                            item.push(' ');
                        }
                        item.push_str(&format!("`{location}`"));
                    }
                    if !id.is_empty() || !file.is_empty() {
                        item.push_str(": ");
                    }
                    item.push_str(claim);
                    text.push_str(&item);
                }
            }
        }
    }
    if let Some(commands) = review.get("test_commands").and_then(Value::as_array) {
        for command in commands {
            let code = command
                .get("exit_code")
                .map(Value::to_string)
                .unwrap_or_else(|| "unknown".into());
            text.push_str(&format!(
                "\nTest: {} (exit {code})",
                string(command, "command")
            ));
        }
    }
    Some(text)
}

pub fn transcript(
    roots: &Roots,
    project_key: &str,
    card_id: &str,
) -> Result<CodexFlowTranscriptFrame, String> {
    let dir = card_dir(roots, project_key, card_id)?;
    let project = roots.state.join("projects").join(project_key);
    let (record, card) = read_record(&project, &dir)?;
    let fallback = card
        .created_at
        .map(|t| t.timestamp_millis())
        .unwrap_or_default();
    let mut entries = Vec::new();
    // The record's attempt count is not trusted: show only the latest
    // attempts, and read each file only from inside the project.
    let first = card.attempts.saturating_sub(ATTEMPT_LIMIT - 1).max(1);
    for n in first..=card.attempts {
        let Some(attempt) = safe_path(&project, &dir.join(format!("attempt-{n}"))) else {
            continue;
        };
        let card_path = safe_path(&project, &attempt.join("card.md"));
        let created_at = card_path
            .as_deref()
            .map_or(fallback, |path| timestamp(path, fallback));
        let user_id = format!("codex-flow-{card_id}-a{n}-card");
        let user = entry(
            user_id.clone(),
            MessageRole::User,
            created_at,
            MessageStatus::Complete,
            vec![MessagePart::Text {
                id: format!("{user_id}-text"),
                text: card_path
                    .as_deref()
                    .and_then(|path| read_bounded(path, CARD_LIMIT))
                    .unwrap_or_default(),
            }],
        );
        let worker_id = format!("codex-flow-{card_id}-a{n}-worker");
        let events = safe_path(&project, &attempt.join("receipt.json.events.jsonl"))
            .and_then(|path| read_tail(&path, EVENT_LIMIT))
            .unwrap_or_default();
        let parts = events_to_parts(&events, &worker_id, string(&record, "worktree"));
        let status = if card.phase == CodexFlowPhase::Working && n == card.attempts {
            MessageStatus::Streaming
        } else {
            MessageStatus::Complete
        };
        let worker = entry(worker_id, MessageRole::Assistant, created_at, status, parts);
        entries.push(serde_json::to_value(user).map_err(|e| e.to_string())?);
        entries.push(serde_json::to_value(worker).map_err(|e| e.to_string())?);
    }
    if let Some(text) = review_text(&project, &record) {
        let id = format!("codex-flow-{card_id}-review");
        let review = entry(
            id.clone(),
            MessageRole::Assistant,
            fallback,
            MessageStatus::Complete,
            vec![MessagePart::Text {
                id: format!("{id}-text"),
                text,
            }],
        );
        entries.push(serde_json::to_value(review).map_err(|e| e.to_string())?);
    }
    Ok(CodexFlowTranscriptFrame {
        entries,
        worktree: record["worktree"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(str::to_owned),
        live: card.phase.is_active(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn converts_recorded_two_attempts_and_review() {
        let temp = tempfile::tempdir().unwrap();
        let roots = Roots {
            state: temp.path().to_path_buf(),
            home: temp.path().to_path_buf(),
        };
        let key = "0123456789abcdefabcd";
        let dir = temp
            .path()
            .join("projects")
            .join(key)
            .join("cards/leap-year");
        for n in 1..=2 {
            let attempt = dir.join(format!("attempt-{n}"));
            fs::create_dir_all(&attempt).unwrap();
            let (card, events) = match n {
                1 => (
                    include_str!("fixtures/leap-year/card-1.md"),
                    include_str!("fixtures/leap-year/events-1.jsonl"),
                ),
                _ => (
                    include_str!("fixtures/leap-year/card-2.md"),
                    include_str!("fixtures/leap-year/events-2.jsonl"),
                ),
            };
            fs::write(attempt.join("card.md"), card).unwrap();
            fs::write(attempt.join("receipt.json.events.jsonl"), events).unwrap();
        }
        let report = dir.join("review.json");
        fs::write(
            &report,
            json!({"findings":[
                {"id":"F1","claim":"First finding","file":"crates/engine/src/codex_flow/transcript.rs","line":276},
                {"claim":"Second finding","file":"crates/engine/src/codex_flow.rs","line":91}
            ]}).to_string(),
        )
        .unwrap();
        fs::write(dir.join("record.json"), json!({"id":"leap-year","status":"done","role":"sol","attempts":2,"created":"2026-11-22T09:18:36+00:00","card_review":{"status":"needs_changes","report":report,"test_commands":[{"command":"test it","exit_code":1}]}}).to_string()).unwrap();
        let frame = transcript(&roots, key, "leap-year").unwrap();
        assert!(!frame.live);
        assert_eq!(frame.worktree, None);
        let mut record: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("record.json")).unwrap()).unwrap();
        record["worktree"] = json!("/work/card");
        fs::write(dir.join("record.json"), record.to_string()).unwrap();
        assert_eq!(
            transcript(&roots, key, "leap-year")
                .unwrap()
                .worktree
                .as_deref(),
            Some("/work/card")
        );
        assert_eq!(frame.entries.len(), 5);
        // The UI decodes the wire frame into the same entry type its
        // subagent tabs render; nothing may be lost or rejected on the way.
        let wire: zeron_proto::codex_flow::CodexFlowTranscriptFrame =
            serde_json::from_str(&serde_json::to_string(&frame).unwrap()).unwrap();
        let decoded: Vec<SessionMessageEntry> =
            serde_json::from_value(Value::Array(wire.entries.clone())).unwrap();
        assert_eq!(decoded.len(), 5);
        assert_eq!(
            serde_json::to_value(&decoded).unwrap(),
            Value::Array(wire.entries)
        );
        assert_eq!(frame.entries[0]["id"], "codex-flow-leap-year-a1-card");
        assert_eq!(frame.entries[2]["role"], "user");
        assert!(
            frame.entries[0]["parts"][0]["text"]
                .as_str()
                .unwrap()
                .contains("is_leap_year")
        );
        assert!(
            frame.entries[1]["parts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["kind"] == "tool")
        );
        assert!(
            frame.entries[3]["parts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["text"].as_str().is_some_and(|s| s.starts_with("Done:")))
        );
        let review = frame.entries[4]["parts"][0]["text"].as_str().unwrap();
        assert!(review.contains("First finding") && review.contains("Second finding"));
        assert!(review.contains("crates/engine/src/codex_flow/transcript.rs:276"));
        assert!(review.contains("test it (exit 1)"));
    }

    #[test]
    fn upserts_events_and_ignores_startup_warnings() {
        let events = r#"{"type":"item.completed","item":{"id":"warning","type":"error","message":"startup"}}
{"type":"turn.started"}
{"type":"item.started","item":{"id":"cmd","type":"command_execution","command":"/usr/bin/zsh -lc 'ls'","status":"in_progress"}}
{"type":"item.completed","item":{"id":"cmd","type":"command_execution","command":"/usr/bin/zsh -lc 'ls'","status":"failed","exit_code":2,"aggregated_output":"bad"}}
{"type":"item.completed","item":{"id":"files","type":"file_change","changes":[{"path":"/work/a","kind":"update"},{"path":"/work/b","kind":"delete"}]}}
{"type":"item.completed","item":{"id":"err","type":"error","message":"failed"}}
"#;
        let parts = events_to_parts(events, "entry", "/work");
        assert_eq!(parts.len(), 4);
        match &parts[0] {
            MessagePart::Tool {
                call: ToolCall::Exec { command },
                resolved,
                is_error,
                output,
                ..
            } => {
                assert_eq!(command, "ls");
                assert!(*resolved && *is_error);
                assert_eq!(output.as_deref(), Some("bad"));
            }
            other => panic!("unexpected part: {other:?}"),
        }
        assert!(
            matches!(&parts[1], MessagePart::Tool { call: ToolCall::EditFile { path, .. }, .. } if path == "a")
        );
        assert!(matches!(&parts[3], MessagePart::Text { text, .. } if text == "Error: failed"));
    }

    #[cfg(unix)]
    #[test]
    fn bounds_attempts_and_keeps_reads_inside_the_project() {
        let temp = tempfile::tempdir().unwrap();
        let roots = Roots {
            state: temp.path().join("state"),
            home: temp.path().to_path_buf(),
        };
        let key = "0123456789abcdefabcd";
        let dir = roots.state.join("projects").join(key).join("cards/huge");
        let previous = dir.join(format!("attempt-{}", u32::MAX - 1));
        let latest = dir.join(format!("attempt-{}", u32::MAX));
        fs::create_dir_all(&previous).unwrap();
        fs::create_dir_all(&latest).unwrap();
        fs::write(previous.join("card.md"), "Previous card").unwrap();
        let secret = temp.path().join("secret.md");
        fs::write(&secret, "outside secret").unwrap();
        std::os::unix::fs::symlink(&secret, latest.join("card.md")).unwrap();
        fs::write(
            dir.join("record.json"),
            json!({"id": "huge", "status": "done", "role": "sol", "attempts": u32::MAX,
                   "created": "2026-11-22T09:18:36+00:00"})
            .to_string(),
        )
        .unwrap();
        // A malformed attempt count costs at most ATTEMPT_LIMIT iterations.
        let frame = transcript(&roots, key, "huge").unwrap();
        assert_eq!(frame.entries.len(), 4);
        assert_eq!(frame.entries[0]["parts"][0]["text"], "Previous card");
        // The symlinked card resolves outside the project and is not read.
        assert_eq!(frame.entries[2]["parts"][0]["text"], "");
        assert!(
            !serde_json::to_string(&frame)
                .unwrap()
                .contains("outside secret")
        );
    }

    #[test]
    fn rejects_invalid_ids() {
        let temp = tempfile::tempdir().unwrap();
        let roots = Roots {
            state: temp.path().to_path_buf(),
            home: temp.path().to_path_buf(),
        };
        assert!(transcript(&roots, "../bad", "card").is_err());
        assert!(transcript(&roots, "0123456789abcdefabcd", "../bad").is_err());
    }
}
