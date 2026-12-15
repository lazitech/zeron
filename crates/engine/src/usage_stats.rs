//! Machine-local coding-agent usage statistics.
//!
//! The engine reduces native agent histories and Zeron journals to compact
//! session summaries before building the dashboard snapshot. Transcript text
//! is never persisted by this module.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};
use zeron_proto::{
    AgentEvent, HarnessId, UsageAgentPrompt, UsageBucket, UsageCoverage, UsageDay,
    UsageDistribution, UsageRank, UsageStatistics, UsageTotals, UsageTrendWeek,
};

use crate::native_token_usage::TokenUsageEvent;
use crate::run_journal::JournalRecord;

mod claude_cache;

pub(crate) use claude_cache::ClaudeStatsCache;

const UNKNOWN_AGENT_ID: &str = "unknown";
const UNKNOWN_AGENT_LABEL: &str = "未知";
const CLAUDE_AGENT_ID: &str = "claude-code";
const CLAUDE_AGENT_LABEL: &str = "Claude Code";
const TREND_WEEKS: usize = 26;

/// One session reduced to the fields needed by Insights. Native ids allow a
/// Zeron-managed run and its underlying CLI transcript to collapse to one row.
#[derive(Debug, Clone, Default)]
pub(crate) struct UsageSessionInput {
    /// Source-unique key; native rows include agent, id, and creation time.
    pub key: String,
    pub agent_id: String,
    pub agent_label: String,
    pub native_session_id: Option<String>,
    pub project_path: Option<String>,
    pub project_label: Option<String>,
    pub model: Option<String>,
    pub created_at_ms: Option<i64>,
    /// None means the source does not report token usage.
    pub tokens: Option<u64>,
    /// Per-event usage with an authoritative source timestamp.
    pub token_usage_events: Vec<TokenUsageEvent>,
    /// Main-line user messages, including prompts with no usable timestamp.
    pub prompts: u64,
    pub prompt_timestamps_ms: Vec<i64>,
}

pub(crate) struct ChatUsageInput {
    pub chat: zeron_proto::Chat,
    /// None means the local chat document could not be read completely.
    pub prompt_timestamps: Option<Vec<i64>>,
    /// None means the local journal could not be read.
    pub records: Option<(Vec<JournalRecord>, u64)>,
}

#[derive(Default)]
pub(crate) struct UsageInputCoverage {
    pub unreadable_files: u64,
    pub malformed_lines: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AgentIdentity {
    id: String,
    label: String,
    model: Option<String>,
}

impl AgentIdentity {
    fn unknown() -> Self {
        Self {
            id: UNKNOWN_AGENT_ID.into(),
            label: UNKNOWN_AGENT_LABEL.into(),
            model: None,
        }
    }

    fn new(harness: HarnessId, model: &str) -> Self {
        let id = serde_json::to_value(harness)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("{harness:?}").to_lowercase());
        let label = match harness {
            HarnessId::ClaudeCode => "Claude Code",
            HarnessId::Codex => "Codex",
            HarnessId::Cursor => "Cursor",
            HarnessId::Devin => "Devin",
            HarnessId::Grok => "Grok",
            HarnessId::Hermes => "Hermes",
            HarnessId::Fx => "fx",
            HarnessId::Pi => "Pi",
            HarnessId::Omp => "Oh My Pi",
            HarnessId::Opencode => "OpenCode",
            HarnessId::Antigravity => "Antigravity",
            HarnessId::Muse => "Muse Code",
            HarnessId::Mock => "Mock",
            HarnessId::Registry(agent) => agent.registry_id(),
            HarnessId::Unrecognized(unknown) => unknown.slug(),
        };
        Self {
            id,
            label: label.into(),
            model: nonempty(model),
        }
    }
}

/// One usage report kept for a lane after folding.
#[derive(Clone, Copy)]
struct LaneReport {
    tokens: u64,
    timestamp_ms: Option<i64>,
}

#[derive(Default)]
struct LaneUsage {
    reports: Vec<LaneReport>,
}

#[derive(Default)]
struct MutableTurn {
    usage_by_lane: HashMap<String, LaneUsage>,
    closed_lane_usages: u64,
}

struct Turn {
    usage_by_lane: HashMap<String, LaneUsage>,
}

#[derive(Default)]
struct DayAccumulator {
    sessions: u64,
    prompts: u64,
    tokens: u64,
    has_token_data: bool,
}

#[derive(Default)]
struct RankAccumulator {
    sessions: u64,
    prompts: u64,
    tokens: u64,
    has_token_data: bool,
    label: String,
}

struct JournalSpan {
    start: usize,
    end: usize,
    harness: Option<HarnessId>,
    identity: AgentIdentity,
    native_session_id: Option<String>,
    started_at_ms: Option<i64>,
}

