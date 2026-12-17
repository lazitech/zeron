use std::path::PathBuf;
use zgx::input::{InputEvent, PointerButton};
use zgx_script::{testing::TestApp, ScriptHost, Value};

fn app(fixture: &str) -> TestApp {
    let ui = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
    let name = fixture.to_owned();
    let app = TestApp::new(move |runtime| ScriptHost::new(runtime, ui.join(name)));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(40);
    app
}

fn state(app: &TestApp, key: &str) -> Value {
    app.host.states().into_iter().find(|(k, _)| k == key || k.ends_with(&format!("::{key}")))
        .unwrap_or_else(|| panic!("missing state {key}")).1
}

fn click_side(app: &mut TestApp, id: &str, n: u16) {
    let b = app.bounds(id);
    let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);
    let button = PointerButton::Other(n);
    app.ui.dispatch(InputEvent::PointerDown { x, y, button });
    app.ui.dispatch(InputEvent::PointerUp { x, y, button });
    app.frames(5);
}

#[test]
fn side_buttons_over_sidebar_and_page_walk_shell_history() {
    let mut app = app("shell_fixture.luau");
    app.click("#shell-sidebar >> role:button \"Fix the build\"");
    app.frames(15);
    let first = state(&app, "shell_route_path");
    app.click("#shell-sidebar >> role:button \"Write the docs\"");
    app.frames(15);
    let second = state(&app, "shell_route_path");
    assert_ne!(format!("{first:?}"), format!("{second:?}"));
    click_side(&mut app, "shell-sidebar", 4);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{first:?}"));
    click_side(&mut app, "shell-page", 5);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{second:?}"));
    app.click("#titlebar >> role:button \"Panel\"");
    app.frames(30);
    app.click("#panel-open-files");
    app.frames(30);
    click_side(&mut app, "role:treeitem \"README.md\"", 4);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{first:?}"));
    click_side(&mut app, "shell-sidebar", 5);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{second:?}"));
    click_side(&mut app, "#panel-strip >> role:tab", 4);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{first:?}"));
    click_side(&mut app, "shell-sidebar", 5);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{second:?}"));
    assert!(app.host.run_command("shell.settings"));
    app.frames(20);
    let settings = state(&app, "shell_route_path");
    assert_ne!(format!("{settings:?}"), format!("{second:?}"));
    click_side(&mut app, "shell-settings", 4);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{second:?}"));
    click_side(&mut app, "shell-sidebar", 5);
    assert_eq!(format!("{:?}", state(&app, "shell_route_path")), format!("{settings:?}"));
    assert!(app.error().is_none(), "{:?}", app.error());
}

#[test]
fn side_buttons_over_browser_walk_only_browser_history() {
    let mut app = app("panel_fixture.luau");
    app.click("#panel-open-browser");
    app.frames(30);
    app.type_text("role:combobox \"Address\"", "example.com");
    app.keys("Enter");
    app.frames(10);
    click_side(&mut app, "stub-web", 4);
    click_side(&mut app, "stub-web", 5);
    assert!(format!("{:?}", state(&app, "test_web_calls")).contains("back,forward"));
    assert_eq!(format!("{:?}", state(&app, "test_aux_at_root")), format!("{:?}", Value::from(0.0)));
    assert!(app.error().is_none(), "{:?}", app.error());
}
