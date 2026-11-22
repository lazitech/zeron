//! Compact statistics for Codex rollouts compressed by Codex itself.
//!
//! Wake currently discovers only JSONL files. Read compressed rollouts
//! directly so transcript contents never need to be expanded onto disk.
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;
use wake_core::models::{AgentId, SessionFileRef};

use super::NativeSessionSummary;
use crate::native_token_usage::codex::{RolloutUsage, to_epoch_ms};

pub(super) fn compressed_files(roots: &[PathBuf]) -> Result<Vec<SessionFileRef>> {
    let mut files = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let mut dirs = vec![root.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir).with_context(|| format!("read {}", dir.display()))? {
                let entry = entry?;
                let kind = entry.file_type()?;
                let path = entry.path();
                if kind.is_dir() {
                    dirs.push(path);
                } else if kind.is_file() {
                    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    let Some(stem) = name.strip_suffix(".jsonl.zst") else {
                        continue;
                    };
                    let Some(rest) = stem.strip_prefix("rollout-") else {
                        continue;
                    };
                    if rest.len() <= 20
                        || rest.as_bytes().get(10) != Some(&b'T')
                        || rest.get(20..).is_none()
                    {
                        continue;
                    }
                    // When both representations exist, Wake owns the plain file.
                    if path
                        .with_extension("")
                        .metadata()
                        .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
                    {
                        continue;
                    }
                    let metadata = entry.metadata()?;
                    let mtime_ms = metadata
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
                        .unwrap_or(0);
                    files.push(SessionFileRef {
                        agent: AgentId::Codex,
                        native_id: rest[20..].to_string(),
                        file_path: path.to_string_lossy().into_owned(),
                        mtime_ms,
                        size: metadata.len().min(i64::MAX as u64) as i64,
                    });
                }
            }
        }
    }
    Ok(files)
}

