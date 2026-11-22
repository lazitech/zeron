//! Read-only host views of codex-flow-lite state. All entry points do blocking I/O;
//! callers must run them on a blocking worker, never the async executor.
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};

use chrono::{DateTime, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use zeron_proto::codex_flow::*;

mod transcript;
pub use transcript::transcript;

const CARD_LIMIT: usize = 128 * 1024;
const EVENT_LIMIT: usize = 256 * 1024;
const JSON_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Roots {
    pub state: PathBuf,
    pub home: PathBuf,
}

impl Roots {
    pub fn from_env() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let state = std::env::var_os("CODEX_FLOW_STATE_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("XDG_STATE_HOME")
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| home.join(".local/state"))
                    .join("codex-flow-lite")
            });
        let state = expand_home(&state.to_string_lossy(), &home);
        let state = if state.is_absolute() {
            state
        } else {
            std::env::current_dir().unwrap_or_default().join(state)
        };
        Self {
            state: normalize(&state)
                .canonicalize()
                .unwrap_or_else(|_| normalize(&state)),
            home,
        }
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            _ => result.push(c.as_os_str()),
        }
    }
    result
}

fn expand_home(path: &str, home: &Path) -> PathBuf {
    for prefix in ["~", "$HOME", "${HOME}"] {
        if path == prefix {
            return home.to_owned();
        }
        if let Some(rest) = path.strip_prefix(&format!("{prefix}/")) {
            return home.join(rest);
        }
    }
    PathBuf::from(path)
}

fn resolve_path(base: &Path, path: &str, home: &Path) -> PathBuf {
    let path = expand_home(path, home);
    normalize(&base.join(path))
}

/// A dispatch's `(project key, card ID)`, or what resolution learned first.
type Resolution = Result<(String, String), Unresolved>;

/// Why a dispatch has no card yet. Card IDs are unique only per project, so
/// the project key travels with the ID once resolution has computed it.
#[derive(Clone)]
struct Unresolved {
    card_id: Option<String>,
    project_key: Option<String>,
    reason: String,
}

impl Unresolved {
    fn new(card_id: Option<String>, project_key: Option<&str>, reason: impl Into<String>) -> Self {
        Self {
            card_id,
            project_key: project_key.map(str::to_owned),
            reason: reason.into(),
        }
    }
}

/// A cached watch: card files and Git identity are resolved once; record absence
/// is deliberately not cached, so just-dispatched cards appear on the next poll.
pub struct CardsWatch {
    roots: Roots,
    cwd: Option<PathBuf>,
    dispatches: Vec<CodexFlowDispatch>,
    resolutions: HashMap<String, Resolution>,
    projects: HashMap<PathBuf, Result<String, String>>,
}

impl CardsWatch {
    pub fn new(roots: Roots, cwd: Option<PathBuf>, dispatches: Vec<CodexFlowDispatch>) -> Self {
        Self {
            roots,
            cwd,
            dispatches,
            resolutions: HashMap::new(),
            projects: HashMap::new(),
        }
    }

    fn resolve(&mut self, dispatch: &CodexFlowDispatch) -> Resolution {
        if let Some(result) = self.resolutions.get(&dispatch.key) {
            return result.clone();
        }
        let result = self.resolve_uncached(dispatch);
        self.resolutions
            .insert(dispatch.key.clone(), result.clone());
        result
    }

    fn resolve_uncached(&mut self, dispatch: &CodexFlowDispatch) -> Resolution {
        let invocation = &dispatch.invocation;
        let cwd = self
            .cwd
            .as_ref()
            .ok_or_else(|| Unresolved::new(None, None, "Chat has no checkout"))?;
        let base = invocation
            .workdir
            .as_ref()
            .map(|p| resolve_path(cwd, p, &self.roots.home))
            .unwrap_or_else(|| cwd.clone());
        let repo = invocation
            .repo
            .as_ref()
            .map(|p| resolve_path(&base, p, &self.roots.home))
            .unwrap_or_else(|| base.clone());
        let key = self
            .projects
            .entry(repo.clone())
            .or_insert_with(|| project_key(&repo))
            .clone()
            .map_err(|e| Unresolved::new(invocation.card_id.clone(), None, e))?;
        let id = if invocation.action == CodexFlowAction::Resume {
            invocation.card_id.clone().unwrap_or_default()
        } else {
            let drafts = self.roots.state.join("projects").join(&key).join("drafts");
            let expanded = invocation
                .file
                .replace("${drafts}", &drafts.to_string_lossy());
            // Only expand a complete variable name, not e.g. `$draftsmanship`.
            let expanded = replace_drafts(&expanded, &drafts);
            let path = resolve_path(&base, &expanded, &self.roots.home);
            // Any other variable hides the card file, and with it the
            // frontmatter ID, so the stem would only be a guess.
            if path.to_string_lossy().contains('$') {
                return Err(Unresolved::new(
                    None,
                    Some(&key),
                    "Unknown card path variable",
                ));
            }
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            read_bounded(&path, CARD_LIMIT)
                .and_then(|s| frontmatter_id(&s))
                .unwrap_or(stem)
        };
        if !valid_card_id(&id) {
            return Err(Unresolved::new(Some(id), Some(&key), "Invalid card ID"));
        }
        Ok((key, id))
    }

