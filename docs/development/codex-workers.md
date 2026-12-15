# Codex workers lane

When a Claude Code chat dispatches Codex workers with `codex-flow-lite`, as the
gongtou workflow does, the right sidebar's lanes card gets a **Codex workers**
section after Side chats and Subagents. It follows the Subagents lane's style.

- **Heading.** A tally of the non-empty groups, for example
  `2 running · 1 passed · 1 to check`.
- **Rows.** Each row has a status mark, the Codex mark, the card ID, and
  either the elapsed time (while working) or the phase.
  - Running cards (Working, Reviewing, Starting) come first.
  - Then cards that need attention: needs changes, tests failed, tests
    unverified, partial, blocked, error, interrupted.
  - Passed and no-change cards fold away under `N passed`. Opening the fold
    shows eight cards; Show more adds ten at a time. Folds and paging reset
    when the open chat changes.
- **Tooltip.** Phase, role, effort, attempt and time; current activity or
  summary; test and review results or the error; the branch.
- **Click.** Clicking a recorded card opens its worker transcript in a right
  pane tab that behaves like a subagent tab. The transcript shows each
  attempt's card, the worker's commands, edits and messages, and the
  review's findings and test results. It follows a running worker live.

Dispatches are recognized only from shell commands in the open chat's
transcript. A command counts when it runs `codex-flow-lite` or `codex-flow`
with `task` or `resume`. Recognition also covers:

- background runs;
- `bash -lc` wrappers;
- the `env`, `command`, `exec`, `nohup`, `time`, `timeout`, `setsid` and
  `nice` prefixes;
- `-C` or `--repo`;
- a preceding `cd`.

Status, review and ship commands never create rows.

## Data flow

| Step | Where |
|---|---|
| Wire contract: dispatches, phases, card summaries, transcript frames | `crates/proto/src/codex_flow.rs` |
| Command parser (quoting, heredocs, wrappers; never expands or runs anything) | `crates/proto/src/codex_flow_command.rs` |
| zgx dispatch extraction and lane grouping | `apps/zgx/src/codex_flow_rows.rs` |
| zgx shared cards watch, incremental rows and worker transcript routing | `apps/zgx/src/codex_flow.rs`, `apps/zgx/src/codex_flow_chat.rs` |
| zgx lanes section and worker tab | `apps/zgx/ui/ds/codex_workers.luau`, `apps/zgx/ui/screens/chat/lanes.luau`, `apps/zgx/ui/screens/chat/lane_tab.luau` |
| Resolution, records, lock and activity, transcript conversion | `crates/engine/src/codex_flow.rs`, `crates/engine/src/codex_flow/transcript.rs` |
| Streams | `WatchCodexFlowCards`, `WatchCodexFlowTranscript` in `crates/engine/src/rpc.rs` |

1. The UI parses each Bash tool part of the selected chat. A dispatch is keyed
   `<tool part id>#<n>` and stamped with the entry's `created_at`.
2. The UI subscribes to `WatchCodexFlowCards` on the chat's host device. Remote
   chats send `targetDeviceId`; both methods are relay-forwardable streams.
3. The host resolves each dispatch against the chat's cwd: the `cd` workdir,
   then `-C`/`--repo`, with `$drafts`, `~` and `$HOME` expansion. That gives
   a project key (the first 20 hex characters of the sha256 of the canonical
   Git common dir) and a card ID (the card's frontmatter `id:`, or its file
   stem; a resume names the ID). Any other variable in the card path leaves
   the dispatch unresolved as `Unknown card path variable`, because the
   frontmatter ID cannot be read.
4. The host reads `record.json`, the current attempt's events tail, and the
   review report. It finds the state root as codex-flow-lite does:
   `CODEX_FLOW_STATE_HOME`, then `$XDG_STATE_HOME/codex-flow-lite`, then
   `~/.local/state/codex-flow-lite`. It polls every second while anything is
   active or newly dispatched, and every 3 s otherwise, and emits only on
   change.
5. Clicking a row opens `WatchCodexFlowTranscript`, which shows the latest
   20 attempts. The synthetic doc ID is
   `codex-flow:<device>:<project key>:<card id>`; the device keeps two hosts
   with the same checkout path apart.

## Phases

| Record | Phase |
|---|---|
| `new` or `running`, lock held (or not yet 10 s old) | Working |
| `done` without `card_review`: card tests, then Sol | Reviewing |
| `card_review.status` `passed` / `no_changes` | Passed / No changes |
| `needs_changes`, `tests_failed`, `tests_unverified` | Needs changes / Tests failed / Tests unverified |
| `partial`, `blocked`, `error`, or a review `error` | Partial / Blocked / Error |
| Working or Reviewing, lock free, record more than 10 s old | Interrupted |
| Dispatched with no record yet, within 2 minutes of first sight | Starting |

A `task` dispatch whose record was created more than 5 s before the dispatch
reads as `Card ID already in use`. That is a stale record from an earlier
batch, not this run.

## Invariants to keep through upstream merges

- The host only reads codex-flow-lite state, with bounded reads and path
  containment. It never creates, writes or locks its files. Lock state comes
  from `/proc/locks` on Linux; other platforms never report Interrupted.
- `codex-flow:` doc IDs never reach the engine's doc or blob APIs. The guards
  are in zgx's `View::subscribe`, `View::open_frozen`, and
  `tool_details.rs`'s tool-output/blob actions. Synthetic tabs use only
  `WatchCodexFlowTranscript`, including when opened as a frozen subagent.
- Both streams use drop-cancelled, checked subscriptions. An older host
  answers with an unknown-method error, and the section then shows
  `Status unavailable on this device`.
- Card IDs are unique only within one project key. An unresolved dispatch
  carries its `projectKey` once resolution got that far, and its row merges
  into a card row only when both the project key and the ID match. Rows for
  dispatches the snapshot does not cover yet merge only within the same
  invocation repo and workdir.
- The Side chats and Subagents lanes, including their folds and paging, stay
  unchanged.

## Tests and visual check

```sh
source /home/lazic/miniconda3/etc/profile.d/conda.sh
conda activate zeron-dev
cargo test --locked -p zeron-proto -p zeron-engine --lib codex_flow
cd apps/zgx
cargo test --locked --bin zeron-zgx codex_flow
LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en ~/.local/share/zgx-cli/bin/zgx test ui worker
```

The GPUI behavior reference remains at tag `personal-gpui-ui-final` in
`crates/ui/src/shell/session_lanes.rs`, its `codex_flow.rs` module, and
`Shell::add_codex_flow_surface` in `crates/ui/src/shell.rs`.

There is no screenshot fixture for this section. The zgx gallery's Session
lanes example includes fixture workers; Luau tests cover their groups, fold,
tooltips, tab opening, updates in place and unavailable hosts. For a live
check, use a staging chat that already dispatched `codex-flow-lite task` and
look at its lanes card; inspecting it does not dispatch another worker.
