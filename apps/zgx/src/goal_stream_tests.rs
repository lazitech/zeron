use super::*;
use serde_json::json;
use zgx_script::testing::TestApp;

#[test]
fn goal_results_beyond_the_whole_tail_preserve_streaming_patches_and_draft() {
    let app = TestApp::new(|runtime| ScriptHost::inline(runtime, "app", "return ui.text { \"x\" }"));
    let view = Rc::new(View {
        codex_flow: crate::codex_flow::Surface::default(),
        worker_parent: RefCell::default(),
        session: app.host.shared("goal-window.session", Value::Nil),
        messages: app.host.shared("goal-window.messages", Value::List(Rc::from([]))),
        subagents: app.host.shared("goal-window.subagents", Value::List(Rc::from([]))),
        draft: app.host.shared("goal-window.draft", draft_value("", "")),
        rpc: RefCell::default(),
        open: RefCell::new(Some(Open { id: "goal-window".into(), ..Open::default() })),
        pending: RefCell::default(), generation: Cell::new(0), snapshot: Cell::new(false),
    });
    let mut active = json!({"id":"active", "role":"assistant", "status":"streaming", "parts":[
        {"id":"words", "kind":"text", "text":"Working"},
        {"id":"tool", "kind":"tool", "call":{"kind":"exec", "command":"build"},
         "resolved":false, "output":"in-flight output"}
    ]});
    view.heard_frame(json!({"reset":[active.clone()]}));
    let mut after = "active".to_owned();
    let count = WHOLE_TAIL * 2 + 9;
    for i in 1..count {
        let id = format!("refresh-{i}");
        view.heard_frame(json!({"upsert":[{"after":after, "entry":{
            "id":id, "role":"assistant", "status":"complete", "parts":[
                {"id":"result", "kind":"text", "text":"Goal status updated."}
            ]
        }}], "count":i + 1}));
        after = id;
    }
    {
        let slot = view.open.borrow();
        let open = slot.as_ref().unwrap();
        assert!(open.entries[0].json.is_some(), "a live entry must not settle beyond the positional tail");
        assert!(open.entries[1].json.is_none(), "completed entries between the live reply and the tail still settle");
        assert!(!matches!(open.built["active"].row, Some(Value::Folded(_))));
    }
    // A stepped rebuild must not hand the older live entry to the fold worker.
    {
        let mut slot = view.open.borrow_mut();
        let open = slot.as_mut().unwrap();
        open.built.remove("active");
        open.builds_started = false;
    }
    let mut again = view.step();
    assert!(view.open.borrow().as_ref().unwrap().entries[0].json.is_some(), "the folding selection keeps active JSON on the host");
    while again {
        again = view.step();
    }
    view.heard_frame(json!({"append":[{"entry":"active", "part":"words", "text":" still", "len":13}], "count":count}));
    active["parts"][0]["text"] = json!("Working still");
    active["parts"][1]["output"] = json!("updated in-flight output");
    view.heard_frame(json!({"parts":[{"entry":"active", "at":1, "part":active["parts"][1], "len":2}], "count":count}));
    assert_eq!(view.generation.get(), 0, "patches must apply without a fallback resubscription");
    {
        let slot = view.open.borrow();
        let open = slot.as_ref().unwrap();
        assert_eq!(open.entries[0]["parts"][0]["text"], "Working still");
        assert_eq!(open.entries[0]["parts"][1]["output"], "updated in-flight output");
        assert_eq!(open.entries[0]["parts"][1]["resolved"], false);
    }
    let draft = view.draft.signal().with_untracked(Clone::clone);
    assert_eq!(draft.field("id").map(text).as_deref(), Some("active"));
    assert_eq!(draft.field("text").map(text).as_deref(), Some("Working still"));

    active["status"] = json!("complete");
    active["parts"][1]["resolved"] = json!(true);
    view.heard_frame(json!({"upsert":[{"after":null, "entry":active}], "count":count}));
    let slot = view.open.borrow();
    let open = slot.as_ref().unwrap();
    assert!(open.entries[0].json.is_none(), "the completed reply settles normally");
    assert!(matches!(open.built["active"].row, Some(Value::Folded(_))));
    let draft = view.draft.signal().with_untracked(Clone::clone);
    assert_eq!(draft.field("id").map(text).as_deref(), Some(""));
}

#[test]
fn an_unresolved_tool_keeps_a_nonstreaming_entry_editable_until_it_resolves() {
    let json = json!({"id":"tool-owner", "role":"assistant", "status":"complete", "parts":[
        {"id":"tool", "kind":"tool", "call":{"kind":"exec", "command":"build"},
         "resolved":false, "output":"in-flight output"}
    ]});
    let context = Rc::new(RowContext { doc: "tool-owner".into(), device: None, model: None });
    let mut entries = vec![Entry::new(json)];
    let mut older_todo = None;
    assert!(!matches!(built_for(entries[0].json.as_ref().unwrap(), &context, true).row, Some(Value::Folded(_))));
    assert!(entries[0].take_json().is_none(), "the fold worker must not take an unresolved tool");
    settle(&mut entries[0], 0, &mut older_todo);
    assert!(entries[0].json.is_some());

    let mut patch = json!({"parts":[{"entry":"tool-owner", "at":0, "len":1, "part":{
        "id":"tool", "kind":"tool", "call":{"kind":"exec", "command":"build"},
        "resolved":true, "output":"finished output"
    }}], "count":1});
    apply_counted(&mut entries, &mut patch, true).unwrap();
    assert_eq!(entries[0]["parts"][0]["output"], "finished output");
    assert!(matches!(built_for(entries[0].json.as_ref().unwrap(), &context, true).row, Some(Value::Folded(_))));
    settle(&mut entries[0], 0, &mut older_todo);
    assert!(entries[0].json.is_none(), "resolved entries settle normally");
}
