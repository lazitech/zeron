use super::*;
use std::{
    future::Future,
    net::TcpListener,
    pin::pin,
    sync::mpsc,
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};
use zgx_script::testing::TestApp;

// A real websocket to the normal RPC transport, with no engine or user data.
// The peer stays open until the test has checked the cancellation frame.
enum Peer {
    Send(Json),
    Read,
    Close,
}
fn connection() -> (
    Rpc,
    mpsc::Sender<Peer>,
    mpsc::Receiver<Json>,
    std::thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    let (out, received) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        while let Ok(command) = rx.recv() {
            match command {
                Peer::Send(value) => socket
                    .send(tungstenite::Message::text(value.to_string()))
                    .unwrap(),
                Peer::Read => {
                    let message = socket.read().unwrap();
                    out.send(serde_json::from_str(message.to_text().unwrap()).unwrap())
                        .unwrap();
                }
                Peer::Close => {
                    let _ = socket.close(None);
                    break;
                }
            }
        }
    });
    let mut future = pin!(crate::engine::rpc::connect(port, None));
    let mut context = Context::from_waker(Waker::noop());
    let deadline = Instant::now() + Duration::from_secs(5);
    let rpc = loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(Ok(rpc)) => break rpc,
            Poll::Ready(Err(error)) => panic!("test connection failed: {error:?}"),
            Poll::Pending => {
                assert!(Instant::now() < deadline, "test connection timed out");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    };
    (rpc, tx, received, thread)
}
fn read(tx: &mpsc::Sender<Peer>, received: &mpsc::Receiver<Json>) -> Json {
    tx.send(Peer::Read).unwrap();
    received
        .recv_timeout(Duration::from_secs(5))
        .expect("RPC request")
}
fn pump_until(rpc: &Rpc, predicate: impl Fn() -> bool) {
    let mut pump = pin!(rpc.pump());
    let mut context = Context::from_waker(Waker::noop());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !predicate() {
        assert!(
            pump.as_mut().poll(&mut context).is_pending(),
            "connection closed early"
        );
        assert!(Instant::now() < deadline, "RPC response timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn fixture_view(app: &TestApp, rpc: Rpc) -> Rc<View> {
    Rc::new(View {
        codex_flow: crate::codex_flow::Surface::default(),
        worker_parent: RefCell::new(Some("parent-chat".into())),
        session: app.host.shared("worker.session", Value::Nil),
        messages: app
            .host
            .shared("worker.messages", Value::List(Rc::from([]))),
        subagents: app
            .host
            .shared("worker.subagents", Value::List(Rc::from([]))),
        draft: app.host.shared("worker.draft", draft_value("", "")),
        rpc: RefCell::new(Some(rpc)),
        open: RefCell::new(Some(Open {
            id: "codex-flow:remote-device:ce825d28e48449065779:F6".into(),
            ..Open::default()
        })),
        pending: RefCell::default(),
        generation: Cell::new(0),
        snapshot: Cell::new(false),
    })
}
fn json_of(shared: &Shared) -> Json {
    shared.with_untracked(|v| serde_json::from_str(&v.to_json()).unwrap())
}

#[test]
fn worker_file_context_leaves_nonabsolute_parent_directories_to_the_engine() {
    for cwd in [None, Some("~"), Some("relative")] {
        let value = worker_session("codex-flow:doc", "parent", "device", cwd, false, false);
        let session: Json = serde_json::from_str(&value.to_json()).unwrap();
        assert_eq!(session["file_session"]["id"], "parent");
        assert_eq!(session["file_session"]["absolute_paths"], false);
    }
}

#[test]
fn dispatches_follow_patched_commands_and_survive_entry_folding() {
    let mut entry = Entry::new(json!({"id":"entry", "createdAt":123456, "parts":[
        {"id":"tool", "kind":"tool", "call":{"kind":"exec", "command":"echo waiting"}}
    ]}));
    assert!(entry.flow_dispatches().is_empty());
    entry.json_mut().unwrap()["parts"][0]["call"]["command"] =
        json!("env timeout 5 codex-flow-lite task sol cards/example.md");
    let updated = entry.flow_dispatches();
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].key, "tool#0");
    assert_eq!(updated[0].dispatched_at_ms, 123456);
    assert_eq!(updated[0].invocation.file, "cards/example.md");
    assert!(entry.take_json().is_some());
    assert_eq!(entry.flow_dispatches(), updated);
}

