//! The desktop only watches the engine's bounded, read-only codex-flow bridge.
//! A chat shared by multiple panes/windows still owns just one cards watch.
use crate::{
    codex_flow_rows::{CodexFlowLane, CodexFlowRow},
    engine::rpc::{Rpc, Watch},
};
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};
use zeron_proto::codex_flow::{
    CodexFlowDispatch, CodexFlowSnapshot, valid_card_id, valid_project_key,
};
use zgx_script::{ScriptHost, Shared, Value};

thread_local! {
    static CARDS: RefCell<HashMap<(String, String), Weak<Cards>>> = RefCell::default();
}

#[derive(Default)]
pub(crate) struct Surface {
    output: Option<Rc<Output>>,
    cards: RefCell<Option<Rc<Cards>>>,
}
struct Output {
    rows: Shared,
    unavailable: Shared,
    previous: RefCell<Vec<CodexFlowRow>>,
    dispatches: RefCell<Vec<CodexFlowDispatch>>,
}
struct Cards {
    chat: String,
    device: String,
    target: RefCell<Option<String>>,
    dispatches: RefCell<Vec<CodexFlowDispatch>>,
    first_seen: RefCell<HashMap<String, i64>>,
    snapshot: RefCell<Option<CodexFlowSnapshot>>,
    watch: RefCell<Option<Watch>>,
    rpc: RefCell<Option<Rpc>>,
    outputs: RefCell<Vec<Weak<Output>>>,
    unavailable: RefCell<bool>,
    deadline: Cell<Option<i64>>,
}

