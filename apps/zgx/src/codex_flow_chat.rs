//! Small wiring layer between the ordinary transcript view and worker watches.
use super::*;

impl View {
    pub(super) fn publish_worker_messages(&self, rows: Vec<Value>) {
        self.messages.signal().mutate(|value| {
            if value.list() == rows.as_slice() {
                return false;
            }
            if value.list().len() != rows.len() {
                let mut kept = value.list().to_vec();
                kept.resize(rows.len(), Value::Nil);
                *value = Value::List(kept.into());
            }
            let Value::List(kept) = value else {
                return false;
            };
            for (i, row) in rows.into_iter().enumerate() {
                if kept[i] != row {
                    Rc::make_mut(kept)[i] = row;
                }
            }
            true
        });
    }

    pub(super) fn publish_codex_flow(&self) {
        if self.snapshot.get()
            || self
                .open_id()
                .is_some_and(|id| id.starts_with("codex-flow:") || id.contains("--sub--"))
        {
            self.codex_flow.clear();
            return;
        }
        let Some(open) = self.open.borrow().as_ref().map(|o| {
            (
                o.id.clone(),
                o.entries
                    .iter()
                    .flat_map(Entry::flow_dispatches)
                    .collect::<Vec<_>>(),
            )
        }) else {
            self.codex_flow.clear();
            return;
        };
        let chats = CHATS.with(Rc::clone);
        let row = chats.chat(&open.0).unwrap_or(Json::Null);
        let device = row["deviceId"]
            .as_str()
            .filter(|d| !d.is_empty())
            .map(str::to_owned)
            .or_else(|| chats.made_hosts.borrow().get(&open.0).cloned())
            .or_else(|| chats.here.borrow().clone())
            .unwrap_or_else(|| "local".into());
        let mut seen = std::collections::HashSet::new();
        let dispatches = open
            .1
            .into_iter()
            .filter(|d| seen.insert(d.key.clone()))
            .collect();
        self.codex_flow.update(
            self.rpc.borrow().clone(),
            &open.0,
            &device,
            chats.send_target(&open.0, &row),
            dispatches,
        );
    }

    pub(super) fn subscribe_worker(self: &Rc<Self>, rpc: &Rpc, id: &str) {
        // This branch owns every codex-flow: ID, including malformed ones:
        // none may fall back to WatchDocMessages or FetchToolBlob.
        let parent = self.worker_parent.borrow().clone().unwrap_or_default();
        let Some(mut params) = crate::codex_flow::transcript_params(id, &parent) else {
            return;
        };
        let chats = CHATS.with(Rc::clone);
        if params["targetDeviceId"].as_str() == chats.here.borrow().as_deref()
            || params["targetDeviceId"] == "local"
        {
            params.as_object_mut().unwrap().remove("targetDeviceId");
        }
        self.session.set(Value::record([
            ("id", Value::from(id)),
            ("harness", Value::from("codex")),
            ("mark", Value::from("openai")),
        ]));
        let generation = self.generation.get();
        let (item, end) = (Rc::downgrade(self), Rc::downgrade(self));
        let watch = rpc.watch_ending(
            "WatchCodexFlowTranscript",
            params,
            move |mut frame| {
                let Some(view) = item.upgrade().filter(|v| v.generation.get() == generation) else {
                    return;
                };
                let Some(entries) = frame
                    .get_mut("entries")
                    .filter(|v| v.is_array())
                    .map(Json::take)
                else {
                    return;
                };
                // Worker frames already contain the bounded latest twenty attempts.
                // Diffing them keeps unchanged entries and their Luau values in place.
                view.heard_frame(json!({ "reset": entries }));
                view.session.set(Value::record([
                    (
                        "id",
                        Value::from(view.open_id().unwrap_or_default().as_str()),
                    ),
                    ("harness", Value::from("codex")),
                    ("mark", Value::from("openai")),
                    (
                        "working",
                        Value::Bool(frame["live"].as_bool() == Some(true)),
                    ),
                ]));
            },
            move |why| {
                if why == "done" {
                    return;
                }
                if let Some(view) = end.upgrade().filter(|v| v.generation.get() == generation) {
                    view.session.set(Value::record([
                        (
                            "id",
                            Value::from(view.open_id().unwrap_or_default().as_str()),
                        ),
                        ("harness", Value::from("codex")),
                        ("mark", Value::from("openai")),
                        ("codex_flow_unavailable", Value::Bool(true)),
                    ]));
                }
            },
        );
        if let Some(open) = self.open.borrow_mut().as_mut() {
            open.watches = vec![watch];
        }
    }
}

#[cfg(test)]
#[path = "codex_flow_chat_tests.rs"]
mod tests;
