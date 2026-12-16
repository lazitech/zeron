# Small personal behaviours in zgx

This ports migration items F8–F10, F15 and F16 to the default zgx template.
The reference is `personal-gpui-ui-final`, compared with upstream `b0e62255`.

- Transcript Markdown explicitly opens web links in the browser panel and
  files in the session's file panel, including absolute and `file://` paths.
  Ctrl+click opens through the system. Inline code containing a recognized
  URL or file path uses the same handlers. Docked lane file tabs stay in the
  parent panel while reading from the lane's own chat, device and checkout;
  their tab matching and workspace caches retain that source context.
  Absolute preview and copied paths remain absolute, while relative paths
  resolve against the source checkout. System file opens reject remote devices.
  Previews retain the
  open-links preference. Transcript context menus omit the default-location
  choice and keep Open inside Zeron.
- The shell already owns routed page history and handles side buttons at
  its root. File-tree rows and panel tabs now forward these buttons to that
  history; browser content consumes them for its own back/forward actions.
- Lunar Graphite is supplied by the existing theme catalog. Host tests check
  both schemes and their actual rendered tokens; a UI test selects the
  family in Themes and both Appearance quick picks. The palette mapper now
  uses the catalog's terminal background instead of substituting the card.
  Terminal text, cursor and ANSI contrast use that background, even when its
  light/dark scheme differs from the surrounding UI. Cursor text and selected
  text contrast against their cursor and selection fills. The catalog's
  adjustment report follows the same rules.
- Linux window icon lookup has a bundled nearest-neighbour 64px copy of
  `dist/zeron.png` in a temporary icon-theme directory. The app uses desktop
  identity `zeron`, matching `dist/zeron.desktop` and Linux packaging's icon.
  No user icon files are overwritten.
- Unmanaged builds suppress their own update availability, including before
  the local device ID arrives. Remote-device and agent updates remain visible.
  About identifies source builds as manually updated. Appshots uses
  “Preferred shortcut” / “首选快捷键” on Linux Wayland, including settings
  search; other window systems use “Global shortcut” / “全局快捷键”.

## Platform limits

The current palette interchange carries a terminal background and ANSI array,
but no separate terminal foreground, cursor, or selection colours. zgx derives
those from the UI palette and may adjust ANSI colours for contrast. Selection
and cursor colours are therefore approximations of the old app.

On X11, an existing user 64px icon with the same app ID has the framework's
normal precedence over the temporary icon theme. On Wayland, the compositor
uses the installed desktop entry's icon; the application has no window-icon
setter on that protocol.

The mouse regression tests use the framework's browser stub. Linux's pinned
WebKitGTK backend sends side-button events through the scene; macOS and
Windows native browser overlays bypass Luau pointer handling. Native browser
side-button behaviour on those platforms needs desktop verification.

## Regression checks

`tests/transcript_links.rs` covers click and Ctrl+click with both preference
values for web, file, `file://`, and inline-code links.
`tests/lane_transcript_links.rs` checks side-chat file clicks and retains the
lane's own device and working directory for reads and system opens, including
when the parent already has a file with the same relative name open.
`tests/mouse_history.rs`
covers sidebar, routed pages, file rows, panel tabs, settings and browser
isolation. Host unit tests cover the icon pixels, theme catalog/rendering,
absolute system file paths and update availability. Luau tests cover context
menus, preview preferences, theme selectors, source-build wording and the
Wayland shortcut title/search, plus absolute and relative image previews and
Copy Path. Palette tests cover opposite UI and terminal colour schemes.

Run all five launcher gates from the worktree root: `zgx-gate.sh root`,
`root-serial`, `zgx`, `zgx-serial` and `luau`.

Review-fix validation on 2026-12-16: all five launcher gate commands exited
successfully. The zgx gate passed 1,010 tests (32 ignored, four baseline tests
filtered). The Luau gate ran 1,621 tests: 1,615 passed, with only the six
failures in the launcher's known-baseline list. Focused image, lane-target and
opposite-scheme terminal contrast regressions passed. The earlier transcript
link test changes remain intact.

The root gates inspect committed HEAD rather than the working tree, so they
skipped the uncommitted catalog change; `zgx-serial` has no configured tests.
The root packages were therefore tested directly: doc (260), proto (160), RPC
(39) and theme (35) tests all passed. The expanded engine suite passed 1,515
with ten ignored and one filtered, but had three failures:

- `commands::tests::it_runs_where_it_is_asked_and_says_where_it_ended`
- `device_stats::tests::collecting_on_this_machine_never_fails_and_is_fast`
- `spaces::tests::only_changed_git_inputs_run_git`

All three reproduced serially with the catalog replaced temporarily by its
committed HEAD contents; the modified catalog was restored with matching
hashes. The device statistics assertion is affected by sandbox bind mounts;
the precise shell-output and Git-probe triggers remain unconfirmed. No engine
implementation or tests were changed to accommodate them.

`git diff --check` was clean. Branch and HEAD were unchanged, and nothing was
staged or committed. Native browser interaction and compositor icon appearance
were not visually checked.