impl Surface {
    pub(crate) fn new(host: &ScriptHost, prefix: &str) -> Self {
        Self {
            output: Some(Rc::new(Output {
                rows: host.shared(
                    &format!("{prefix}.codex_flow.rows"),
                    Value::List(Rc::from([])),
                ),
                unavailable: host.shared(
                    &format!("{prefix}.codex_flow.unavailable"),
                    Value::Bool(false),
                ),
                previous: RefCell::default(),
                dispatches: RefCell::default(),
            })),
            cards: RefCell::default(),
        }
    }
    pub(crate) fn clear(&self) {
        if let Some(cards) = self.cards.borrow_mut().take()
            && let Some(output) = &self.output
        {
            cards.outputs.borrow_mut().retain(|weak| {
                weak.upgrade()
                    .is_some_and(|other| !Rc::ptr_eq(&other, output))
            });
            if !cards.outputs.borrow().is_empty() {
                let rpc = cards.rpc.borrow().clone();
                let target = cards.target.borrow().clone();
                cards.refresh(rpc, target, false);
            }
        }
        if let Some(output) = &self.output {
            output.publish(&[], "");
            output.unavailable.set(Value::Bool(false));
        }
    }
    pub(crate) fn update(
        &self,
        rpc: Option<Rpc>,
        chat: &str,
        device: &str,
        target: Option<String>,
        dispatches: Vec<CodexFlowDispatch>,
    ) {
        let Some(output) = &self.output else { return };
        if chat.starts_with("codex-flow:") || dispatches.is_empty() {
            self.clear();
            return;
        }
        let cards = CARDS.with(|all| {
            let mut all = all.borrow_mut();
            all.retain(|_, weak| weak.strong_count() > 0);
            let key = (chat.to_owned(), device.to_owned());
            all.entry(key).or_default().upgrade().unwrap_or_else(|| {
                let cards = Rc::new(Cards {
                    chat: chat.into(),
                    device: device.into(),
                    target: RefCell::new(target.clone()),
                    dispatches: RefCell::default(),
                    first_seen: RefCell::default(),
                    snapshot: RefCell::default(),
                    watch: RefCell::default(),
                    rpc: RefCell::default(),
                    outputs: RefCell::default(),
                    unavailable: RefCell::new(false),
                    deadline: Cell::new(None),
                });
                all.insert((chat.into(), device.into()), Rc::downgrade(&cards));
                cards
            })
        });
        let changed = self
            .cards
            .borrow()
            .as_ref()
            .is_none_or(|old| !Rc::ptr_eq(old, &cards));
        if changed {
            self.clear();
            cards.outputs.borrow_mut().push(Rc::downgrade(output));
            *self.cards.borrow_mut() = Some(cards.clone());
        }
        *output.dispatches.borrow_mut() = dispatches;
        cards.refresh(rpc, target, changed);
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        self.clear();
    }
}
impl Cards {
    fn refresh(self: &Rc<Self>, rpc: Option<Rpc>, target: Option<String>, changed: bool) {
        // Opening tails in two windows may cover different portions of a chat.
        // Union them instead of repeatedly shrinking/restarting the same watch.
        let mut seen_keys = HashSet::new();
        let mut dispatches: Vec<_> = self
            .outputs
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .flat_map(|o| o.dispatches.borrow().clone())
            .filter(|d| seen_keys.insert(d.key.clone()))
            .collect();
        dispatches.sort_by_key(|d| d.dispatched_at_ms);
        let restart = *self.dispatches.borrow() != dispatches
            || *self.target.borrow() != target
            || self.rpc.borrow().as_ref().is_none_or(|old| {
                old.is_closed() || rpc.as_ref().is_some_and(|next| !old.same(next))
            });
        if restart {
            let now = now_ms();
            let mut seen = self.first_seen.borrow_mut();
            seen.retain(|key, _| dispatches.iter().any(|d| &d.key == key));
            for d in &dispatches {
                seen.entry(d.key.clone()).or_insert(now);
            }
            drop(seen);
            *self.dispatches.borrow_mut() = dispatches;
            *self.target.borrow_mut() = target;
            self.watch.borrow_mut().take();
            *self.rpc.borrow_mut() = rpc.clone();
            *self.unavailable.borrow_mut() = false;
            self.publish();
            if let Some(rpc) = rpc.filter(|r| !r.is_closed()) {
                let mut params =
                    json!({ "chatId": self.chat, "dispatches": &*self.dispatches.borrow() });
                if let Some(target) = self.target.borrow().as_ref() {
                    params["targetDeviceId"] = json!(target);
                }
                let (item, end) = (Rc::downgrade(self), Rc::downgrade(self));
                // watch_ending checks terminal RPC errors, including older hosts' unknown method.
                let watch = rpc.watch_ending(
                    "WatchCodexFlowCards",
                    params,
                    move |frame| {
                        if let Some(cards) = item.upgrade()
                            && let Ok(snapshot) = serde_json::from_value(frame)
                        {
                            *cards.snapshot.borrow_mut() = Some(snapshot);
                            *cards.unavailable.borrow_mut() = false;
                            cards.publish();
                        }
                    },
                    move |_why| {
                        if let Some(cards) = end.upgrade() {
                            *cards.unavailable.borrow_mut() = true;
                            cards.publish();
                        }
                    },
                );
                *self.watch.borrow_mut() = Some(watch);
            }
        } else if changed {
            self.publish();
        }
    }
    fn publish(self: &Rc<Self>) {
        let dispatches = self.dispatches.borrow();
        let keys: HashSet<_> = dispatches.iter().map(|d| d.key.as_str()).collect();
        let snapshot = self
            .snapshot
            .borrow()
            .as_ref()
            .map(|snapshot| CodexFlowSnapshot {
                cards: snapshot
                    .cards
                    .iter()
                    .filter(|c| c.dispatch_keys.iter().any(|k| keys.contains(k.as_str())))
                    .cloned()
                    .collect(),
                unresolved: snapshot.unresolved.clone(),
            });
        let lane = CodexFlowLane::new_with_first_seen(
            &dispatches,
            snapshot.as_ref(),
            now_ms(),
            Some(&self.first_seen.borrow()),
        );
        // A visible Starting row has one deadline, not a polling timer. The
        // engine emits only on change, so an absent record still needs to age out.
        let now = now_ms();
        let deadline = lane
            .active
            .iter()
            .filter(|r| {
                r.card.is_none()
                    && r.detail.as_deref() == Some(zeron_proto::codex_flow::UNRESOLVED_NO_RECORD)
            })
            .map(|r| {
                r.started_at_ms
                    .max(
                        self.first_seen
                            .borrow()
                            .get(&r.key)
                            .copied()
                            .unwrap_or(r.started_at_ms),
                    )
                    .saturating_add(120_001)
            })
            .filter(|at| *at > now)
            .min();
        if self.deadline.replace(deadline) != deadline
            && let Some(at) = deadline
        {
            let weak = Rc::downgrade(self);
            crate::engine::get().spawn(async move {
                zgx::timer::sleep(std::time::Duration::from_millis(
                    at.saturating_sub(now) as u64
                ))
                .await;
                if let Some(cards) = weak.upgrade()
                    && cards.deadline.get() == Some(at)
                {
                    cards.deadline.set(None);
                    cards.publish();
                }
            });
        }
        let rows: Vec<_> = lane
            .active
            .into_iter()
            .chain(lane.attention)
            .chain(lane.passed)
            .collect();
        self.outputs.borrow_mut().retain(|weak| {
            let Some(output) = weak.upgrade() else {
                return false;
            };
            output.publish(&rows, &self.device);
            output
                .unavailable
                .set(Value::Bool(*self.unavailable.borrow()));
            true
        });
    }
}
impl Output {
    fn publish(&self, rows: &[CodexFlowRow], device: &str) {
        let mut old = self.previous.borrow_mut();
        if old.as_slice() == rows {
            return;
        }
        // Keep unchanged Luau row values. Only changed entries are converted and
        // replaced; a streaming activity event never serializes the whole list.
        let by_key: HashMap<_, _> = old
            .iter()
            .enumerate()
            .map(|(i, row)| (row.key.as_str(), i))
            .collect();
        let changes: Vec<_> = self.rows.with_untracked(|value| {
            rows.iter()
                .enumerate()
                .filter(|(i, row)| old.get(*i) != Some(row))
                .map(|(i, row)| {
                    let kept = by_key
                        .get(row.key.as_str())
                        .copied()
                        .filter(|at| old.get(*at) == Some(row))
                        .and_then(|at| value.list().get(at))
                        .cloned();
                    (i, kept.unwrap_or_else(|| row_value(row, device)))
                })
                .collect()
        });
        self.rows.signal().mutate(|value| {
            if value.list().len() != rows.len() {
                let mut list = value.list().to_vec();
                list.resize(rows.len(), Value::Nil);
                *value = Value::List(list.into());
            }
            let Value::List(list) = value else {
                return false;
            };
            for (i, row) in changes {
                Rc::make_mut(list)[i] = row;
            }
            true
        });
        *old = rows.to_vec();
    }
}
fn row_value(row: &CodexFlowRow, device: &str) -> Value {
    let phase = match row.phase {
        zeron_proto::codex_flow::CodexFlowPhase::NoChanges => "no_changes".into(),
        zeron_proto::codex_flow::CodexFlowPhase::NeedsChanges => "needs_changes".into(),
        zeron_proto::codex_flow::CodexFlowPhase::TestsFailed => "tests_failed".into(),
        zeron_proto::codex_flow::CodexFlowPhase::TestsUnverified => "tests_unverified".into(),
        other => format!("{other:?}").to_lowercase(),
    };
    let doc = row
        .card
        .as_ref()
        .map(|c| format!("codex-flow:{device}:{}:{}", c.project_key, c.id));
    Value::from_json(&json!({"key": row.key, "title": row.title, "phase": phase,
        "started_at": row.started_at_ms as f64 / 1000., "updated_at": row.updated_at_ms as f64 / 1000.,
        "detail": row.detail, "card": row.card, "doc": doc}).to_string()).unwrap_or(Value::Nil)
}
pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Synthetic worker documents are never ordinary engine documents or blobs.
pub(crate) fn transcript_params(doc: &str, chat: &str) -> Option<Json> {
    let rest = doc.strip_prefix("codex-flow:")?;
    let mut parts = rest.rsplitn(3, ':');
    let (card, project, device) = (parts.next()?, parts.next()?, parts.next()?);
    if device.is_empty()
        || !valid_project_key(project)
        || !valid_card_id(card)
        || chat.starts_with("codex-flow:")
        || chat.is_empty()
    {
        return None;
    }
    Some(json!({ "chatId": chat, "projectKey": project, "cardId": card, "targetDeviceId": device }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_docs_are_validated_before_routing() {
        let params =
            transcript_params("codex-flow:device:ce825d28e48449065779:F6", "chat").unwrap();
        assert_eq!(params["targetDeviceId"], "device");
        assert_eq!(params["cardId"], "F6");
        for doc in [
            "ordinary",
            "codex-flow:device:../x:F6",
            "codex-flow:device:ce825d28e48449065779:../bad",
            "codex-flow::ce825d28e48449065779:F6",
        ] {
            assert!(transcript_params(doc, "chat").is_none());
        }
    }
}

#[cfg(test)]
#[path = "codex_flow_tests.rs"]
mod watch_tests;
