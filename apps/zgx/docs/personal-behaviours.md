# Small personal behaviours in zgx

This ports migration items F8–F10, F15 and F16 to the default zgx template.
The reference is `personal-gpui-ui-final`, compared with upstream `b0e62255`.

- Transcript Markdown explicitly opens web links in the browser panel and
  files in the session's file panel, including absolute and `file://` paths.
  Ctrl+click opens through the system. Inline code containing a recognized
  URL or file path uses the same handlers. File opens retain the session's
  device, and system file opens reject remote devices. Previews retain the
  open-links preference. Transcript context menus omit the default-location
  choice and keep Open inside Zeron.
- The shell already owns routed page history and handles side buttons at
  its root. File-tree rows and panel tabs now forward these buttons to that
  history; browser content consumes them for its own back/forward actions.
- Lunar Graphite is supplied by the existing theme catalog. Host tests check
  both schemes and their actual rendered tokens; a UI test selects the
  family in Themes and both Appearance quick picks. The palette mapper now
  uses the catalog's terminal background instead of substituting the card.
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
lane's own device and working directory for system opens. `tests/mouse_history.rs`
covers sidebar, routed pages, file rows, panel tabs, settings and browser
isolation. Host unit tests cover the icon pixels, theme catalog/rendering,
absolute system file paths and update availability. Luau tests cover context
menus, preview preferences, theme selectors, source-build wording and the
Wayland shortcut title/search.

Run all five launcher gates from the worktree root: `zgx-gate.sh root`,
`root-serial`, `zgx`, `zgx-serial` and `luau`.

Validation on 2026-12-16: all five gate commands exited successfully. The root
gates skipped tests because this card changes no root-workspace files;
`zgx-serial` has no configured tests. The zgx gate passed 1,008 tests (32
ignored, four baseline tests filtered), and the additional lane-link integration
test passed separately. The final Luau gate ran 1,619 tests: 1,613 passed, with
only the six failures in the launcher's known-baseline list. Its initial extra
hover-test failure was corrected by hovering the newly clickable inline file
link in the same reply; the focused hover test and final full gate passed.
`git diff --check` was clean. Native browser interaction and compositor icon
appearance were not visually checked.
