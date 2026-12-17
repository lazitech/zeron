//! A real script reload drops promise callbacks while host actions keep running.
use super::sessions::Owner;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};
use zgx_script::{ScriptHost, Value, testing::TestApp};

fn number(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Num(n)) => *n as u64,
        _ => 0,
    }
}

#[test]
fn real_reload_recovers_a_pending_pdf_and_closes_its_late_result() {
    let closed = Arc::new(Mutex::new(Vec::<String>::new()));
    let owner = Owner::new({
        let closed = closed.clone();
        move |ids| closed.lock().unwrap().extend(ids)
    });
    let (finish, receiver) = zgx::task::latest::<()>();
    let receiver = Rc::new(RefCell::new(Some(receiver)));
    let opens = Rc::new(Cell::new(0));
    let finished_old = Rc::new(Cell::new(false));
    let mut app = TestApp::new({
        let owner = owner.clone();
        let opens = opens.clone();
        let finished_old = finished_old.clone();
        move |runtime| {
            let path =
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/pdf_host_reload_fixture.luau");
            let host = ScriptHost::new(runtime, path);
            host.function("files.pdf_release_all", {
                let owner = owner.clone();
                move |_| Value::Num(owner.reset() as f64)
            });
            host.function("files.pdf_release", {
                let owner = owner.clone();
                move |arg| {
                    let view = arg.field("view").map(crate::auth::text).unwrap_or_default();
                    owner.release(number(arg.field("generation")), &view);
                    Value::Nil
                }
            });
            host.action("files.pdf_close", {
                let owner = owner.clone();
                move |arg| owner.close_id(&crate::auth::text(&arg))
            });
            host.async_action("files.read", |_| async {
                Ok(Value::record([
                    ("checkout", Value::from("checkout")),
                    ("encoding", Value::from("binary")),
                ]))
            });
            host.async_action("files.pdf_open", {
                let owner = owner.clone();
                move |arg| {
                    let guard = owner.begin(
                        number(arg.field("generation")),
                        arg.field("view").map(crate::auth::text).unwrap_or_default(),
                    );
                    let n = opens.get() + 1;
                    opens.set(n);
                    let waiting = if n == 1 {
                        receiver.borrow_mut().take()
                    } else {
                        None
                    };
                    let finished_old = finished_old.clone();
                    async move {
                        let guard = guard?;
                        let token = guard.token();
                        if let Some(mut waiting) = waiting {
                            waiting.recv().await;
                        }
                        let id = if n == 1 { "old" } else { "new" };
                        let adopted = token.adopt(id.to_owned());
                        if n == 1 {
                            finished_old.set(true);
                        }
                        if !adopted {
                            return Err("The PDF was closed.".into());
                        }
                        guard.commit();
                        Ok(Value::record([
                            ("id", Value::from(id)),
                            (
                                "pages",
                                Value::List(vec![Value::Num(0.0), Value::Num(1.0)].into()),
                            ),
                        ]))
                    }
                }
            });
            host
        }
    });
    assert!(app.wait_until(|app| opens.get() == 1 && app.text("pdf-state") == "loading:"));
    app.host.reload().expect("reload the actual script host");
    assert!(app.wait_until(|app| opens.get() == 2 && app.text("pdf-state") == "ready:new"));
    assert!(finish.send(()));
    assert!(
        app.wait_until(|_| finished_old.get()),
        "old host action must finish after reload"
    );
    assert!(closed.lock().unwrap().iter().any(|id| id == "old"));
    assert_eq!(app.text("pdf-state"), "ready:new");
    assert!(!closed.lock().unwrap().iter().any(|id| id == "new"));
}