/// Turn a Zeron chat into one summary per native session. A chat may now
/// switch providers and later resume an earlier provider's native session.
/// The caller supplies device/profile filtering.
pub(crate) fn from_zeron_chat(
    input: ChatUsageInput,
) -> (Vec<UsageSessionInput>, UsageInputCoverage) {
    let (records, skipped_lines, journal_unreadable) = match input.records {
        Some((records, skipped_lines)) => (records, skipped_lines, false),
        None => (Vec::new(), 0, true),
    };
    let (prompt_timestamps_ms, chat_unreadable) = match input.prompt_timestamps {
        Some(mut timestamps) => {
            timestamps.sort_unstable();
            (timestamps, false)
        }
        None => (Vec::new(), true),
    };

    let configured_harness = input.chat.config.as_ref().map(|config| config.harness);
    let mut spans = journal_spans(&records, configured_harness, input.chat.config.as_ref());
    // Older journals may name the native session only at Done, while a chat
    // row can provide the latest id when the journal has no usable id at all.
    for span in &mut spans {
        if span.native_session_id.is_none() {
            span.native_session_id =
                records[span.start..span.end]
                    .iter()
                    .rev()
                    .find_map(|record| match &record.event {
                        AgentEvent::Done {
                            session_id: Some(id),
                            ..
                        } => nonempty(id),
                        _ => None,
                    });
        }
    }
    if let Some(last) = spans.last_mut()
        && last.native_session_id.is_none()
        && input
            .chat
            .harness_session_harness
            .as_deref()
            .is_none_or(|owner| {
                last.harness
                    .is_some_and(|harness| harness.as_str() == owner)
            })
    {
        last.native_session_id = input.chat.harness_session_id.as_deref().and_then(nonempty);
    }

    // The prompt that triggers a provider switch is written before the next
    // SessionStarted event. The preceding Done is the best journal boundary;
    // prompts queued during a previous turn cannot be attributed exactly from
    // timestamps alone, but remain counted once.
    let boundaries: Vec<Option<i64>> = spans
        .iter()
        .take(spans.len().saturating_sub(1))
        .map(|span| {
            records[span.start..span.end]
                .iter()
                .rev()
                .find(|record| matches!(record.event, AgentEvent::Done { .. }))
                .and_then(|record| record.timestamp_ms)
                .or_else(|| {
                    records[span.start..span.end]
                        .iter()
                        .rev()
                        .find_map(|record| record.timestamp_ms)
                })
        })
        .collect();
    let mut prompts_by_span = vec![Vec::new(); spans.len()];
    for timestamp in prompt_timestamps_ms {
        let mut index = 0;
        for (boundary_index, boundary) in boundaries.iter().enumerate() {
            if boundary.is_some_and(|boundary| timestamp > boundary) {
                index = boundary_index + 1;
            } else {
                break;
            }
        }
        prompts_by_span[index].push(timestamp);
    }

    let mut sessions: Vec<UsageSessionInput> = Vec::new();
    for (index, (span, prompts)) in spans.into_iter().zip(prompts_by_span).enumerate() {
        let existing = span.native_session_id.as_deref().and_then(|native_id| {
            sessions.iter().position(|session| {
                session.agent_id == span.identity.id
                    && session.native_session_id.as_deref() == Some(native_id)
            })
        });
        let target = match existing {
            Some(index) => index,
            None => {
                sessions.push(UsageSessionInput {
                    key: format!("zeron:{}:{index}", input.chat.id),
                    agent_id: span.identity.id,
                    agent_label: span.identity.label,
                    native_session_id: span.native_session_id,
                    project_path: input.chat.cwd.as_deref().and_then(nonempty),
                    project_label: input.chat.cwd.as_deref().and_then(project_label),
                    model: span.identity.model.or_else(|| {
                        input.chat.config.as_ref().and_then(|config| {
                            (Some(config.harness) == span.harness)
                                .then(|| config.model.as_deref().and_then(nonempty))
                                .flatten()
                        })
                    }),
                    created_at_ms: if index == 0 {
                        Some(input.chat.created_at.timestamp_millis())
                    } else {
                        prompts.first().copied().or(span.started_at_ms)
                    },
                    ..UsageSessionInput::default()
                });
                sessions.len() - 1
            }
        };
        let session = &mut sessions[target];
        session.prompts = session.prompts.saturating_add(prompts.len() as u64);
        session.prompt_timestamps_ms.extend(prompts);
        for turn in turns_from_records(&records[span.start..span.end], span.harness) {
            for report in turn
                .usage_by_lane
                .values()
                .flat_map(|lane| lane.reports.iter())
            {
                session.tokens = Some(session.tokens.unwrap_or(0).saturating_add(report.tokens));
                if let Some(timestamp_ms) = report.timestamp_ms {
                    session.token_usage_events.push(TokenUsageEvent {
                        timestamp_ms,
                        tokens: report.tokens,
                    });
                }
            }
        }
    }
    let coverage = UsageInputCoverage {
        unreadable_files: u64::from(chat_unreadable) + u64::from(journal_unreadable),
        malformed_lines: skipped_lines,
    };
    (sessions, coverage)
}

