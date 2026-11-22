//! Claude's cache retains historical aggregates even after rollouts age out.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, NaiveDate};
use serde::Deserialize;

use super::UsageSessionInput;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ClaudeStatsCache {
    through: NaiveDate,
    tokens: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheFile {
    version: u32,
    last_computed_date: Option<NaiveDate>,
    model_usage: BTreeMap<String, ModelUsage>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ModelUsage {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_input_tokens: u64,
    cache_creation_input_tokens: u64,
}

impl ClaudeStatsCache {
    pub(crate) fn load(path: &Path) -> Result<Option<Self>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("open Claude Code statistics cache"),
        };
        Self::read(BufReader::new(file))
    }

    fn read(reader: impl io::Read) -> Result<Option<Self>> {
        let cache: CacheFile =
            serde_json::from_reader(reader).context("read Claude Code statistics cache")?;
        ensure!(
            cache.version == 5,
            "unsupported Claude Code statistics cache version"
        );
        let Some(through) = cache.last_computed_date else {
            return Ok(None);
        };
        let tokens = cache
            .model_usage
            .values()
            .flat_map(|usage| {
                [
                    usage.input_tokens,
                    usage.output_tokens,
                    usage.cache_read_input_tokens,
                    usage.cache_creation_input_tokens,
                ]
            })
            .fold(0u64, u64::saturating_add);
        Ok((tokens > 0).then_some(Self { through, tokens }))
    }

    pub(super) fn lifetime_tokens<'a>(
        self,
        sessions: impl Iterator<Item = &'a UsageSessionInput>,
        now_ms: i64,
    ) -> Option<u64> {
        // The inclusive cache watermark is a UTC calendar date. Rollouts
        // after that date are disjoint, including later events in older chats.
        if self.through >= DateTime::from_timestamp_millis(now_ms)?.date_naive() {
            return None;
        }
        let mut combined = self.tokens;
        let mut observed = 0u64;
        for session in sessions {
            observed = observed.saturating_add(session.tokens.unwrap_or(0));
            for event in &session.token_usage_events {
                if event.timestamp_ms <= now_ms
                    && DateTime::from_timestamp_millis(event.timestamp_ms)
                        .is_some_and(|timestamp| timestamp.date_naive() > self.through)
                {
                    combined = combined.saturating_add(event.tokens);
                }
            }
        }
        // An incomplete cache must not reduce the known rollout-only total.
        (combined >= observed).then_some(combined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_token_usage::TokenUsageEvent;

    const CACHE: &str = r#"{
        "version":5,"lastComputedDate":"2026-11-17","modelUsage":{
            "opus":{"inputTokens":5,"outputTokens":15,"cacheReadInputTokens":900,"cacheCreationInputTokens":70},
            "sonnet":{"outputTokens":10}
        }
    }"#;

    fn ms(timestamp: &str) -> i64 {
        DateTime::parse_from_rfc3339(timestamp)
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn stats_use_cache_for_lifetime_and_only_add_events_after_utc_watermark() {
        let cache = ClaudeStatsCache::read(CACHE.as_bytes()).unwrap().unwrap();
        let now_ms = ms("2026-11-18T01:00:00Z");
        let existing = UsageSessionInput {
            agent_id: "claude-code".into(),
            agent_label: "Claude Code".into(),
            project_path: Some("/project".into()),
            tokens: Some(55),
            token_usage_events: vec![
                TokenUsageEvent {
                    timestamp_ms: ms("2026-11-17T23:59:59Z"),
                    tokens: 40,
                },
                TokenUsageEvent {
                    timestamp_ms: ms("2026-11-18T00:00:00Z"),
                    tokens: 15,
                },
            ],
            ..Default::default()
        };
        let other = UsageSessionInput {
            agent_id: "codex".into(),
            agent_label: "Codex".into(),
            tokens: Some(7),
            ..Default::default()
        };
        let raw = super::super::build(
            vec![existing.clone(), other.clone()],
            Default::default(),
            now_ms,
            None,
        );
        let stats = super::super::build(
            vec![existing, other],
            Default::default(),
            now_ms,
            Some(cache),
        );
        assert_eq!(stats.totals.tokens, 1_022);
        assert_eq!(stats.totals.sessions, 2);
        assert_eq!(
            stats
                .agents
                .iter()
                .find(|rank| rank.id == "claude-code")
                .unwrap()
                .tokens,
            1_015
        );
        assert_eq!(stats.heatmap, raw.heatmap);
        assert_eq!(stats.projects, raw.projects);
        assert!(stats.coverage.claude_history_cached);
        assert!(!stats.coverage.partial);
        assert!(raw.coverage.partial);
    }

    #[test]
    fn rejects_unusable_cache_without_losing_native_usage() {
        assert!(ClaudeStatsCache::read(b"not json".as_slice()).is_err());
        assert!(
            ClaudeStatsCache::read(CACHE.replace("\"version\":5", "\"version\":6").as_bytes())
                .is_err()
        );
        let cache = ClaudeStatsCache::read(CACHE.as_bytes()).unwrap().unwrap();
        let native = UsageSessionInput {
            tokens: Some(2_000),
            ..Default::default()
        };
        assert_eq!(
            cache.lifetime_tokens([&native].into_iter(), ms("2026-11-18T01:00:00Z")),
            None
        );
        assert_eq!(
            cache.lifetime_tokens(std::iter::empty(), ms("2026-11-17T23:00:00Z")),
            None
        );
    }
}
