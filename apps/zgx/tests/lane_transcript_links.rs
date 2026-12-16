use std::path::PathBuf;
use zgx::input::{InputEvent, Modifiers, PointerButton};
use zgx_script::{ScriptHost, testing::TestApp};

fn click(app: &mut TestApp, label: &str, control: bool) {
    let b = app.bounds(&format!(".side-chat-tab >> role:link \"{label}\""));
    let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);
    let modifiers = Modifiers { control, ..Default::default() };
    let button = PointerButton::Primary;
    app.ui.input.forget_clicks();
    app.ui.dispatch_with_modifiers(InputEvent::PointerMove { x, y }, modifiers);
    app.ui.dispatch_with_modifiers(InputEvent::PointerDown { x, y, button }, modifiers);
    app.ui.dispatch_with_modifiers(InputEvent::PointerUp { x, y, button }, modifiers);
    app.frames(5);
}

fn calls(app: &TestApp) -> String {
    app.host.states().into_iter().find(|(name, _)| name == "calls").unwrap().1.to_string()
}

#[test]
fn lane_file_links_use_the_lane_device_for_system_open() {
    let ui = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/lanes_fixture.luau");
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui));
    app.ui.scene.borrow_mut().resize(1200., 900.);
    app.frames(30);
    app.click("#session-lanes >> role:button \"Open side chat Looking at the tests\"");
    app.frames(30);
    assert!(app.host.run_command("side_file_links"));
    app.frames(20);
    for (label, path) in [
        ("relative", "src/lane.rs"),
        ("outside", "/tmp/lane-report.md"),
        ("src/inline.rs", "src/inline.rs"),
    ] {
        click(&mut app, label, false);
        assert!(calls(&app).contains(&format!("lane_file:chat-1:{path}")), "plain click: {label}");
        click(&mut app, label, true);
        assert!(calls(&app).contains(&format!("lane_external:side-a:d:/proj/.zeron/worktrees/feature:{path}")), "Ctrl+click: {label}");
    }
    assert_eq!(app.error(), None);
}
