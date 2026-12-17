//! Small wiring layer between the ordinary transcript view and worker watches.
use super::*;

fn worker_session(
    id: &str,
    parent: &str,
    device: &str,
    cwd: Option<&str>,
    working: bool,
    unavailable: bool,
) -> Value {
    Value::from_json(
        &json!({
            "id": id, "harness": "codex", "mark": "openai", "working": working,
            "codex_flow_unavailable": unavailable,
            "file_session": { "id": parent, "device": device, "cwd": cwd,
                "absolute_paths": cwd.is_some_and(|path| path.starts_with('/')) },
        })
        .to_string(),
    )
    .unwrap()
}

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
        let device = params["targetDeviceId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let row = chats.chat(&parent).unwrap_or(Json::Null);
        let device = if device == "local" {
            row["deviceId"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| chats.here.borrow().clone())
                .unwrap_or_default()
        } else {
            device
        };
        let cwd = row["cwd"].as_str().map(str::to_owned);
        if params["targetDeviceId"].as_str() == chats.here.borrow().as_deref()
            || params["targetDeviceId"] == "local"
        {
            params.as_object_mut().unwrap().remove("targetDeviceId");
        }
        self.session.set(worker_session(
            id,
            &parent,
            &device,
            cwd.as_deref(),
            false,
            false,
        ));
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
                let worktree = frame["worktree"]
                    .as_str()
                    .filter(|p| !p.is_empty())
                    .or(cwd.as_deref());
                view.session.set(worker_session(
                    &view.open_id().unwrap_or_default(),
                    &parent,
                    &device,
                    worktree,
                    frame["live"].as_bool() == Some(true),
                    false,
                ));
            },
            move |why| {
                if why == "done" {
                    return;
                }
                if let Some(view) = end.upgrade().filter(|v| v.generation.get() == generation) {
                    // Keep the last workspace context even if an older host
                    // ends the watch after publishing a transcript.
                    let mut session: Json = view
                        .session
                        .with_untracked(|v| serde_json::from_str(&v.to_json()).unwrap());
                    session["codex_flow_unavailable"] = json!(true);
                    session["working"] = json!(false);
                    view.session
                        .set(Value::from_json(&session.to_string()).unwrap());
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