    pub fn snapshot(&mut self) -> CodexFlowSnapshot {
        let mut snapshot = CodexFlowSnapshot::default();
        let mut indices = HashMap::<(String, String), usize>::new();
        // Read each record once per frame, even when task + resumes name it.
        let mut records = HashMap::new();
        for dispatch in self.dispatches.clone() {
            let resolved = self.resolve(&dispatch);
            let (key, id) = match resolved {
                Ok(pair) => pair,
                Err(unresolved) => {
                    snapshot.unresolved.push(CodexFlowUnresolved {
                        key: dispatch.key,
                        card_id: unresolved.card_id,
                        project_key: unresolved.project_key,
                        reason: unresolved.reason,
                    });
                    continue;
                }
            };
            let identity = (key.clone(), id.clone());
            let record = records.entry(identity.clone()).or_insert_with(|| {
                let dir = card_dir(&self.roots, &key, &id)?;
                let project = self.roots.state.join("projects").join(&key);
                read_record(&project, &dir).map(|(_, c)| c)
            });
            let mut card = match record {
                Ok(card) => card.clone(),
                Err(reason) => {
                    snapshot.unresolved.push(CodexFlowUnresolved {
                        key: dispatch.key,
                        card_id: Some(id),
                        project_key: Some(key),
                        reason: reason.clone(),
                    });
                    continue;
                }
            };
            if dispatch.invocation.action == CodexFlowAction::Task
                && card.created_at.is_some_and(|created| {
                    created.timestamp_millis().saturating_add(5000) < dispatch.dispatched_at_ms
                })
            {
                snapshot.unresolved.push(CodexFlowUnresolved {
                    key: dispatch.key,
                    card_id: Some(id),
                    project_key: Some(key),
                    reason: zeron_proto::codex_flow::UNRESOLVED_CARD_IN_USE.into(),
                });
                continue;
            }
            if let Some(index) = indices.get(&identity) {
                snapshot.cards[*index].dispatch_keys.push(dispatch.key);
            } else {
                card.dispatch_keys.push(dispatch.key);
                indices.insert(identity, snapshot.cards.len());
                snapshot.cards.push(card);
            }
        }
        snapshot
    }

    pub fn poll_interval(&self, snapshot: &CodexFlowSnapshot) -> Duration {
        let recent = snapshot.unresolved.iter().any(|u| {
            self.dispatches.iter().any(|d| {
                d.key == u.key
                    && Utc::now()
                        .timestamp_millis()
                        .saturating_sub(d.dispatched_at_ms)
                        < 120_000
            })
        });
        Duration::from_secs(
            if recent || snapshot.cards.iter().any(|c| c.phase.is_active()) {
                1
            } else {
                3
            },
        )
    }
}

fn replace_drafts(path: &str, drafts: &Path) -> String {
    let mut result = String::new();
    let mut rest = path;
    while let Some(i) = rest.find("$drafts") {
        result.push_str(&rest[..i]);
        rest = &rest[i + 7..];
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            result.push_str("$drafts");
        } else {
            result.push_str(&drafts.to_string_lossy());
        }
    }
    result.push_str(rest);
    result
}

fn frontmatter_id(body: &str) -> Option<String> {
    let mut lines = body.lines();
    if lines.next()? != "---" {
        return None;
    }
    let mut id = None;
    for line in lines {
        if line == "---" {
            return id;
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(value) = line.strip_prefix("id:") {
            id = Some(value.trim().to_owned());
        }
    }
    None
}

fn project_key(repo: &Path) -> Result<String, String> {
    fn git(repo: &Path, args: &[&str]) -> Result<PathBuf, String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .map_err(|_| "Not a Git checkout")?;
        if !out.status.success() {
            return Err("Not a Git checkout".into());
        }
        // Git paths are OS byte strings, just as Python's os.fsencode(common).
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let mut bytes = out.stdout;
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
            }
            Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
        }
        #[cfg(not(unix))]
        {
            Ok(PathBuf::from(
                String::from_utf8_lossy(&out.stdout).trim_end(),
            ))
        }
    }
    let top = git(repo, &["rev-parse", "--show-toplevel"])?;
    let common = git(
        &top,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?
    .canonicalize()
    .map_err(|_| "Not a Git checkout".to_owned())?;
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        common.as_os_str().as_bytes()
    };
    #[cfg(not(unix))]
    let bytes = common.to_str().unwrap_or_default().as_bytes();
    Ok(format!("{:x}", Sha256::digest(bytes))[..20].to_owned())
}

