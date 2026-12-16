//! Codex follow-up questions from the retained transcript tail.
use serde_json::{Value as Json, json};
use zeron_doc::{MessagePart, MessageRole, MessageStatus, SessionMessageEntry};
use zgx_script::Value;

/// Keep just the role and asynchronous inputs when an old transcript row is
/// folded out of memory. A question may precede many goal continuations.
pub(crate) fn compact(entry: &Json) -> Json {
    let parts: Vec<Json> = entry["parts"].as_array().into_iter().flatten().filter(|p| {
        p["kind"] == "input" && p["requestId"].as_str().is_some_and(zeron_proto::is_async_question)
    }).cloned().collect();
    json!({"id": entry["id"], "role": entry["role"], "parts": parts})
}

fn entry(json: &Json) -> Option<SessionMessageEntry> {
    let role = match json["role"].as_str()? {
        "assistant" => MessageRole::Assistant,
        "user" => MessageRole::User,
        _ => MessageRole::System,
    };
    let parts = json["parts"].as_array().into_iter().flatten().map(|p| {
        let id = p["id"].as_str().unwrap_or_default().to_owned();
        match p["kind"].as_str() {
            Some("text") => MessagePart::Text { id, text: p["text"].as_str().unwrap_or_default().to_owned() },
            Some("input") => MessagePart::Input {
                id,
                request_id: p["requestId"].as_str().unwrap_or_default().to_owned(),
                questions: serde_json::from_value(p["questions"].clone()).unwrap_or_default(),
                resolved: p["resolved"].as_bool().unwrap_or(false),
                answers: None,
            },
            // Any other part remains a boundary for trailing text recognition.
            _ => MessagePart::Reasoning { id, text: String::new() },
        }
    }).collect();
    Some(SessionMessageEntry {
        id: json["id"].as_str().unwrap_or_default().to_owned(), role, parts,
        created_at: 0, device_id: String::new(),
        status: match json["status"].as_str() {
            Some("complete") => Some(MessageStatus::Complete),
            Some("streaming") => Some(MessageStatus::Streaming),
            Some("aborted") => Some(MessageStatus::Aborted),
            _ => None,
        },
        continuation_of: None, duration_ms: None,
    })
}

pub(crate) fn choice<'a>(harness: &str, live: bool, entries: impl DoubleEndedIterator<Item = &'a Json>) -> Option<Value> {
    if harness != "codex" { return None; }
    let mut newest = entries.rev();
    let last = newest.next()?;
    if last["role"] != "assistant" { return None; }
    // Only the latest row needs its text. Earlier rows only contribute async
    // inputs, so a long goal never clones all its streamed text on updates.
    let mut transcript: Vec<_> = newest.take_while(|e| e["role"] == "assistant")
        .filter_map(|e| entry(&compact(e))).collect();
    transcript.reverse();
    transcript.push(entry(last)?);
    let result = crate::text_choice::pending_followup_question(&transcript, live)?;
    let questions: Vec<Value> = result.questions.iter().map(|q| {
        let options: Vec<Value> = q.options.iter().map(|o| Value::record([
            ("value", Value::from(o.as_str())), ("label", Value::from(o.as_str())),
        ])).collect();
        Value::record([
            ("id", Value::from(q.id.as_str())),
            ("text", Value::from(q.question.as_str())),
            ("header", Value::from(q.header.as_str())),
            ("options", Value::List(options.into())),
            ("multi", Value::Bool(q.multi_select)),
        ])
    }).collect();
    Some(Value::record([
        ("request", Value::from(result.request_id.as_str())),
        ("kind", Value::from(if zeron_proto::is_async_question(&result.request_id) { "async" } else { "text" })),
        ("questions", Value::List(questions.into())),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn question() -> Json {
        json!({"id":"a", "role":"assistant", "status":"streaming", "parts":[
            {"id":"i", "kind":"input", "requestId":"async:one", "resolved":true,
             "questions":[{"id":"q", "header":"Choice", "question":"Which?", "options":["A", "B"]}]}
        ]})
    }
    #[test]
    fn async_survives_tool_and_folded_rows_but_not_a_user_reply() {
        let q = question();
        let closing = json!({"id":"b", "role":"assistant", "status":"complete", "parts":[{"id":"t", "kind":"tool"}]});
        let folded = compact(&q);
        let result = choice("codex", true, [&folded, &closing].into_iter()).unwrap();
        assert_eq!(result.field("request"), Some(&Value::from("async:one")));
        assert_eq!(result.field("kind"), Some(&Value::from("async")));
        let user = compact(&json!({"id":"u", "role":"user", "parts":[]}));
        assert!(choice("codex", true, [&folded, &user, &closing].into_iter()).is_none());
        assert!(choice("claude-code", true, [&q].into_iter()).is_none());
    }
    #[test]
    fn inferred_choice_requires_completed_codex_reply_and_a_settled_turn() {
        let q = json!({"id":"a", "role":"assistant", "status":"complete", "parts":[{"id":"t", "kind":"text", "text":"Which option should I choose?\n\n- Alpha\n- Beta"}]});
        let result = choice("codex", false, [&q].into_iter()).unwrap();
        assert_eq!(result.field("request"), Some(&Value::from("text-choice:a")));
        assert!(choice("codex", true, [&q].into_iter()).is_none());
        assert!(choice("claude-code", false, [&q].into_iter()).is_none());
    }
}
