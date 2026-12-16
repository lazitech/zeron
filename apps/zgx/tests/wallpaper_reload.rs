//! Reload the real script host: keyed results survive, promise callbacks do not.
use std::path::PathBuf;
use zgx_script::{ScriptHost, Value, testing::TestApp};

fn mount(fixture: &str) -> TestApp {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("ui")
        .join(fixture);
    let app = TestApp::new(move |runtime| ScriptHost::new(runtime, path));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(10);
    assert_eq!(app.error(), None);
    app
}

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

fn command(app: &TestApp, name: &str) {
    assert!(app.host.run_command(name));
    app.frames(5);
    assert_eq!(app.error(), None);
}

fn reload(app: &mut TestApp) {
    app.host.reload().expect("reload the actual script host");
    app.frames(10);
    assert_eq!(app.error(), None);
}

#[test]
fn interrupted_gallery_scan_restarts_on_reload_and_fills_the_gallery() {
    let mut app = mount("wallpaper_library_fixture.luau");
    app.host
        .set_state("library_fixture_scan_mode", Value::from("pending"))
        .unwrap();
    app.click("role:button \"Refresh\"");
    app.frames(5);
    assert_eq!(state(&app, "wallpaper_library_status"), "loading");
    let scans = state(&app, "library_fixture_calls")
        .as_array()
        .unwrap()
        .len();
    // The next VM can answer, but the current request still has no result.
    app.host
        .set_state("library_fixture_scan_mode", Value::from("ok"))
        .unwrap();
    reload(&mut app);
    assert_eq!(
        state(&app, "library_fixture_calls")
            .as_array()
            .unwrap()
            .len(),
        scans + 1
    );
    assert_eq!(state(&app, "wallpaper_library_status"), "ready");
    assert!(app.tree().contains("button \"Choose First moon\""));
    assert!(app.tree().contains("button \"Choose Second moon\""));

    // A completed gallery remains cached across a further reload.
    let scans = state(&app, "library_fixture_calls");
    reload(&mut app);
    assert_eq!(state(&app, "library_fixture_calls"), scans);
}

#[test]
fn interrupted_render_restarts_on_reload_and_only_shows_the_bounded_result() {
    let mut app = mount("wallpaper_render_fixture.luau");
    assert_eq!(state(&app, "render_fixture_requests"), 1);
    assert_eq!(state(&app, "render_fixture_drawn"), serde_json::json!([]));
    reload(&mut app);
    assert_eq!(state(&app, "render_fixture_requests"), 2);
    assert_eq!(state(&app, "render_fixture_drawn"), serde_json::json!([]));
    command(&app, "render.ready");
    assert_eq!(
        state(&app, "render_fixture_drawn"),
        serde_json::json!([
            {"path": "/cache/4096.png", "w": 4096, "h": 2304}
        ])
    );
}

#[test]
fn interrupted_legacy_migration_restarts_on_reload_and_applies() {
    let mut app = mount("wallpaper_migration_fixture.luau");
    assert_eq!(state(&app, "legacy_fixture_requests"), 1);
    assert_eq!(state(&app, "wallpaper_library_migrated"), false);
    reload(&mut app);
    assert_eq!(state(&app, "legacy_fixture_requests"), 2);
    assert_eq!(state(&app, "wallpaper_library_migrated"), false);
    command(&app, "legacy.deliver");
    assert_eq!(state(&app, "wallpaper_library_migrated"), true);
    assert_eq!(
        state(&app, "shell_wallpaper_image")["path"],
        "/managed/legacy.png"
    );
}

#[test]
fn interrupted_import_keeps_the_previous_image_and_allows_another_choice_after_reload() {
    let mut app = mount("wallpaper_library_fixture.luau");
    app.click("role:button \"Choose First moon\"");
    app.frames(5);
    let previous = state(&app, "shell_wallpaper_image");
    app.host
        .set_state("library_fixture_keep_mode", Value::from("pending"))
        .unwrap();
    app.click("role:button \"Choose Second moon\"");
    app.frames(5);
    reload(&mut app);
    assert_eq!(state(&app, "shell_wallpaper_image"), previous);
    // The old callback was discarded; it cannot change the selection.
    command(&app, "library_fixture.finish_keep");
    assert_eq!(state(&app, "shell_wallpaper_image"), previous);
    app.host
        .set_state("library_fixture_keep_mode", Value::from("ok"))
        .unwrap();
    app.click("role:button \"Choose Second moon\"");
    app.frames(5);
    assert_eq!(
        state(&app, "shell_wallpaper_image")["source"],
        "/test/two.png"
    );
    assert_eq!(app.error(), None);
}