fn read_bounded(path: &Path, max: usize) -> Option<String> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > max {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn read_tail(path: &Path, max: usize) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let start = metadata.len().saturating_sub(max as u64);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(max as u64).read_to_end(&mut bytes).ok()?;
    if start > 0 {
        let newline = bytes.iter().position(|b| *b == b'\n')?;
        bytes.drain(..=newline);
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Canonical containment also rejects symlinks that escape the project.
fn safe_path(project: &Path, path: &Path) -> Option<PathBuf> {
    let project = project.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    path.starts_with(project).then_some(path)
}

fn card_dir(roots: &Roots, key: &str, id: &str) -> Result<PathBuf, String> {
    if !valid_project_key(key) {
        return Err("Invalid project key".into());
    }
    if !valid_card_id(id) {
        return Err("Invalid card ID".into());
    }
    let project = roots.state.join("projects").join(key);
    let dir = project.join("cards").join(id);
    safe_path(&project, &dir).ok_or_else(|| zeron_proto::codex_flow::UNRESOLVED_NO_RECORD.into())
}

fn modified(path: &Path) -> Option<DateTime<Utc>> {
    fs::metadata(path).ok()?.modified().ok().map(DateTime::from)
}

fn string(record: &Value, field: &str) -> Option<String> {
    record[field].as_str().map(str::to_owned)
}

fn read_record(project: &Path, dir: &Path) -> Result<(Value, CodexFlowCard), String> {
    let id = dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    // Snapshot locks BEFORE opening the record: a finishing process must not
    // make a still-running snapshot appear interrupted after releasing its lock.
    let held = lock_held(&project.join("locks").join(format!("card-{id}.lock")));
    let path = safe_path(project, &dir.join("record.json"))
        .ok_or(zeron_proto::codex_flow::UNRESOLVED_NO_RECORD)?;
    let record: Value =
        serde_json::from_str(&read_bounded(&path, JSON_LIMIT).ok_or("Unreadable card record")?)
            .map_err(|_| "Unreadable card record")?;
    let review = &record["card_review"];
    let mut phase = CodexFlowPhase::from_record(
        record["status"].as_str().unwrap_or_default(),
        review["status"].as_str(),
    );
    let updated = modified(&path);
    if matches!(phase, CodexFlowPhase::Working | CodexFlowPhase::Reviewing)
        && held == Some(false)
        && updated.is_some_and(|t| Utc::now().signed_duration_since(t).num_seconds() > 10)
    {
        phase = CodexFlowPhase::Interrupted;
    }
    let created_at = record["created"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.with_timezone(&Utc));
    let attempts = record["attempts"]
        .as_u64()
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32;
    let attempt = dir.join(format!("attempt-{attempts}"));
    let attempt_started_at = safe_path(project, &attempt.join("card.md"))
        .as_deref()
        .and_then(modified)
        .or(created_at);
    let mut updated_at = updated;
    if let Some(attempt) = safe_path(project, &attempt) {
        if let Ok(entries) = fs::read_dir(attempt) {
            // An attempt holds a handful of files; bound the per-poll work.
            for entry in entries.flatten().take(256) {
                if let Some(path) = safe_path(project, &entry.path()) {
                    if path.is_file() {
                        updated_at = updated_at.max(modified(&path));
                    }
                }
            }
        }
    }
    let activity = match phase {
        CodexFlowPhase::Working => Some(
            safe_path(project, &attempt.join("receipt.json.events.jsonl"))
                .and_then(|p| read_tail(&p, EVENT_LIMIT))
                .map(|s| activity(&s))
                .unwrap_or_else(|| "Starting worker".into()),
        ),
        CodexFlowPhase::Reviewing => {
            let has_tests = safe_path(project, &attempt)
                .and_then(|p| fs::read_dir(p).ok())
                .is_some_and(|entries| {
                    entries.flatten().any(|e| {
                        let name = e.file_name();
                        let name = name.to_string_lossy();
                        name.starts_with("card-test-") && name.ends_with(".log")
                    })
                });
            let review_dir = project
                .join("cards")
                .join(&id)
                .join("reviews")
                .join(format!(
                    "{}-{}",
                    record["base"].as_str().unwrap_or_default(),
                    record["head"].as_str().unwrap_or_default()
                ));
            Some(
                if has_tests && safe_path(project, &review_dir).is_none() {
                    "Running card tests"
                } else {
                    "Sol is reviewing"
                }
                .into(),
            )
        }
        CodexFlowPhase::Pending => Some("Starting worker".into()),
        _ => None,
    };
    let findings = review["report"]
        .as_str()
        .and_then(|p| safe_path(project, Path::new(p)))
        .and_then(|p| read_bounded(&p, JSON_LIMIT))
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| {
            v["findings"]
                .as_array()
                .map(|a| a.len().min(u32::MAX as usize) as u32)
        });
    let card = CodexFlowCard {
        project_key: project
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        id,
        dispatch_keys: Vec::new(),
        phase,
        role: string(&record, "role").unwrap_or_default(),
        effort: string(&record, "effort"),
        attempts,
        branch: string(&record, "branch"),
        base: string(&record, "base"),
        head: string(&record, "head"),
        created_at,
        attempt_started_at,
        updated_at,
        elapsed_secs: record["seconds"]
            .as_f64()
            .filter(|s| s.is_finite() && *s >= 0.)
            .map(|s| s.round() as u64),
        activity,
        summary: string(&record, "summary").map(|s| {
            clip(
                s.trim().split("\n\n").next().unwrap_or_default().trim(),
                300,
            )
        }),
        test_status: string(review, "test_status"),
        review_status: string(review, "review_status"),
        findings,
        error: string(&record, "error").or_else(|| string(review, "error")),
    };
    Ok((record, card))
}

#[cfg(target_os = "linux")]
fn lock_held(path: &Path) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    // No create, write, or locking operation: only stat and /proc/locks.
    let locks = read_bounded(Path::new("/proc/locks"), JSON_LIMIT)?;
    let inode = match fs::metadata(path) {
        Ok(m) => m.ino(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    Some(locks.lines().any(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        fields.get(1) == Some(&"FLOCK")
            && fields
                .get(5)
                .and_then(|s| s.rsplit(':').next())
                .and_then(|s| s.parse::<u64>().ok())
                == Some(inode)
    }))
}
#[cfg(not(target_os = "linux"))]
fn lock_held(_: &Path) -> Option<bool> {
    None
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        text.chars()
            .take(max - 1)
            .chain(std::iter::once('…'))
            .collect()
    }
}