/// Root SessionStarted events name the native session for subsequent rows.
/// Repeated starts of the same session remain in one span, preserving the
/// per-turn and subagent folding rules used before provider switching.
fn journal_spans(
    records: &[JournalRecord],
    configured_harness: Option<HarnessId>,
    config: Option<&zeron_proto::ChatConfig>,
) -> Vec<JournalSpan> {
    let mut spans: Vec<JournalSpan> = Vec::new();
    for (index, record) in records.iter().enumerate() {
        let AgentEvent::SessionStarted {
            harness,
            model,
            session_id,
            ..
        } = &record.event
        else {
            continue;
        };
        let native_id = nonempty(session_id);
        let changed = spans.last().is_some_and(|span| {
            span.harness != Some(*harness)
                || matches!((&span.native_session_id, &native_id), (Some(old), Some(new)) if old != new)
        });
        if changed {
            spans.last_mut().unwrap().end = index;
        }
        if spans.is_empty() || changed {
            spans.push(JournalSpan {
                start: if spans.is_empty() { 0 } else { index },
                end: records.len(),
                harness: Some(*harness),
                identity: AgentIdentity::new(*harness, model),
                native_session_id: native_id,
                started_at_ms: record.timestamp_ms,
            });
        } else if let Some(span) = spans.last_mut() {
            span.identity = AgentIdentity::new(*harness, model);
            if span.native_session_id.is_none() {
                span.native_session_id = native_id;
            }
        }
    }
    if spans.is_empty() {
        spans.push(JournalSpan {
            start: 0,
            end: records.len(),
            harness: configured_harness,
            identity: config
                .map(|config| {
                    AgentIdentity::new(config.harness, config.model.as_deref().unwrap_or(""))
                })
                .unwrap_or_else(AgentIdentity::unknown),
            native_session_id: None,
            started_at_ms: None,
        });
    }
    spans
}

/// Merge Zeron chats into native history. The native row is authoritative when
/// present; journal/doc values fill fields that the native adapter cannot read.
pub(crate) fn merge_sessions(
    native: Vec<UsageSessionInput>,
    zeron: Vec<Vec<UsageSessionInput>>,
) -> Vec<UsageSessionInput> {
    let mut sessions: BTreeMap<String, UsageSessionInput> = BTreeMap::new();
    let mut native_keys = HashMap::<(String, String), Vec<String>>::new();
    for session in native {
        if let Some(native_id) = session.native_session_id.as_deref() {
            native_keys
                .entry((session.agent_id.clone(), native_id.to_owned()))
                .or_default()
                .push(session.key.clone());
        }
        sessions.insert(session.key.clone(), session);
    }
    for session in zeron.into_iter().flatten() {
        let matching_key = session
            .native_session_id
            .as_deref()
            .and_then(|native_id| {
                native_keys.get(&(session.agent_id.clone(), native_id.to_owned()))
            })
            .and_then(|keys| nearest_session_key(keys, &sessions, session.created_at_ms));
        if let Some(existing) = matching_key.and_then(|key| sessions.get_mut(key)) {
            merge_fallback(existing, session);
        } else {
            sessions.insert(session.key.clone(), session);
        }
    }
    sessions.into_values().collect()
}

fn nearest_session_key<'a>(
    keys: &'a [String],
    sessions: &BTreeMap<String, UsageSessionInput>,
    created_at_ms: Option<i64>,
) -> Option<&'a String> {
    let created_at_ms = created_at_ms.filter(|timestamp| *timestamp > 0)?;
    keys.iter()
        .filter_map(|key| {
            let timestamp = sessions
                .get(key)
                .and_then(|session| session.created_at_ms.filter(|timestamp| *timestamp > 0))?;
            Some((key, created_at_ms.abs_diff(timestamp)))
        })
        .min_by_key(|(_, distance)| *distance)
        .map(|(key, _)| key)
}

