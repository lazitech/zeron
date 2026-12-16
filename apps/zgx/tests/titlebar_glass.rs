use std::path::PathBuf;
use zgx_script::{ScriptHost, Value, testing::TestApp};

#[test]
fn full_window_glass_replaces_the_actions_island_with_either_sidebar_state() {
    let mut app = TestApp::new(|runtime| {
        ScriptHost::new(
            runtime,
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/titlebar_glass_fixture.luau"),
        )
    });
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(30);
    assert_eq!(app.error(), None);

    for collapsed in [false, true] {
        app.host
            .set_state("titlebar_fixture_collapsed", Value::Bool(collapsed))
            .unwrap();
        for full_glass in [true, false, true] {
            app.host
                .set_state("titlebar_fixture_full_glass", Value::Bool(full_glass))
                .unwrap();
            app.frames(30);
            assert_eq!(app.error(), None);
            let island = app.find("#titlebar-actions-island").unwrap();
            let scene = app.ui.scene.borrow();
            // Hidden islands paint no fill. Blur must also be zero: opacity alone
            // does not prevent a backdrop from sampling the full-window surface.
            assert_eq!(scene.layout_visible(island), !full_glass);
            assert_eq!(
                scene.effects(island).opacity,
                if full_glass { 0. } else { 1. }
            );
            if full_glass {
                assert_eq!(scene.effects(island).blur_radius, 0.);
                assert!(!scene.layer_items(None).iter().any(|item| item.id == island));
            } else {
                assert!(scene.effects(island).blur_radius > 0.);
                let fill = match scene.kind(island) {
                    zgx::scene::NodeKind::Panel { quad, .. } | zgx::scene::NodeKind::Quad(quad) => {
                        quad.fill
                    }
                    _ => panic!("the island must paint its fill"),
                };
                assert!(fill.3 > 0);
                assert!(scene.layer_items(None).iter().any(|item| item.id == island));
            }
        }
    }
}