/// Decode just shell quoting, without running or expanding anything.
fn unwrap_command(command: &str) -> String {
    let trimmed = command.trim();
    let Some((shell, rest)) = trimmed.split_once(char::is_whitespace) else {
        return trimmed.into();
    };
    if !matches!(
        Path::new(shell).file_name().and_then(|s| s.to_str()),
        Some("zsh" | "bash" | "sh")
    ) {
        return trimmed.into();
    }
    let Some(body) = rest
        .trim_start()
        .strip_prefix("-lc ")
        .or_else(|| rest.trim_start().strip_prefix("-c "))
    else {
        return trimmed.into();
    };
    let mut out = String::new();
    let mut quote = None;
    let mut chars = body.trim().chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            (Some('\''), c) => out.push(c),
            (Some('"'), '\\') => match chars.next() {
                Some(c @ ('"' | '\\' | '$' | '`')) => out.push(c),
                Some(c) => {
                    out.push('\\');
                    out.push(c);
                }
                None => out.push('\\'),
            },
            (None, '\\') => {
                if let Some(c) = chars.next() {
                    out.push(c);
                }
            }
            (_, c) => out.push(c),
        }
    }
    if quote.is_none() { out } else { trimmed.into() }
}

fn receipt(text: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(text.trim()).ok()?;
    (matches!(
        value["status"].as_str(),
        Some("done" | "partial" | "blocked")
    ) && value["summary"].is_string())
    .then_some(value)
}

