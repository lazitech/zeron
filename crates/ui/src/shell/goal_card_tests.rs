//! A Goal follows the selected chat without changing panel visibility.
use super::*;
use gpui::{AppContext, TestAppContext};
use zeron_proto::GoalSnapshot;

fn goal(status: &str, tokens_used: u64) -> GoalSnapshot {
    GoalSnapshot {
        objective: "Ship the requested feature".into(),
        status: status.into(),
        tokens_used,
        token_budget: Some(100_000),
        time_used_seconds: tokens_used / 10,
    }
}

fn update_goal(shell: &mut Shell, goal_snapshot: Option<GoalSnapshot>, cx: &mut Context<Shell>) {
    shell.state.update(cx, |state, cx| {
        state.receive_transcript_update(
            zeron_doc::TranscriptUpdate {
                frame: zeron_doc::TranscriptFrame::reset::<zeron_doc::SessionMessageEntry>(&[]),
                context_usage: None,
                session_usage: None,
                goal_snapshot,
                replay_baseline: None,
            },
            cx,
        ).unwrap();
    });
}

#[gpui::test]
fn goal_card_follows_chat_without_opening_or_reopening_panels(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| {
        settings::init(settings::UiSettings::default(), dir.path(), cx);
        crate::history::init(Default::default(), Default::default(), Default::default(), Default::default(), cx);
        gpui_base::init(cx);
        cx.set_global(Theme::default());
        crate::app_menus::init(cx);
    });
    let window = cx.add_window(|_, cx| {
        let state = cx.new(|_| AppState::new());
        Shell::new(
            state,
            EngineBootConfig {
                data_dir: dir.path().into(),
                ipc_port: 0,
                edge_url: String::new(),
                edge_token: None,
                org_id: None,
                workos_client_id: None,
                default_harness: zeron_proto::HarnessId::Mock,
            },
            cx,
        )
    });
    window.update(cx, |shell, _, cx| {
        shell.state.update(cx, |state, cx| state.select_chat(Some("a".into()), cx));
        shell.active_chat = "a".into();
        // Dismiss through the same toggle used by the user, whether the
        // current window uses the docked card or an overlay.
        shell.settings.session_info_hidden = false;
        shell.session_info_overlay = true;
        shell.session_info_shown = true;
        shell.note_session_info_press();
        shell.toggle_session_info(cx);
        shell.session_info_frame(true, cx);
        let hidden = shell.settings.session_info_hidden;
        let overlay = shell.session_info_overlay;
        assert!(!shell.session_info_visible(cx));
        shell.set_surfaces_open(false, cx);
        let tabs = shell.right_tabs.clone();
        let theme = Theme::of(cx).clone();

        assert!(shell.render_goal_card(true, 240.0, &theme, cx).is_none());
        update_goal(shell, Some(goal("active", 10)), cx);
        assert!(shell.render_goal_card(true, 240.0, &theme, cx).is_some());
        assert!(!shell.right_pane_open(cx));
        assert_eq!(shell.right_tabs, tabs);
        assert_eq!(shell.settings.session_info_hidden, hidden);
        assert_eq!(shell.session_info_overlay, overlay);
        assert!(!shell.session_info_visible(cx));
        assert!(!shell.session_info_shown);

        // A native usage update must not undo a manual dismissal.
        update_goal(shell, Some(goal("paused", 200)), cx);
        assert!(shell.render_goal_card(false, 180.0, &theme, cx).is_some());
        assert!(!shell.right_pane_open(cx));
        assert_eq!(shell.right_tabs, tabs);
        assert_eq!(shell.settings.session_info_hidden, hidden);
        assert_eq!(shell.session_info_overlay, overlay);
        assert!(!shell.session_info_visible(cx));

        // Real chat selection clears A's snapshot until B receives its own.
        shell.state.update(cx, |state, cx| state.select_chat(Some("b".into()), cx));
        shell.active_chat = "b".into();
        assert!(shell.render_goal_card(true, 240.0, &theme, cx).is_none());
        update_goal(shell, Some(goal("active", 20)), cx);
        assert!(shell.render_goal_card(true, 240.0, &theme, cx).is_some());
        update_goal(shell, None, cx);
        assert!(shell.render_goal_card(true, 240.0, &theme, cx).is_none());
        assert!(!shell.right_pane_open(cx));
        assert_eq!(shell.right_tabs, tabs);
        assert_eq!(shell.settings.session_info_hidden, hidden);
        assert_eq!(shell.session_info_overlay, overlay);
    }).unwrap();
}
