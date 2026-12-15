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
fn dispatches() -> Vec<CodexFlowDispatch> {
    crate::codex_flow_rows::dispatches(&json!({"createdAt": 1000, "parts": [
        {"id":"tool1", "kind":"tool", "call":{"kind":"exec", "command":"codex-flow-lite task sol first.md"}},
        {"id":"tool2", "kind":"tool", "call":{"kind":"exec", "command":"codex-flow-lite task sol second.md"}}
    ]}))
}
fn frame(first_activity: &str) -> Json {
    json!({"cards":[
        {"projectKey":"ce825d28e48449065779", "id":"first", "dispatchKeys":["tool1#0"], "phase":"working", "role":"sol", "attempts":1, "activity":first_activity},
        {"projectKey":"ce825d28e48449065779", "id":"second", "dispatchKeys":["tool2#0"], "phase":"passed", "role":"sol", "attempts":1}
    ]})
}
fn rows(surface: &Surface) -> Vec<Value> {
    surface
        .output
        .as_ref()
        .unwrap()
        .rows
        .with_untracked(|value| value.list().to_vec())
}
fn available(surface: &Surface) -> bool {
    surface
        .output
        .as_ref()
        .unwrap()
        .unavailable
        .with_untracked(Value::truthy)
}

#[test]
fn one_remote_watch_fans_out_incremental_rows_and_reports_unknown_method() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let (rpc, peer, received, server) = connection();
    let first = Surface::new(&app.host, "test.first");
    let second = Surface::new(&app.host, "test.second");
    let update = |surface: &Surface| {
        surface.update(
            Some(rpc.clone()),
            "chat-shared",
            "remote",
            Some("remote".into()),
            dispatches(),
        )
    };
    update(&first);
    update(&second);
    let request = read(&peer, &received);
    assert_eq!(request["method"], "WatchCodexFlowCards");
    assert_eq!(request["params"]["targetDeviceId"], "remote");
    assert_eq!(request["params"]["dispatches"].as_array().unwrap().len(), 2);
    assert!(
        Rc::ptr_eq(
            first.cards.borrow().as_ref().unwrap(),
            second.cards.borrow().as_ref().unwrap()
        ),
        "one watch serves both surfaces"
    );
    let id = request["id"].clone();
    peer.send(Peer::Send(json!({"id":id, "item":frame("first progress")})))
        .unwrap();
    pump_until(&rpc, || {
        rows(&first)
            .first()
            .and_then(|r| r.field("card"))
            .and_then(|c| c.field("activity"))
            == Some(&Value::from("first progress"))
    });
    let before = rows(&first);
    assert_eq!(before[0].field("title"), Some(&Value::from("first")));
    assert_eq!(rows(&first), rows(&second));
    peer.send(Peer::Send(json!({"id":id, "item":frame("new progress")})))
        .unwrap();
    pump_until(&rpc, || {
        rows(&first)[0]
            .field("card")
            .and_then(|c| c.field("activity"))
            == Some(&Value::from("new progress"))
    });
    let after = rows(&first);
    let (Value::Map(before), Value::Map(after)) = (&before[1], &after[1]) else {
        panic!("worker row is a map")
    };
    assert!(
        Rc::ptr_eq(before, after),
        "an unchanged worker row retains its value"
    );
    assert_eq!(rows(&first), rows(&second));
    peer.send(Peer::Send(
        json!({"id":id, "err":"unknown method WatchCodexFlowCards"}),
    ))
    .unwrap();
    pump_until(&rpc, || available(&first));
    assert!(available(&second));
    first.clear();
    second.clear();
    peer.send(Peer::Close).unwrap();
    server.join().unwrap();
}

#[test]
fn watch_is_cancelled_only_when_the_last_surface_releases_it() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let (rpc, peer, received, server) = connection();
    let first = Surface::new(&app.host, "test.cancel.first");
    let second = Surface::new(&app.host, "test.cancel.second");
    for surface in [&first, &second] {
        surface.update(
            Some(rpc.clone()),
            "cancel-chat",
            "local-device",
            None,
            dispatches(),
        );
    }
    let request = read(&peer, &received);
    assert_eq!(request["method"], "WatchCodexFlowCards");
    assert!(request["params"].get("targetDeviceId").is_none());
    first.clear();
    assert!(
        second
            .cards
            .borrow()
            .as_ref()
            .unwrap()
            .watch
            .borrow()
            .is_some()
    );
    second.clear();
    let cancellation = read(&peer, &received);
    assert_eq!(cancellation, json!({"id":request["id"], "cancel":true}));
    peer.send(Peer::Close).unwrap();
    server.join().unwrap();
}