fn activity(events: &str) -> String {
    for line in events.lines().rev() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let item = event.get("item").unwrap_or(&event);
        let text = match item["type"].as_str() {
            Some("command_execution") => format!(
                "Running {}",
                unwrap_command(item["command"].as_str().unwrap_or_default())
            ),
            Some("agent_message") => {
                let text = item["text"].as_str().unwrap_or_default();
                if receipt(text).is_some() || text.trim().is_empty() {
                    continue;
                }
                text.trim().into()
            }
            Some("reasoning") => "Thinking".into(),
            Some("file_change") => {
                let changes = item["changes"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if changes.len() == 1 {
                    format!(
                        "Editing {}",
                        Path::new(changes[0]["path"].as_str().unwrap_or_default())
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    )
                } else {
                    format!("Editing {} files", changes.len())
                }
            }
            Some("mcp_tool_call") => format!(
                "Calling {}.{}",
                item["server"].as_str().unwrap_or_default(),
                item["tool"].as_str().unwrap_or_default()
            ),
            Some("web_search") => "Searching the web".into(),
            _ => continue,
        };
        return clip(text.lines().next().unwrap_or_default(), 160);
    }
    "Starting worker".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dispatch(
        key: &str,
        action: CodexFlowAction,
        file: &str,
        card_id: Option<&str>,
        dispatched_at_ms: i64,
    ) -> CodexFlowDispatch {
        CodexFlowDispatch {
            key: key.into(),
            invocation: CodexFlowInvocation {
                action,
                role: (action == CodexFlowAction::Task).then(|| "sol".into()),
                file: file.into(),
                card_id: card_id.map(Into::into),
                repo: None,
                workdir: None,
                base: None,
            },
            dispatched_at_ms,
        }
    }

    #[test]
    fn resolves_dispatches_merges_resumes_and_flags_reused_ids() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let init = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap();
        assert!(init.success());
        let roots = Roots {
            state: temp.path().join("state"),
            home: temp.path().to_path_buf(),
        };
        let key = project_key(&repo).unwrap();
        let project = roots.state.join("projects").join(&key);
        // The frontmatter ID wins over the file stem.
        fs::create_dir_all(project.join("drafts")).unwrap();
        fs::write(
            project.join("drafts/ui.md"),
            "---\nid: lane-ui\n---\nBuild it.\n",
        )
        .unwrap();
        let card = project.join("cards/lane-ui");
        fs::create_dir_all(card.join("attempt-1")).unwrap();
        fs::write(card.join("attempt-1/card.md"), "Build it.\n").unwrap();
        let created = Utc::now();
        fs::write(
            card.join("record.json"),
            json!({
                "id": "lane-ui", "status": "done", "role": "sol", "attempts": 1,
                "created": created.to_rfc3339(),
                "card_review": {"status": "passed", "test_status": "passed", "review_status": "passed"}
            })
            .to_string(),
        )
        .unwrap();
        let turn = created.timestamp_millis() - 1_000;
        let mut watch = CardsWatch::new(
            roots,
            Some(repo),
            vec![
                dispatch("t#0", CodexFlowAction::Task, "$drafts/ui.md", None, turn),
                dispatch(
                    "t#1",
                    CodexFlowAction::Resume,
                    "fix.md",
                    Some("lane-ui"),
                    turn,
                ),
                dispatch(
                    "t#2",
                    CodexFlowAction::Task,
                    "${drafts}/new-card.md",
                    None,
                    turn,
                ),
                // The same card dispatched again an hour after its record was
                // written: codex-flow-lite refuses it, so it is not this card.
                dispatch(
                    "t#3",
                    CodexFlowAction::Task,
                    "$drafts/ui.md",
                    None,
                    turn + 3_600_000,
                ),
                // An unknown directory variable hides the frontmatter, so the
                // matching stem must not claim the existing card.
                dispatch(
                    "t#4",
                    CodexFlowAction::Task,
                    "$CARD_DIR/lane-ui.md",
                    None,
                    turn,
                ),
            ],
        );
        let snapshot = watch.snapshot();
        assert_eq!(snapshot.cards.len(), 1);
        let card = &snapshot.cards[0];
        assert_eq!(
            (card.id.as_str(), card.phase),
            ("lane-ui", CodexFlowPhase::Passed)
        );
        assert_eq!(card.project_key, key);
        assert_eq!(card.dispatch_keys, ["t#0", "t#1"]);
        let unresolved: Vec<_> = snapshot
            .unresolved
            .iter()
            .map(|u| {
                (
                    u.key.as_str(),
                    u.card_id.as_deref(),
                    u.project_key.as_deref(),
                    u.reason.as_str(),
                )
            })
            .collect();
        assert_eq!(
            unresolved,
            [
                (
                    "t#2",
                    Some("new-card"),
                    Some(key.as_str()),
                    UNRESOLVED_NO_RECORD
                ),
                (
                    "t#3",
                    Some("lane-ui"),
                    Some(key.as_str()),
                    UNRESOLVED_CARD_IN_USE
                ),
                (
                    "t#4",
                    None,
                    Some(key.as_str()),
                    "Unknown card path variable"
                ),
            ]
        );
        // A just-dispatched card keeps the poll fast until its record appears.
        assert_eq!(watch.poll_interval(&snapshot), Duration::from_secs(1));
    }
}
