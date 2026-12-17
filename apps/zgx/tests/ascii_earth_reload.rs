//! Real VM reload: a pending promise must never leave the globe stuck loading.
use std::path::PathBuf;
use zgx_script::{ScriptHost, Value, testing::TestApp};

fn state(app: &TestApp, key: &str) -> serde_json::Value {
    let value = app
        .host
        .states()
        .into_iter()
        .find(|(name, _)| name == key || name.ends_with(&format!("::{key}")))
        .unwrap_or_else(|| panic!("missing state {key}"))
        .1;
    serde_json::from_str(&value.to_json()).unwrap()
}

#[test]
fn a_reload_during_a_pending_frame_restarts_the_globe() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/ascii_earth_fixture.luau");
    let app = TestApp::new(move |runtime| ScriptHost::new(runtime, &path));
    app.ui.scene.borrow_mut().resize(1000., 800.);
    app.frames(5);
    assert_eq!(app.error(), None);
    app.host
        .set_state("motion_reduce", Value::Bool(true))
        .unwrap();
    app.host
        .set_state("earth_fixture_mode", Value::from("pending"))
        .unwrap();
    assert!(app.host.run_command("earth.on"));
    app.frames(30);
    assert_eq!(
        state(&app, "earth_fixture_requests")
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Let the new VM's request complete while abandoning the old callback.
    app.host
        .set_state("earth_fixture_mode", Value::from("ready"))
        .unwrap();
    app.host.reload().unwrap();
    app.frames(10);
    assert_eq!(app.error(), None);
    assert_eq!(
        state(&app, "earth_fixture_requests")
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        state(&app, "ascii_earth_source")["retrievedAt"],
        "2026-11-02T20:28:14Z"
    );
    assert_eq!(state(&app, "shell_ascii_earth"), true);
}