/// Build the Wake-style Insights snapshot from compact, already de-duplicated
/// session summaries. `now_ms` is converted to the machine's local calendar.
pub(crate) fn build(
    sessions: Vec<UsageSessionInput>,
    mut coverage: UsageCoverage,
    now_ms: i64,
    claude_cache: Option<ClaudeStatsCache>,
) -> UsageStatistics {
    let now = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now);
    let today = now.date_naive();
    let current_week_start = week_start(today);
    let trend_start = week_start(today) - Duration::weeks((TREND_WEEKS - 1) as i64);
    let mut totals = UsageTotals::default();
    let mut today_tokens = 0u64;
    let mut week_tokens = 0u64;
    let mut has_today_token_data = false;
    let mut has_week_token_data = false;
    let mut days: BTreeMap<NaiveDate, DayAccumulator> = BTreeMap::new();
    let mut prompt_days = BTreeSet::new();
    let mut seen_agents = BTreeSet::new();
    let mut token_agents = BTreeSet::new();
    let mut seen_projects = BTreeSet::new();
    let mut agent_ranks: BTreeMap<String, RankAccumulator> = BTreeMap::new();
    let mut project_ranks: BTreeMap<String, RankAccumulator> = BTreeMap::new();
    let mut model_ranks: BTreeMap<String, RankAccumulator> = BTreeMap::new();
    let mut trend: BTreeMap<(usize, String), (String, u64)> = BTreeMap::new();
    let mut hourly = [0u64; 24];
    let mut weekdays = [0u64; 7];
    let mut months = [0u64; 12];

    let claude_sessions = || {
        sessions
            .iter()
            .filter(|session| session.agent_id == CLAUDE_AGENT_ID)
    };
    let claude_total =
        claude_cache.and_then(|cache| cache.lifetime_tokens(claude_sessions(), now_ms));
    coverage.claude_history_cached = claude_total.is_some();
    coverage.partial |= claude_total.is_none() && claude_sessions().next().is_some();

    totals.sessions = sessions.len() as u64;
    for session in &sessions {
        let agent_id = if session.agent_id.trim().is_empty() {
            UNKNOWN_AGENT_ID
        } else {
            session.agent_id.as_str()
        };
        let agent_label = if session.agent_label.trim().is_empty() {
            UNKNOWN_AGENT_LABEL
        } else {
            session.agent_label.as_str()
        };
        let known_agent = agent_id != UNKNOWN_AGENT_ID;
        let mut agent = if known_agent {
            seen_agents.insert(agent_id.to_owned());
            let agent = agent_ranks.entry(agent_id.to_owned()).or_default();
            agent.label = agent_label.to_owned();
            agent.sessions = agent.sessions.saturating_add(1);
            agent.prompts = agent.prompts.saturating_add(session.prompts);
            Some(agent)
        } else {
            None
        };

        totals.prompts = totals.prompts.saturating_add(session.prompts);
        if let Some(tokens) = session.tokens {
            if agent_id != CLAUDE_AGENT_ID || claude_total.is_none() {
                totals.has_token_data = true;
                totals.tokens = totals.tokens.saturating_add(tokens);
                if known_agent {
                    token_agents.insert(agent_id.to_owned());
                    if let Some(agent) = agent.as_deref_mut() {
                        add_tokens(agent, tokens);
                    }
                }
            }

            if session.token_usage_events.is_empty()
                && let Some(created_date) = session
                    .created_at_ms
                    .filter(|timestamp| *timestamp > 0)
                    .and_then(local_datetime)
                    .map(|datetime| datetime.date_naive())
                    .filter(|date| *date <= today)
            {
                // A session created inside the window cannot contain older
                // usage, so its lifetime count is safely attributable to it.
                if created_date == today {
                    today_tokens = today_tokens.saturating_add(tokens);
                    has_today_token_data = true;

                    // A session created today cannot contain usage from an
                    // earlier date, so its lifetime total is attributable to
                    // today's heatmap tooltip when dated events are absent.
                    let day = days.entry(created_date).or_default();
                    day.tokens = day.tokens.saturating_add(tokens);
                    day.has_token_data = true;
                }
                if created_date >= current_week_start {
                    week_tokens = week_tokens.saturating_add(tokens);
                    has_week_token_data = true;
                }
            }
        }

        for event in &session.token_usage_events {
            let Some(date) = local_datetime(event.timestamp_ms)
                .map(|datetime| datetime.date_naive())
                .filter(|date| *date <= today)
            else {
                continue;
            };
            let day = days.entry(date).or_default();
            day.tokens = day.tokens.saturating_add(event.tokens);
            day.has_token_data = true;
            if date == today {
                today_tokens = today_tokens.saturating_add(event.tokens);
                has_today_token_data = true;
            }
            if date >= current_week_start {
                week_tokens = week_tokens.saturating_add(event.tokens);
                has_week_token_data = true;
            }
        }

        if let Some(project) = session.project_path.as_deref().and_then(nonempty) {
            seen_projects.insert(project.clone());
            let rank = project_ranks.entry(project.clone()).or_default();
            rank.label = session
                .project_label
                .as_deref()
                .and_then(nonempty)
                .unwrap_or_else(|| project.clone());
            rank.sessions = rank.sessions.saturating_add(1);
            rank.prompts = rank.prompts.saturating_add(session.prompts);
            if let Some(tokens) = session.tokens {
                add_tokens(rank, tokens);
            }
        }

        if let Some(model) = session.model.as_deref().and_then(nonempty) {
            let rank = model_ranks.entry(model.clone()).or_default();
            rank.label = model;
            rank.sessions = rank.sessions.saturating_add(1);
            rank.prompts = rank.prompts.saturating_add(session.prompts);
            if let Some(tokens) = session.tokens {
                add_tokens(rank, tokens);
            }
        }

        if let Some(date) = session
            .created_at_ms
            .filter(|timestamp| *timestamp > 0)
            .and_then(local_datetime)
            .map(|datetime| datetime.date_naive())
            .filter(|date| *date <= today)
        {
            let day = days.entry(date).or_default();
            day.sessions = day.sessions.saturating_add(1);
        }

        let expected_prompts = session
            .prompts
            .max(session.prompt_timestamps_ms.len() as u64);
        // Native prompt rows are authoritative for totals and ranking. This
        // safeguards against an adapter that supplies timestamps but no count.
        totals.prompts = totals
            .prompts
            .saturating_add(expected_prompts.saturating_sub(session.prompts));
        if let Some(agent) = agent.as_deref_mut() {
            agent.prompts = agent
                .prompts
                .saturating_add(expected_prompts.saturating_sub(session.prompts));
        }
        if let Some(project) = session.project_path.as_deref().and_then(nonempty)
            && let Some(rank) = project_ranks.get_mut(&project)
        {
            rank.prompts = rank
                .prompts
                .saturating_add(expected_prompts.saturating_sub(session.prompts));
        }
        if let Some(model) = session.model.as_deref().and_then(nonempty)
            && let Some(rank) = model_ranks.get_mut(&model)
        {
            rank.prompts = rank
                .prompts
                .saturating_add(expected_prompts.saturating_sub(session.prompts));
        }

        for timestamp_ms in session.prompt_timestamps_ms.iter().copied() {
            let Some(local) = (timestamp_ms > 0)
                .then(|| local_datetime(timestamp_ms))
                .flatten()
                .filter(|local| local.date_naive() <= today)
            else {
                continue;
            };
            let date = local.date_naive();
            let day = days.entry(date).or_default();
            day.prompts = day.prompts.saturating_add(1);
            prompt_days.insert(date);
            hourly[local.hour() as usize] = hourly[local.hour() as usize].saturating_add(1);
            weekdays[date.weekday().num_days_from_monday() as usize] =
                weekdays[date.weekday().num_days_from_monday() as usize].saturating_add(1);
            months[(date.month() - 1) as usize] =
                months[(date.month() - 1) as usize].saturating_add(1);

            if known_agent && let Some(index) = trend_week_index(trend_start, date) {
                let slot = trend
                    .entry((index, agent_id.to_owned()))
                    .or_insert_with(|| (agent_label.to_owned(), 0));
                slot.1 = slot.1.saturating_add(1);
            }
        }
    }

    if let Some(tokens) = claude_total {
        totals.has_token_data = true;
        totals.tokens = totals.tokens.saturating_add(tokens);
        let rank = agent_ranks.entry(CLAUDE_AGENT_ID.to_owned()).or_default();
        rank.label = CLAUDE_AGENT_LABEL.to_owned();
        add_tokens(rank, tokens);
        token_agents.insert(CLAUDE_AGENT_ID.to_owned());
    }

    totals.today_tokens = has_today_token_data.then_some(today_tokens);
    totals.week_tokens = has_week_token_data.then_some(week_tokens);
    totals.agents = seen_agents.len() as u64;
    totals.projects = seen_projects.len() as u64;
    totals.active_days = prompt_days.len() as u64;
    let (current_streak_days, longest_streak_days) = streaks(&prompt_days, today);
    totals.current_streak_days = current_streak_days;
    totals.longest_streak_days = longest_streak_days;
    if let Some((date, day)) = days
        .iter()
        .filter(|(date, _)| prompt_days.contains(date))
        .max_by_key(|(_, counts)| counts.prompts)
    {
        totals.busiest_day = Some(date.format("%Y-%m-%d").to_string());
        totals.busiest_day_prompts = day.prompts;
    }

    coverage.indexed_sources = seen_agents.len() as u64;
    coverage.indexed_sessions = sessions.len() as u64;
    coverage.agents_without_token_data = seen_agents.difference(&token_agents).count() as u64;

    let recent_days = day_window(today, 0, 7, &days);
    let previous_days = day_window(today, 7, 7, &days);
    let heatmap = date_window(trend_start, TREND_WEEKS * 7, today, &days);
    let agent_trend = (0..TREND_WEEKS)
        .map(|index| {
            let week = trend_start + Duration::weeks(index as i64);
            let agents = trend
                .range((index, String::new())..=(index, String::from(char::MAX)))
                .map(|((_, agent_id), (agent_label, prompts))| UsageAgentPrompt {
                    agent_id: agent_id.clone(),
                    agent_label: agent_label.clone(),
                    prompts: *prompts,
                })
                .collect();
            UsageTrendWeek {
                week_start: week.format("%Y-%m-%d").to_string(),
                agents,
            }
        })
        .collect();

    let agents = into_ranks(agent_ranks);
    let projects = into_ranks(project_ranks);
    let models = into_ranks(model_ranks);
    UsageStatistics {
        scope: "device-all-agents".into(),
        generated_at_ms: now_ms,
        totals,
        recent_days,
        previous_days,
        heatmap,
        agent_trend,
        distribution: UsageDistribution {
            hours: hourly
                .into_iter()
                .enumerate()
                .map(|(hour, value)| UsageBucket {
                    label: format!("{hour:02}"),
                    value,
                })
                .collect(),
            weekdays: weekdays
                .into_iter()
                .zip(["周一", "周二", "周三", "周四", "周五", "周六", "周日"])
                .map(|(value, label)| UsageBucket {
                    label: label.into(),
                    value,
                })
                .collect(),
            months: months
                .into_iter()
                .enumerate()
                .map(|(month, value)| UsageBucket {
                    label: format!("{}月", month + 1),
                    value,
                })
                .collect(),
        },
        agents,
        projects,
        models,
        coverage,
    }
}