#[test]
fn synthetic_worker_uses_only_the_remote_transcript_stream_and_reports_old_host() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let (rpc, peer, received, server) = connection();
    let view = fixture_view(&app, rpc.clone());
    view.subscribe();
    let request = read(&peer, &received);
    assert_eq!(request["method"], "WatchCodexFlowTranscript");
    assert_eq!(
        request["params"],
        json!({ "chatId":"parent-chat", "targetDeviceId":"remote-device", "projectKey":"ce825d28e48449065779", "cardId":"F6" })
    );
    let id = request["id"].clone();
    assert_eq!(json_of(&view.session)["file_session"]["id"], "parent-chat");
    assert_eq!(
        json_of(&view.session)["file_session"]["device"],
        "remote-device"
    );
    peer.send(Peer::Send(
        json!({"id":id, "item":{"live":true, "worktree":"/work/card", "entries":[
            {"id":"worker-message", "role":"assistant", "status":"complete", "createdAt":1000,
             "parts":[{"id":"p", "kind":"text", "text":"worker transcript"}]},
            {"id":"review-message", "role":"assistant", "status":"complete", "createdAt":2000,
             "parts":[{"id":"review", "kind":"text", "text":"stable review"}]}
        ]}}),
    ))
    .unwrap();
    pump_until(&rpc, || {
        json_of(&view.messages)
            .to_string()
            .contains("worker transcript")
    });
    assert_eq!(json_of(&view.session)["working"], true);
    assert_eq!(json_of(&view.session)["file_session"]["cwd"], "/work/card");
    let before = view
        .messages
        .with_untracked(|value| value.list()[1].clone());
    peer.send(Peer::Send(
        json!({"id":id, "item":{"live":false, "worktree":"/work/card", "entries":[
            {"id":"worker-message", "role":"assistant", "status":"complete", "createdAt":1000,
             "parts":[{"id":"p", "kind":"text", "text":"finished worker transcript"}]},
            {"id":"review-message", "role":"assistant", "status":"complete", "createdAt":2000,
             "parts":[{"id":"review", "kind":"text", "text":"stable review"}]}
        ]}}),
    ))
    .unwrap();
    pump_until(&rpc, || {
        json_of(&view.messages)
            .to_string()
            .contains("finished worker transcript")
    });
    assert_eq!(json_of(&view.session)["working"], false);
    let after = view
        .messages
        .with_untracked(|value| value.list()[1].clone());
    let (Value::Map(before), Value::Map(after)) = (before, after) else {
        panic!("transcript rows are maps")
    };
    assert!(
        Rc::ptr_eq(&before, &after),
        "unchanged transcript entries stay in place"
    );
    peer.send(Peer::Send(
        json!({"id":id, "err":"unknown method WatchCodexFlowTranscript"}),
    ))
    .unwrap();
    pump_until(&rpc, || {
        json_of(&view.session)["codex_flow_unavailable"] == true
    });
    assert_eq!(
        json_of(&view.session)["id"],
        "codex-flow:remote-device:ce825d28e48449065779:F6"
    );
    assert_eq!(json_of(&view.session)["file_session"]["id"], "parent-chat");
    assert_eq!(json_of(&view.session)["file_session"]["cwd"], "/work/card");
    // A second close-time request would expose a spurious doc, blob or queue
    // watch; there are no such watches after a terminal error.
    assert_eq!(view.open.borrow().as_ref().unwrap().watches.len(), 1);
    peer.send(Peer::Close).unwrap();
    server.join().unwrap();
}

#[test]
fn closing_worker_cancels_its_transcript_without_a_doc_watch() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let (rpc, peer, received, server) = connection();
    let view = fixture_view(&app, rpc.clone());
    view.subscribe();
    let request = read(&peer, &received);
    assert_eq!(request["method"], "WatchCodexFlowTranscript");
    // No transcript frame has arrived, so closing does not retain an old chat.
    view.open_chat(None);
    let cancellation = read(&peer, &received);
    assert_eq!(cancellation, json!({"id":request["id"], "cancel":true}));
    peer.send(Peer::Close).unwrap();
    server.join().unwrap();
}

#[test]
fn malformed_synthetic_doc_never_falls_back_to_doc_subscription() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let (rpc, peer, _received, server) = connection();
    let view = fixture_view(&app, rpc);
    view.open.borrow_mut().as_mut().unwrap().id = "codex-flow:bad".into();
    view.subscribe();
    assert!(view.open.borrow().as_ref().unwrap().watches.is_empty());
    peer.send(Peer::Close).unwrap();
    server.join().unwrap();
}
