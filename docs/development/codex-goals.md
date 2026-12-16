# Codex goals

Zeron exposes Codex's native persistent goals through the composer:

| Command | Behavior |
| --- | --- |
| `/goal <objective>` | Set or replace the goal and start working. |
| `/goal` | Refresh the Goal card with the objective, status, token usage, optional token budget, and elapsed time. |
| `/goal pause` | Pause automatic continuation. The current turn may finish. |
| `/goal resume` | Resume the existing goal. |
| `/goal clear` | Remove the goal. The current turn may finish. |

The Stop button pauses an active goal before interrupting the current turn.
Goal commands are sent immediately during a run, so a pause does not wait in
the message queue. Ordinary queued prompts keep their existing order.

## Goal card

The selected chat's native goal appears as a separate **Goal** card in the
right-side session information rail, between the device/actions and side
chats/subagents cards. The card follows the session information rail's own
visibility setting; receiving or updating a goal does not open the rail.
Clearing a goal removes its card. The card shows the objective, native status,
**Tokens used**, **Time used**, and an optional token budget. Long objectives
are constrained within the card so the other session information remains
accessible.

**Pause**, **Resume**, and **Refresh** use the same native commands as the
composer, while preserving the current draft, attachments, skills, and review
comments. Successful commands leave a short confirmation in the chat; the
objective and usage counters live in the card. Errors remain visible in chat.

The card uses structured `GoalSnapshot` events from Codex RPC responses and
`thread/goal/updated` / `thread/goal/cleared` notifications. Its counters are
Codex's cumulative goal accounting, independent of the current turn's elapsed
time and session-wide token totals. The native elapsed value updates when
Codex reports it; the UI does not extrapolate a clock while a goal is paused.
The latest snapshot is stored in session metadata and travels with transcript
watch frames, so reopening the chat restores it. Changing provider, starting
a fresh native session, or clearing the goal removes obsolete snapshots.

For isolated desktop checks (temporary engine, no real Codex calls):

```sh
cargo build --locked -p zeron-ui --features appshots-fixture --example goal-panel-fixture
python3 scripts/check-goal-panel-ui.py dark
python3 scripts/check-goal-panel-ui.py light
python3 scripts/check-goal-panel-ui.py compact
```

Goals use the installed Codex CLI and its persisted thread state. The native
integration is validated against `codex-cli 0.166.0`, with goals enabled
(`codex features enable goals`). Older CLIs and disabled goals report a visible
error. No user goal is inferred from an ordinary prompt by Zeron.

Objectives may contain up to 4,000 Unicode characters. To edit a goal, send
`/goal <new objective>`; Zeron does not open the TUI's external `/goal edit`
editor. Replacing the objective follows Codex's accounting rules and can reset
goal usage. Budget-looking text such as `--tokens 10000` is part of the
objective, matching the native command syntax. Goal commands cannot include
attachments or selected skills; send those in a separate prompt.

Screenshots: [dark](../screenshots/codex-goals/dark.png),
[light](../screenshots/codex-goals/light.png), and
[compact](../screenshots/codex-goals/compact.png).

## Protocol and lifecycle

The harness calls `thread/goal/get`, `thread/goal/set`, and
`thread/goal/clear`. Mutations include `origin: "user"`. Before setting or
resuming a goal, `thread/settings/update` applies the current model, reasoning,
service tier, access policy, sandbox, and collaboration mode. Codex owns goal
continuation and stopping conditions; Zeron does not manufacture follow-up
model prompts.

Goal RPCs do not return a turn or promise a `turn/completed` notification.
An idle control request produces its own visible result and completion. A
control issued during a turn acknowledges its exact user message and reports
the result in a separate assistant entry, preserving the active turn and its
unfinished tool calls. This exact acknowledgment
keeps a pause from consuming an older queued prompt's delivery record.

An active goal holds the warm runtime against the idle reaper between turns.
`thread/goal/updated` and `thread/goal/cleared` release that hold when the goal
is paused, limited, blocked, completed, or removed. Autonomous `turn/started`
events open a new assistant segment without acknowledging a queued user
message. Native goal state remains available when the thread is reopened;
use `/goal` to inspect it and `/goal resume` to continue.

See the [official App Server protocol](https://developers.openai.com/codex/app-server).

## zgx interface

The default zgx template shows the Goal card in the session information panel,
after the device/actions cards and before the side chats/subagents card. The
host's `goal_snapshot.rs` reads `goalSnapshot` on transcript watch frames,
including frames without transcript changes, and retains it with the chat's
open/let-go state. Luau uses the normal `chat.send` path for goal controls;
the host bypasses `QueueMessage` for Codex goal commands during a turn.

The isolated Luau fixtures exercise the real composer and panel with no native
Codex process or API calls. From `apps/zgx`, use the English test locale:

```sh
LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en zgx test ui "goal"
cargo test --locked --bin zeron-zgx goal_snapshot
cargo test --locked --bin zeron-zgx goal_only_frames
```

`scripts/check-goal-panel-ui.py` remains the legacy GPUI screenshot checker.
The zgx regression tests cover card visibility, in-place updates, long
objectives, native counters, draft/context preservation, command routing, and
refusal messages; they do not replace a platform screenshot comparison.
