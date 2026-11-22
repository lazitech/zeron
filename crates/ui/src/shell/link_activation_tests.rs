use super::*;
use crate::markdown::render::{LinkAction, LinkActivation, LinkOutcome, LinkTarget};
use gpui::TestAppContext;

#[cfg(unix)]
#[gpui::test]
fn external_file_links_reveal_only_local_files_from_active_sessions(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    let outside = dir.path().join("outside file.md");
    cx.update(|cx| {
        crate::history::init(
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            cx,
        );
        gpui_base::init(cx);
        cx.set_global(Theme::default());
        crate::app_menus::init(cx);
        settings::init(settings::UiSettings::default(), dir.path(), cx);
    });
    let window = cx.add_window(|_, cx| {
        let state = cx.new(|_| AppState::new());
        Shell::new(
            state,
            EngineBootConfig {
                data_dir: dir.path().into(),
                ipc_port: 0,
                edge_url: "http://127.0.0.1:1".into(),
                edge_token: None,
                org_id: None,
                workos_client_id: None,
                default_harness: zeron_proto::HarnessId::Mock,
            },
            cx,
        )
    });
    window
        .update(cx, |shell, window, cx| {
            let mut chat = super::tests::chat_with_path(Some(&root.to_string_lossy()), None);
            chat.id = "owner".into();
            chat.device_id = "local".into();
            shell.active_chat = "owner".into();
            shell.state.update(cx, |state, _| {
                state.local_device_id = Some("local".into());
                state.apply_chats(vec![chat.clone()]);
                state.selected_chat = Some("owner".into());
            });
            let mut activation = LinkActivation {
                target: LinkTarget::new("file", "Some%20Folder/file.txt#L12C3"),
                action: LinkAction::External,
                source_session: Some("owner".into()),
            };
            assert_eq!(
                shell.activate_session_link(&activation, window, cx),
                LinkOutcome::Reveal(root.join("Some Folder/file.txt"))
            );
            let outside_target = format!("{}:9", outside.display());
            activation.target = LinkTarget::new("outside", &outside_target);
            assert_eq!(
                shell.activate_session_link(&activation, window, cx),
                LinkOutcome::Reveal(outside.clone())
            );
            assert_eq!(shell.file_surface_seq, 0);
            assert!(!shell.right_pane_open(cx));

            activation.source_session = Some("stale".into());
            assert_eq!(
                shell.activate_session_link(&activation, window, cx),
                LinkOutcome::Rejected
            );
            activation.source_session = Some("owner".into());
            chat.device_id = "remote".into();
            shell
                .state
                .update(cx, |state, _| state.apply_chats(vec![chat]));
            assert_eq!(
                shell.activate_session_link(&activation, window, cx),
                LinkOutcome::Rejected,
                "an outside path from a remote chat is not a local file"
            );
            activation.target = LinkTarget::new("file", "Some%20Folder/file.txt#L12C3");
            assert_eq!(
                shell.activate_session_link(&activation, window, cx),
                LinkOutcome::Rejected,
                "a remote checkout cannot be revealed on this device"
            );
            assert_eq!(shell.file_surface_seq, 0);
            assert!(!shell.right_pane_open(cx));
        })
        .unwrap();
}
