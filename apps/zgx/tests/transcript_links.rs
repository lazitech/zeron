use std::path::PathBuf;
use zgx::input::{InputEvent, Modifiers, PointerButton};
use zgx_script::{ScriptHost, Value, testing::TestApp};

fn state(app: &TestApp, key: &str) -> String {
    app.host.states().into_iter().find(|(name, _)| name == key).unwrap().1.to_string()
}

fn click(app: &mut TestApp, target: &str, control: bool) {
    let b = app.bounds(target);
    let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);
    let modifiers = Modifiers { control, ..Default::default() };
    let button = PointerButton::Primary;
    app.ui.input.forget_clicks();
    app.ui.dispatch_with_modifiers(InputEvent::PointerMove { x, y }, modifiers);
    app.ui.dispatch_with_modifiers(InputEvent::PointerDown { x, y, button }, modifiers);
    app.ui.dispatch_with_modifiers(InputEvent::PointerUp { x, y, button }, modifiers);
    app.frames(5);
}

#[test]
fn transcript_clicks_stay_inside_and_ctrl_clicks_use_the_system() {
    let ui = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/chat_fixture.luau");
    let mut app = TestApp::with_desktop(|runtime| ScriptHost::new(runtime, ui));
    app.ui.scene.borrow_mut().resize(1100., 1000.);
    app.host.run_command("go_s2");
    app.frames(30);
    app.host.run_command("set_links");
    app.host.run_command("link_turn");
    app.frames(30);
    for preference in ["external", "zeron"] {
        app.host.set_state("test_open_links", Value::from(preference)).unwrap();
        for (label, target) in [
            ("the docs", "https://example.com/a.rs"),
            ("https://github.com/zeronsh/example/pull/1", "https://github.com/zeronsh/example/pull/1"),
            ("https://example.com/code", "https://example.com/code"),
            ("the site", "https://example.com/"),
        ] {
            let selector = format!("role:link \"{label}\"");
            let count = app.desktop.as_ref().unwrap().opened().len();
            click(&mut app, &selector, false);
            assert_eq!(app.desktop.as_ref().unwrap().opened().len(), count);
            assert!(state(&app, "calls").contains(&format!("panel:{target}")));
            click(&mut app, &selector, true);
            assert_eq!(app.desktop.as_ref().unwrap().opened().len(), count + 1);
            assert_eq!(app.desktop.as_ref().unwrap().opened().last().unwrap(), target);
        }
        for (label, path) in [
            ("the parser", "src/parse.rs"),
            ("the host", "src/main.rs"),
            ("this one", "/etc/hosts.conf"),
            ("report", "/tmp/report draft.md"),
            ("inline.rs", "src/inline.rs"),
            ("chat.rs", "src/chat.rs"),
        ] {
            let selector = format!("role:link ~\"{label}\"");
            click(&mut app, &selector, false);
            assert!(state(&app, "calls").contains(&format!("open_file:s2:{path}")), "{label}");
            click(&mut app, &selector, true);
            assert!(state(&app, "calls").contains(&format!("external_file:s2:{path}")), "{label}");
        }
    }
    assert_eq!(app.error(), None);
}