fn add_tokens(rank: &mut RankAccumulator, tokens: u64) {
    rank.tokens = rank.tokens.saturating_add(tokens);
    rank.has_token_data = true;
}

fn into_ranks(ranks: BTreeMap<String, RankAccumulator>) -> Vec<UsageRank> {
    ranks
        .into_iter()
        .map(|(id, rank)| UsageRank {
            id,
            label: rank.label,
            sessions: rank.sessions,
            tokens: rank.tokens,
            has_token_data: rank.has_token_data,
            prompts: rank.prompts,
        })
        .collect()
}

fn merge_fallback(base: &mut UsageSessionInput, fallback: UsageSessionInput) {
    if base.tokens.is_none() {
        base.tokens = fallback.tokens;
    }
    if base.token_usage_events.is_empty() {
        base.token_usage_events = fallback.token_usage_events;
    }
    if base.prompts == 0 {
        base.prompts = fallback.prompts;
    }
    if base.prompt_timestamps_ms.is_empty() {
        base.prompt_timestamps_ms = fallback.prompt_timestamps_ms;
    }
    if base.project_path.as_deref().and_then(nonempty).is_none() {
        base.project_path = fallback.project_path;
    }
    if base.project_label.as_deref().and_then(nonempty).is_none() {
        base.project_label = fallback.project_label;
    }
    if base.model.as_deref().and_then(nonempty).is_none() {
        base.model = fallback.model;
    }
    if base.created_at_ms.is_none_or(|timestamp| timestamp <= 0) {
        base.created_at_ms = fallback.created_at_ms;
    }
    if base.agent_id.trim().is_empty() {
        base.agent_id = fallback.agent_id;
    }
    if base.agent_label.trim().is_empty() {
        base.agent_label = fallback.agent_label;
    }
}

