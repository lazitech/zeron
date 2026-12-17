//! Personal: the old (GPUI) app's look comes across once, as
//! `carried_settings` brings its sidebar: the theme for each scheme, the
//! scheme itself, the code font, the sizes, and the user's chosen interface
//! font. Nothing already
//! set here is touched, so a choice made in this app always stays.
use std::path::Path;

use serde_json::{Value as Json, json};

const LOOK: &str = "ds%2Flook.luau%3A%3A";
const PREFS: &str = "screens%2Fsettings%2Fprefs.luau%3A%3A";
const ONBOARDING: &str = "screens%2Fonboarding%2Fstate.luau%3A%3A";

/// The old app's interface sizes were pixels around a 16 default; this
/// app's are around 13. Rounding down kept the user's 18 at the 14 they chose
/// here (15 read too large).
fn text_size(old: f64) -> Option<i64> {
    old.is_finite().then(|| ((old * 13. / 16.).floor() as i64).clamp(12, 16))
}

/// The interface font the user picked for this app after comparing (Source
/// Han Sans, as Ubuntu ships it). The old app's Sarasa Gothic suited code
/// more than menus, so it is not carried.
const INTERFACE_FONT: &str = "Noto Sans CJK SC";

fn family(value: &Json) -> Option<&str> {
    value.as_str()?.strip_prefix("installed:").map(str::trim).filter(|f| !f.is_empty())
}

fn carried(settings: &Json) -> Vec<(String, Json)> {
    let mut out = Vec::new();
    if family(&settings["uiFontFamily"]).is_some() {
        out.push((format!("{LOOK}interface_font.json"), json!(INTERFACE_FONT)));
    }
    if let Some(font) = family(&settings["codeFontFamily"]) {
        out.push((format!("{LOOK}code_font.json"), json!(font)));
    }
    if let Some(size) = settings["uiFontSize"].as_f64().and_then(text_size) {
        out.push((format!("{LOOK}text_size.json"), json!(size)));
    }
    if let Some(size) = settings["codeFontSize"].as_f64().filter(|s| s.is_finite()) {
        out.push((format!("{PREFS}settings_code_font_size.json"), json!((size.round() as i64).clamp(11, 16))));
    }
    if let Some(scheme @ ("light" | "dark" | "system")) = settings["appearance"].as_str() {
        out.push((format!("{ONBOARDING}appearance.json"), json!(scheme)));
    }
    out
}

fn carry_into(data_dir: &Path, state: &Path, settings: &Json) {
    let wanted = carried(settings);
    if !wanted.is_empty() && std::fs::create_dir_all(state).is_ok() {
        for (name, value) in wanted {
            let file = state.join(name);
            if !file.exists() {
                let _ = std::fs::write(file, value.to_string());
            }
        }
    }
    // The theme for each scheme lives beside the engine's data, as this app
    // keeps it; only a missing choice is filled in.
    let selection = &settings["themeSelection"];
    if !data_dir.join(zeron_theme::catalog::CHOICE_FILE).exists() && selection.is_object() {
        let mut asked = serde_json::Map::new();
        for scheme in ["light", "dark"] {
            if let Some(id) = selection[scheme].as_str().filter(|id| !id.is_empty()) {
                asked.insert(scheme.into(), json!(id));
            }
        }
        if !asked.is_empty() {
            let _ = zeron_theme::catalog::choose(data_dir, &Json::Object(asked));
        }
    }
}

pub fn carry(data_dir: Option<&Path>, state: Option<&Path>) {
    let (Some(data_dir), Some(state)) = (data_dir, state) else { return };
    let Some(settings) = std::fs::read(data_dir.join("ui-settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Json>(&bytes).ok())
    else {
        return;
    };
    carry_into(data_dir, state, &settings);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old() -> Json {
        json!({
            "themeSelection": {"light": "lunar-graphite-light", "dark": "lunar-graphite-dark"},
            "appearance": "dark",
            "uiFontFamily": "installed:Sarasa Gothic SC", "uiFontSize": 18,
            "codeFontFamily": "installed:JetBrainsMono Nerd Font", "codeFontSize": 14.0,
        })
    }

    fn read(state: &Path, name: &str) -> Json {
        serde_json::from_slice(&std::fs::read(state.join(name)).unwrap()).unwrap()
    }

    #[test]
    fn the_old_look_comes_across_once() {
        let data = tempfile::tempdir().unwrap();
        let state = data.path().join("state");
        carry_into(data.path(), &state, &old());
        assert_eq!(read(&state, &format!("{LOOK}interface_font.json")), json!(INTERFACE_FONT));
        assert_eq!(read(&state, &format!("{LOOK}code_font.json")), json!("JetBrainsMono Nerd Font"));
        assert_eq!(read(&state, &format!("{LOOK}text_size.json")), json!(14));
        assert_eq!(read(&state, &format!("{PREFS}settings_code_font_size.json")), json!(14));
        assert_eq!(read(&state, &format!("{ONBOARDING}appearance.json")), json!("dark"));
        let choice = zeron_theme::catalog::chosen(data.path());
        assert_eq!(choice.dark.as_deref(), Some("lunar-graphite-dark"));
        assert_eq!(choice.light.as_deref(), Some("lunar-graphite-light"));
    }

    #[test]
    fn what_is_set_here_stays() {
        let data = tempfile::tempdir().unwrap();
        let state = data.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let mine = state.join(format!("{LOOK}text_size.json"));
        std::fs::write(&mine, "13").unwrap();
        zeron_theme::catalog::choose(data.path(), &json!({"dark": "zeron-dark"})).unwrap();
        carry_into(data.path(), &state, &old());
        assert_eq!(read(&state, &format!("{LOOK}text_size.json")), json!(13));
        assert_eq!(zeron_theme::catalog::chosen(data.path()).dark.as_deref(), Some("zeron-dark"));
    }

    #[test]
    fn only_installed_families_and_known_schemes_are_taken() {
        let data = tempfile::tempdir().unwrap();
        let state = data.path().join("state");
        carry_into(
            data.path(),
            &state,
            &json!({"uiFontFamily": "bundled", "appearance": "sepia", "uiFontSize": 40}),
        );
        assert!(!state.join(format!("{LOOK}interface_font.json")).exists());
        assert!(!state.join(format!("{ONBOARDING}appearance.json")).exists());
        assert_eq!(read(&state, &format!("{LOOK}text_size.json")), json!(16));
    }
}