#[test]
fn removing_a_contributor_restarts_with_only_surviving_dispatches() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let (rpc, peer, received, server) = connection();
    let full = Surface::new(&app.host, "test.union.full");
    let subset = Surface::new(&app.host, "test.union.subset");
    let all = dispatches();
    full.update(Some(rpc.clone()), "union-chat", "device", None, all.clone());
    let old = read(&peer, &received);
    subset.update(
        Some(rpc.clone()),
        "union-chat",
        "device",
        None,
        vec![all[1].clone()],
    );
    peer.send(Peer::Send(json!({"id":old["id"], "item":frame("working")})))
        .unwrap();
    pump_until(&rpc, || {
        rows(&subset)
            .first()
            .and_then(|r| r.field("card"))
            .and_then(|c| c.field("activity"))
            == Some(&Value::from("working"))
    });
    assert_eq!(rows(&subset).len(), 2);
    full.clear();
    // Stale rows disappear immediately, before the replacement host frame.
    let remaining = rows(&subset);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].field("title"), Some(&Value::from("second")));
    let cancel = read(&peer, &received);
    assert_eq!(cancel, json!({"id":old["id"], "cancel":true}));
    let next = read(&peer, &received);
    assert_eq!(next["method"], "WatchCodexFlowCards");
    assert_eq!(next["params"]["dispatches"].as_array().unwrap().len(), 1);
    assert_eq!(next["params"]["dispatches"][0]["key"], "tool2#0");
    subset.clear();
    peer.send(Peer::Close).unwrap();
    server.join().unwrap();
}

#[test]
fn moving_rows_preserves_each_unchanged_values_identity() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let surface = Surface::new(&app.host, "test.reorder");
    let snapshot: CodexFlowSnapshot = serde_json::from_value(frame("working")).unwrap();
    let lane = CodexFlowLane::new_with_first_seen(&dispatches(), Some(&snapshot), 1000, None);
    let first = lane.active[0].clone();
    let second = lane.passed[0].clone();
    let output = surface.output.as_ref().unwrap();
    output.publish(&[first.clone(), second.clone()], "device");
    let before = rows(&surface);
    output.publish(&[second, first], "device");
    let after = rows(&surface);
    for (a, b) in [(&before[0], &after[1]), (&before[1], &after[0])] {
        let (Value::Map(a), Value::Map(b)) = (a, b) else {
            panic!("worker row is a map")
        };
        assert!(
            Rc::ptr_eq(a, b),
            "unchanged row identity survives a position change"
        );
    }
}

#[test]
fn replacing_a_live_rpc_cancels_the_old_watch_and_opens_the_new_one() {
    let app = TestApp::inline("return ui.text { 'test' }");
    let (old_rpc, old_peer, old_received, old_server) = connection();
    let (new_rpc, new_peer, new_received, new_server) = connection();
    let surface = Surface::new(&app.host, "test.reconnect");
    surface.update(Some(old_rpc), "rpc-chat", "device", None, dispatches());
    let old = read(&old_peer, &old_received);
    assert_eq!(old["method"], "WatchCodexFlowCards");
    surface.update(Some(new_rpc), "rpc-chat", "device", None, dispatches());
    let cancel = read(&old_peer, &old_received);
    assert_eq!(cancel, json!({"id":old["id"], "cancel":true}));
    let next = read(&new_peer, &new_received);
    assert_eq!(next["method"], "WatchCodexFlowCards");
    assert_eq!(next["params"]["chatId"], "rpc-chat");
    assert_eq!(next["params"]["dispatches"], old["params"]["dispatches"]);
    surface.clear();
    old_peer.send(Peer::Close).unwrap();
    new_peer.send(Peer::Close).unwrap();
    old_server.join().unwrap();
    new_server.join().unwrap();
}