/// Whether a harness's journal `Usage` events report one API call each.
///
/// The Pi driver emits `Usage` on every assistant `message_end`, so a tool
/// using turn has several reports that must be added. The other harnesses
/// report a snapshot for the turn (Claude's result frame, Codex's `last`
/// counter, an ACP prompt response, OpenCode's final assistant message), so
/// a later report replaces an earlier one in the same lane.
fn usage_is_per_call(harness: HarnessId) -> bool {
    matches!(harness, HarnessId::Pi)
}

fn turns_from_records(records: &[JournalRecord], default_harness: Option<HarnessId>) -> Vec<Turn> {
    let mut turns = Vec::new();
    let mut current: Option<MutableTurn> = None;
    let mut additive = default_harness.is_some_and(usage_is_per_call);

    for record in records {
        match &record.event {
            AgentEvent::SessionStarted { harness, .. } => {
                // A chat can switch harnesses between runs; each root
                // SessionStarted names the harness whose reports follow.
                additive = usage_is_per_call(*harness);
                current.get_or_insert_with(MutableTurn::default);
            }
            AgentEvent::Steered { .. } => {
                if let Some(previous) = current.take() {
                    turns.push(finish_turn(previous));
                }
                current = Some(MutableTurn::default());
            }
            AgentEvent::Done { .. } => {
                let previous = current.take().unwrap_or_default();
                turns.push(finish_turn(previous));
            }
            event => {
                let turn = current.get_or_insert_with(MutableTurn::default);
                visit_event(event, "", record.timestamp_ms, additive, turn);
            }
        }
    }
    if let Some(last) = current {
        turns.push(finish_turn(last));
    }
    turns
}

fn visit_event(
    event: &AgentEvent,
    lane_id: &str,
    timestamp_ms: Option<i64>,
    additive: bool,
    turn: &mut MutableTurn,
) {
    match event {
        AgentEvent::Subagent {
            parent_tool_use_id,
            event,
        } => {
            let child_lane = if lane_id.is_empty() {
                parent_tool_use_id.clone()
            } else {
                format!("{lane_id}/{parent_tool_use_id}")
            };
            visit_event(event, &child_lane, timestamp_ms, additive, turn);
        }
        AgentEvent::Steered { .. } if !lane_id.is_empty() => {
            if let Some(usage) = turn.usage_by_lane.remove(lane_id) {
                let closed_lane = format!("{lane_id}#{}", turn.closed_lane_usages);
                turn.closed_lane_usages = turn.closed_lane_usages.saturating_add(1);
                turn.usage_by_lane.insert(closed_lane, usage);
            }
        }
        AgentEvent::SessionStarted { .. } => {}
        AgentEvent::Usage {
            input_tokens,
            output_tokens,
        } => {
            let report = LaneReport {
                tokens: (*input_tokens).saturating_add(*output_tokens),
                timestamp_ms,
            };
            let lane = turn.usage_by_lane.entry(lane_id.to_owned()).or_default();
            if !additive {
                lane.reports.clear();
            }
            lane.reports.push(report);
        }
        _ => {}
    }
}

fn finish_turn(turn: MutableTurn) -> Turn {
    Turn {
        usage_by_lane: turn.usage_by_lane,
    }
}

fn local_datetime(timestamp_ms: i64) -> Option<chrono::DateTime<Local>> {
    Local.timestamp_millis_opt(timestamp_ms).single()
}

fn week_start(day: NaiveDate) -> NaiveDate {
    day - Duration::days(day.weekday().num_days_from_monday() as i64)
}

fn trend_week_index(start: NaiveDate, day: NaiveDate) -> Option<usize> {
    let delta = (week_start(day) - start).num_days();
    if delta < 0 || delta % 7 != 0 {
        return None;
    }
    let index = (delta / 7) as usize;
    (index < TREND_WEEKS).then_some(index)
}

fn day_window(
    today: NaiveDate,
    days_ago: u64,
    len: usize,
    values: &BTreeMap<NaiveDate, DayAccumulator>,
) -> Vec<UsageDay> {
    let Some(end) = today.checked_sub_signed(Duration::days(days_ago as i64)) else {
        return Vec::new();
    };
    let start = end - Duration::days(len.saturating_sub(1) as i64);
    (0..len)
        .map(|offset| {
            let date = start + Duration::days(offset as i64);
            let counts = values.get(&date);
            UsageDay {
                day: date.format("%Y-%m-%d").to_string(),
                sessions: counts.map_or(0, |counts| counts.sessions),
                prompts: counts.map_or(0, |counts| counts.prompts),
                tokens: counts.and_then(|counts| counts.has_token_data.then_some(counts.tokens)),
            }
        })
        .collect()
}

fn date_window(
    start: NaiveDate,
    len: usize,
    today: NaiveDate,
    values: &BTreeMap<NaiveDate, DayAccumulator>,
) -> Vec<UsageDay> {
    (0..len)
        .map(|offset| {
            let date = start + Duration::days(offset as i64);
            let counts = (date <= today).then(|| values.get(&date)).flatten();
            UsageDay {
                day: date.format("%Y-%m-%d").to_string(),
                sessions: counts.map_or(0, |counts| counts.sessions),
                prompts: counts.map_or(0, |counts| counts.prompts),
                tokens: counts.and_then(|counts| counts.has_token_data.then_some(counts.tokens)),
            }
        })
        .collect()
}