pub(super) fn parse_summary(
    file_ref: &SessionFileRef,
    fingerprint: &str,
    roots: &[PathBuf],
) -> Result<Option<NativeSessionSummary>> {
    let file = File::open(&file_ref.file_path)?;
    let reader = BufReader::with_capacity(1 << 20, zstd::stream::read::Decoder::new(file)?);
    let mut created_at_ms = 0;
    let mut updated_at_ms = 0;
    let mut project_path = None;
    let mut model = None;
    let mut prompts = Vec::new();
    let mut fallback_prompts = Vec::new();
    let mut messages = 0u64;
    let mut saw_meta = false;
    let mut inherited_until = None;
    let mut spawned = false;
    let mut unknown_line_count = 0u32;
    let mut usage = RolloutUsage::default();

    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(row) = serde_json::from_str::<Value>(&line) else {
            unknown_line_count = unknown_line_count.saturating_add(1);
            continue;
        };
        usage.record(&row);
        let ts = row.get("timestamp").map(to_epoch_ms).unwrap_or(0);
        if ts > 0 {
            if created_at_ms == 0 {
                created_at_ms = ts;
            }
            updated_at_ms = updated_at_ms.max(ts);
        }
        let kind = row.get("type").and_then(Value::as_str).unwrap_or("");
        let Some(payload) = row.get("payload") else {
            continue;
        };
        if kind == "session_meta" && !saw_meta {
            saw_meta = true;
            let source = payload.get("source");
            spawned = source
                .and_then(|v| v.pointer("/subagent/thread_spawn"))
                .is_some();
            let thread_source = payload.get("thread_source").and_then(Value::as_str);
            if (source.is_some_and(Value::is_object) && !spawned)
                || (!source.is_some_and(Value::is_object)
                    && matches!(
                        thread_source,
                        Some("subagent" | "guardian_review" | "memory_consolidation")
                    ))
            {
                return Ok(None);
            }
            inherited_until = payload
                .get("subagent_history_start_ordinal")
                .and_then(Value::as_i64);
            project_path = payload
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|path| !path.trim().is_empty())
                .map(str::to_owned);
        }
        if kind == "turn_context" {
            if project_path.is_none() {
                project_path = payload
                    .get("cwd")
                    .and_then(Value::as_str)
                    .filter(|path| !path.trim().is_empty())
                    .map(str::to_owned);
            }
            if let Some(m) = payload
                .get("model")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
            {
                model = Some(m.to_owned());
            }
        }
        // Spawned threads contain copied parent messages. When Codex supplies
        // the boundary, only count messages at or beyond its ordinal.
        if spawned
            && match inherited_until {
                Some(start) => row
                    .get("ordinal")
                    .and_then(Value::as_i64)
                    .is_none_or(|n| n < start),
                None => ts > 0 && ts < created_at_ms,
            }
        {
            continue;
        }
        if kind == "response_item" && payload.get("type").and_then(Value::as_str) == Some("message")
        {
            messages = messages.saturating_add(1);
            if payload.get("role").and_then(Value::as_str) == Some("user") {
                let content = payload.get("content").and_then(Value::as_array);
                let genuine = content.is_some_and(|blocks| {
                    blocks.iter().any(|block| {
                        block
                            .get("text")
                            .and_then(Value::as_str)
                            .is_some_and(|text| {
                                let text = text.trim();
                                !text.is_empty() && !text.starts_with("<user_action")
                            })
                            || block
                                .get("type")
                                .and_then(Value::as_str)
                                .is_some_and(|kind| kind == "input_image")
                    })
                });
                if genuine {
                    prompts.push(ts);
                }
            }
        } else if kind == "event_msg"
            && payload.get("type").and_then(Value::as_str) == Some("user_message")
        {
            if payload
                .get("message")
                .and_then(Value::as_str)
                .is_some_and(|text| {
                    !text.trim().is_empty() && !text.trim_start().starts_with("<user_action")
                })
            {
                fallback_prompts.push(ts);
            }
        }
    }
    if prompts.is_empty() {
        prompts = fallback_prompts;
    }
    let prompt_count = prompts.len() as u64;
    prompts.retain(|ts| *ts > 0);
    prompts.sort_unstable();
    let token_usage_events = usage.into_events();
    let tokens_used = (!token_usage_events.is_empty()).then(|| {
        token_usage_events
            .iter()
            .fold(0u64, |sum, event| sum.saturating_add(event.tokens))
    });
    let project_name = project_path
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let archived = roots.iter().any(|root| {
        root.file_name()
            .is_some_and(|name| name == "archived_sessions")
            && Path::new(&file_ref.file_path).starts_with(root)
    });
    let created_at_ms = if created_at_ms > 0 {
        created_at_ms
    } else {
        file_ref.mtime_ms
    };
    Ok(Some(NativeSessionSummary {
        key: format!("codex:{}:{}", file_ref.native_id, created_at_ms),
        agent: "codex".into(),
        native_id: file_ref.native_id.clone(),
        source: "codex".into(),
        source_path: file_ref.file_path.clone(),
        source_fingerprint: fingerprint.into(),
        source_mtime_ms: file_ref.mtime_ms,
        source_size_bytes: file_ref.size.max(0) as u64,
        project_path,
        project_name,
        model,
        archived,
        created_at_ms,
        updated_at_ms,
        prompts: prompt_count,
        prompt_timestamps_ms: prompts,
        tokens_used,
        token_usage_events,
        token_usage_failed: false,
        message_count: messages,
        unknown_line_count,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const NAME: &str = "rollout-2026-11-12T00-07-12-01234567-89ab-cdef-0123-456789abcdef.jsonl";

    fn write_compressed(path: &Path, content: &str) {
        let mut encoder =
            zstd::stream::write::Encoder::new(File::create(path).unwrap(), 1).unwrap();
        encoder.write_all(content.as_bytes()).unwrap();
        encoder.finish().unwrap();
    }

    #[test]
    fn discovers_refreshes_and_deduplicates_compressed_rollouts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("sessions");
        let nested = root.join("2026/11/12");
        fs::create_dir_all(&nested).unwrap();
        let plain = nested.join(NAME);
        let compressed = nested.join(format!("{NAME}.zst"));
        let input = concat!(
            "{\"timestamp\":\"2026-11-12T00:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/tmp/project\",\"source\":\"cli\"}}\n",
            "{\"timestamp\":\"2026-11-12T00:01:00Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"hello\"}]}}\n",
            "{\"timestamp\":\"2026-11-12T00:02:00Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"total_tokens\":123}}}}\n"
        );
        write_compressed(&compressed, input);
        let refs = compressed_files(std::slice::from_ref(&root)).unwrap();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].native_id, "01234567-89ab-cdef-0123-456789abcdef");
        let fingerprint = super::super::source_fingerprint(&refs[0]);
        let summary = parse_summary(&refs[0], &fingerprint, std::slice::from_ref(&root))
            .unwrap()
            .unwrap();
        assert_eq!(summary.tokens_used, Some(123));
        assert_eq!(summary.prompts, 1);
        assert_eq!(summary.token_usage_events.len(), 1);
        assert_eq!(summary.project_path.as_deref(), Some("/tmp/project"));
        assert!(!summary.archived);

        let mut candidates = std::collections::BTreeMap::new();
        let mut other_copy = summary.clone();
        other_copy.created_at_ms += 1;
        other_copy.key.push_str(":copy");
        other_copy.source_mtime_ms += 1;
        super::super::insert_candidate(&mut candidates, summary);
        super::super::insert_candidate(&mut candidates, other_copy.clone());
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates.into_values().next(), Some(other_copy));

        // A changed compressed source invalidates the cached compact summary.
        write_compressed(&compressed, &format!("{input}{}", " ".repeat(2000)));
        let refreshed = compressed_files(std::slice::from_ref(&root)).unwrap();
        assert_ne!(fingerprint, super::super::source_fingerprint(&refreshed[0]));
        fs::write(&plain, input).unwrap();
        assert!(compressed_files(&[root]).unwrap().is_empty());
    }

    #[test]
    fn excludes_internal_threads_and_marks_archive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("archived_sessions");
        fs::create_dir(&root).unwrap();
        let path = root.join(format!("{NAME}.zst"));
        write_compressed(
            &path,
            "{\"timestamp\":\"2026-11-12T00:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"source\":{\"subagent\":{\"other\":\"guardian\"}}}}\n",
        );
        let refs = compressed_files(std::slice::from_ref(&root)).unwrap();
        assert!(
            parse_summary(&refs[0], "fingerprint", std::slice::from_ref(&root))
                .unwrap()
                .is_none()
        );
        write_compressed(
            &path,
            "{\"timestamp\":\"2026-11-12T00:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"source\":\"cli\"}}\n",
        );
        assert!(
            parse_summary(&refs[0], "fingerprint", &[root])
                .unwrap()
                .unwrap()
                .archived
        );
    }
}
