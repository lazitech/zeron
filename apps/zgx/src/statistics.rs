//! Machine-local usage snapshots for the statistics page.

use serde_json::json;
use zgx_script::{ScriptHost, Value};

use crate::{engine, plugins::json_value};

pub fn install(host: &ScriptHost) {
    // Both actions obtain a fresh engine snapshot. The engine performs its
    // index scan on a blocking worker; its RPC connection handles I/O away
    // from the UI thread.
    for action in ["stats.load", "stats.refresh"] {
        host.async_action(action, |_| async { load().await });
    }
}

async fn load() -> Result<Value, String> {
    let snapshot = engine::get().call("UsageStatistics", json!({})).await?;
    Ok(json_value(&snapshot))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zgx::scene::{Color, NodeKind};
    use zgx_script::testing::TestApp;

    fn fill(app: &mut TestApp, selector: &str) -> Color {
        let id = app.target(selector).unwrap();
        match app.ui.scene.borrow().kind(id) {
            NodeKind::Panel { quad, .. } | NodeKind::Quad(quad) => quad.fill,
            other => panic!("{selector} has no fill: {other:?}"),
        }
    }

    #[test]
    fn snapshot_preserves_missing_dated_tokens_and_coverage() {
        let snapshot = json!({
            "heatmap": [
                { "day": "2026-01-01", "tokens": null, "prompts": 3 },
                { "day": "2026-01-02", "tokens": 1500, "prompts": 2 }
            ],
            "coverage": { "partial": true, "tokenParseFailures": 1 }
        });
        let value = json_value(&snapshot);
        let roundtrip: serde_json::Value = serde_json::from_str(&value.to_json()).unwrap();
        assert_eq!(roundtrip, snapshot);
    }

    #[test]
    fn heatmap_paints_quartiles_and_restyles_a_retained_day_on_refresh() {
        // Headless scene inspection: no GPU, engine connection, or user data.
        let path =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/statistics_fixture.luau");
        let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, path));
        app.ui.scene.borrow_mut().resize(1400., 1000.);
        app.frames(40);
        app.click("#shell-statistics");
        app.frames(40);
        assert_eq!(app.error(), None);
        let shades: Vec<_> = (5..=10)
            .map(|day| fill(&mut app, &format!("#stats-day-2026-01-{day:02}")))
            .collect();
        assert_eq!(shades[0], shades[1]);
        assert!(shades[5].3 < shades[0].3);
        assert!(shades[0].3 < shades[2].3);
        assert!(shades[2].3 < shades[3].3);
        assert!(shades[3].3 < shades[4].3);

        let id = app.target("#stats-day-2026-01-05").unwrap();
        assert!(app.host.run_command("fixture.statistics.update_day"));
        app.frames(10);
        assert_eq!(app.target("#stats-day-2026-01-05").unwrap(), id);
        assert_eq!(fill(&mut app, "#stats-day-2026-01-05"), shades[4]);
        assert_eq!(fill(&mut app, "#stats-day-2026-01-10"), shades[5]);
    }
}