fn streaks(active_dates: &BTreeSet<NaiveDate>, today: NaiveDate) -> (u64, u64) {
    let longest = active_dates.iter().copied().fold(
        (0u64, None::<NaiveDate>, 0u64),
        |(best, previous, current), date| {
            let next = if previous.is_some_and(|previous| date == previous + Duration::days(1)) {
                current.saturating_add(1)
            } else {
                1
            };
            (best.max(next), Some(date), next)
        },
    );
    let current_end = if active_dates.contains(&today) {
        Some(today)
    } else {
        today.checked_sub_signed(Duration::days(1))
    };
    let mut current_streak = 0u64;
    let mut date = current_end;
    while let Some(day) = date {
        if active_dates.contains(&day) {
            current_streak = current_streak.saturating_add(1);
            date = day.checked_sub_signed(Duration::days(1));
        } else {
            break;
        }
    }
    (current_streak, longest.0)
}

fn nonempty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn project_label(path: &str) -> Option<String> {
    let path = nonempty(path)?;
    Some(
        std::path::Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Unknown project".into()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeron_proto::DoneStatus;

    fn record(seq: u64, timestamp_ms: i64, event: AgentEvent) -> JournalRecord {
        JournalRecord {
            seq,
            timestamp_ms: Some(timestamp_ms),
            event,
        }
    }

    fn started(harness: HarnessId) -> AgentEvent {
        started_session(harness, "native")
    }

    fn started_session(harness: HarnessId, session_id: &str) -> AgentEvent {
        AgentEvent::SessionStarted {
            harness,
            model: "model".into(),
            tools: Vec::new(),
            cwd: "/repo".into(),
            session_id: session_id.into(),
            assistant_message_id: "a1".into(),
        }
    }

    fn usage(input_tokens: u64, output_tokens: u64) -> AgentEvent {
        AgentEvent::Usage {
            input_tokens,
            output_tokens,
        }
    }

    fn done() -> AgentEvent {
        AgentEvent::Done {
            status: DoneStatus::Completed,
            result: None,
            error: None,
            session_id: None,
        }
    }

    fn reported_tokens(turns: &[Turn]) -> Vec<u64> {
        let mut tokens: Vec<_> = turns
            .iter()
            .flat_map(|turn| turn.usage_by_lane.values())
            .flat_map(|lane| lane.reports.iter().map(|report| report.tokens))
            .collect();
        tokens.sort_unstable();
        tokens
    }

    #[test]
    fn per_turn_snapshots_keep_the_latest_report() {
        let records = [
            record(1, 1, started(HarnessId::Codex)),
            record(2, 2, usage(100, 10)),
            record(3, 3, usage(300, 30)),
            record(4, 4, done()),
        ];
        let turns = turns_from_records(&records, None);
        assert_eq!(reported_tokens(&turns), vec![330]);
    }

    #[test]
    fn pi_reports_every_api_call_and_adds_them() {
        let records = [
            record(1, 1, started(HarnessId::Pi)),
            record(2, 2, usage(100, 10)),
            record(3, 3, usage(300, 30)),
            record(4, 4, done()),
            // A later Codex run in the same chat folds as snapshots again.
            record(5, 5, started(HarnessId::Codex)),
            record(6, 6, usage(5, 5)),
            record(7, 7, usage(7, 7)),
            record(8, 8, done()),
        ];
        let turns = turns_from_records(&records, Some(HarnessId::Pi));
        assert_eq!(reported_tokens(&turns), vec![14, 110, 330]);
    }

    #[test]
    fn subagent_lanes_are_counted_separately() {
        let records = [
            record(1, 1, started(HarnessId::ClaudeCode)),
            record(
                2,
                2,
                AgentEvent::Subagent {
                    parent_tool_use_id: "tool-1".into(),
                    event: Box::new(usage(40, 2)),
                },
            ),
            record(3, 3, usage(100, 10)),
            record(4, 4, done()),
        ];
        let turns = turns_from_records(&records, None);
        assert_eq!(reported_tokens(&turns), vec![42, 110]);
    }

    fn session(key: &str, native_id: &str, created_at_ms: i64) -> UsageSessionInput {
        UsageSessionInput {
            key: key.into(),
            agent_id: "codex".into(),
            agent_label: "Codex".into(),
            native_session_id: Some(native_id.into()),
            created_at_ms: Some(created_at_ms),
            ..UsageSessionInput::default()
        }
    }

    #[test]
    fn matching_zeron_chat_merges_into_the_native_session() {
        let mut native = session("codex:n1:1000", "n1", 1_000);
        native.tokens = Some(500);
        let mut zeron = session("zeron:chat", "n1", 1_200);
        zeron.tokens = Some(80);
        zeron.prompts = 3;
        let unrelated = session("zeron:other", "n2", 1_200);

        let merged = merge_sessions(vec![native], vec![vec![zeron], vec![unrelated]]);
        assert_eq!(merged.len(), 2);
        let native = merged
            .iter()
            .find(|session| session.key == "codex:n1:1000")
            .unwrap();
        // Native tokens are authoritative; Zeron fills the missing prompts.
        assert_eq!(native.tokens, Some(500));
        assert_eq!(native.prompts, 3);
    }

    fn switched_chat_records() -> Vec<JournalRecord> {
        vec![
            record(1, 100, started_session(HarnessId::Codex, "codex-1")),
            record(2, 110, usage(10, 1)),
            record(3, 120, usage(20, 2)),
            record(4, 130, done()),
            record(5, 200, started_session(HarnessId::Pi, "pi-1")),
            record(6, 210, usage(30, 3)),
            record(7, 220, usage(40, 4)),
            record(8, 230, done()),
            record(9, 300, started_session(HarnessId::Codex, "codex-1")),
            record(10, 310, usage(50, 5)),
            record(11, 320, done()),
        ]
    }

    fn chat() -> zeron_proto::Chat {
        serde_json::from_value(serde_json::json!({
            "id": "chat-1",
            "deviceId": "local",
            "archived": false,
            "cwd": "/repo",
            "createdAt": "1970-01-01T00:00:00.050Z"
        }))
        .unwrap()
    }

    #[test]
    fn switched_provider_sessions_merge_with_only_their_own_native_history() {
        let (segments, coverage) = from_zeron_chat(ChatUsageInput {
            chat: chat(),
            prompt_timestamps: Some(vec![90, 190, 290]),
            records: Some((switched_chat_records(), 0)),
        });
        assert_eq!(coverage.unreadable_files, 0);
        assert_eq!(segments.len(), 2, "the resumed Codex session is one row");
        let codex = segments.iter().find(|s| s.agent_id == "codex").unwrap();
        assert_eq!(codex.tokens, Some(77)); // latest Codex report per turn
        assert_eq!(codex.prompt_timestamps_ms, vec![90, 290]);
        let pi = segments.iter().find(|s| s.agent_id == "pi").unwrap();
        assert_eq!(pi.tokens, Some(77)); // both Pi API calls
        assert_eq!(pi.prompt_timestamps_ms, vec![190]);

        // With only Codex's native history, its complete native total wins;
        // Pi falls back to its own journal, never the whole chat's usage.
        let mut native_codex = session("native-codex", "codex-1", 100);
        native_codex.tokens = Some(200);
        let merged = merge_sessions(vec![native_codex], vec![segments.clone()]);
        assert_eq!(merged.len(), 2);
        assert_eq!(
            merged.iter().map(|s| s.tokens.unwrap_or(0)).sum::<u64>(),
            277
        );
        assert_eq!(
            merged.iter().find(|s| s.agent_id == "pi").unwrap().tokens,
            Some(77)
        );

        // The inverse availability must not drop or duplicate Codex's usage.
        let mut native_pi = session("native-pi", "pi-1", 190);
        native_pi.agent_id = "pi".into();
        native_pi.agent_label = "Pi".into();
        native_pi.tokens = Some(300);
        let merged = merge_sessions(vec![native_pi], vec![segments]);
        assert_eq!(merged.len(), 2);
        assert_eq!(
            merged.iter().map(|s| s.tokens.unwrap_or(0)).sum::<u64>(),
            377
        );
        assert_eq!(
            merged
                .iter()
                .find(|s| s.agent_id == "codex")
                .unwrap()
                .tokens,
            Some(77)
        );
    }

    #[test]
    fn switched_sessions_of_the_same_provider_do_not_share_usage() {
        let records = vec![
            record(1, 100, started_session(HarnessId::Codex, "old")),
            record(2, 110, usage(10, 1)),
            record(3, 120, done()),
            record(4, 200, started_session(HarnessId::Codex, "fresh")),
            record(5, 210, usage(30, 3)),
            record(6, 220, done()),
        ];
        let (segments, _) = from_zeron_chat(ChatUsageInput {
            chat: chat(),
            prompt_timestamps: Some(vec![90, 190]),
            records: Some((records, 0)),
        });
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].native_session_id.as_deref(), Some("old"));
        assert_eq!(segments[0].tokens, Some(11));
        assert_eq!(segments[1].native_session_id.as_deref(), Some("fresh"));
        assert_eq!(segments[1].tokens, Some(33));
    }

    #[test]
    fn upstream_harnesses_have_statistics_identities() {
        assert_eq!(AgentIdentity::new(HarnessId::Fx, "").label, "fx");
        assert_eq!(AgentIdentity::new(HarnessId::Muse, "").label, "Muse Code");
    }

    #[test]
    fn dated_tokens_follow_events_and_skip_undated_history() {
        let now = Local::now();
        let now_ms = now.timestamp_millis();
        let today = now.date_naive();
        let long_ago = now_ms - 30 * 24 * 60 * 60 * 1000;

        let mut dated = session("codex:a:1", "a", long_ago);
        dated.tokens = Some(1_500);
        dated.token_usage_events = vec![
            TokenUsageEvent {
                timestamp_ms: long_ago,
                tokens: 1_000,
            },
            TokenUsageEvent {
                timestamp_ms: now_ms,
                tokens: 500,
            },
        ];
        // An old session without dated events contributes only to lifetime
        // totals, never to today's or this week's usage.
        let mut undated = session("codex:b:2", "b", long_ago);
        undated.tokens = Some(9_000);

        let stats = build(vec![dated, undated], UsageCoverage::default(), now_ms, None);
        assert_eq!(stats.totals.tokens, 10_500);
        assert_eq!(stats.totals.today_tokens, Some(500));
        assert_eq!(stats.totals.week_tokens, Some(500));
        let today_cell = stats
            .heatmap
            .iter()
            .find(|day| day.day == today.format("%Y-%m-%d").to_string())
            .unwrap();
        assert_eq!(today_cell.tokens, Some(500));
    }
}
