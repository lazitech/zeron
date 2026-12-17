# Codex choice questions

Codex can ask in three ways:

1. **Blocking** `item/tool/requestUserInput` (Plan mode by default). This uses
   Zeron's question wizard and `RespondInput`.
2. **Non-blocking** `request_user_input_async`. Codex 0.166.0 offers it in
   Default mode when `default_mode_request_user_input` is enabled
   (`codex features enable default_mode_request_user_input`; under
   development upstream). The tool returns `{"accepted":true}` at once and the
   turn continues; the person answers with their next message. App-server
   reports the question as an `agentMessage` item with `delivery: "async"`
   and `questions: [{title, options?}]`.
3. **Plain text**: the reply ends with a question and a Markdown list.

For (2), the Codex harness emits `AgentEvent::QuestionsAsked`. It folds into
an input part that is already `resolved` and whose request id starts with
`async:` (`zeron_proto::ASYNC_QUESTION_PREFIX`), so pending-input gates,
end-of-run sweeps and `RespondInput` never treat it as waiting. The desktop
and mobile transcripts skip its chip because the message text already shows
the question. The composer opens the question wizard from these structured
questions as soon as they arrive, while Codex keeps working: a `/goal` turn
may continue for a long time (or never settle on its own) after asking, so
waiting for the turn to end would hide the panel. It stays open across a
closing message, tool calls and goal continuations until the person sends
any message or closes it. Answers go out as an ordinary message: just the
picks for one question, or each question followed by its picks when there
are several. During a running turn that message steers into it (Codex
`turn/steer`), exactly like a message typed mid-turn.
Plain-text detection (3) is the fallback when no structured question exists,
and only after the turn settles.

`ui::text_choice` recognizes the second form conservatively. The latest entry
must be a completed assistant message ending in a flat list of 2–9 short,
distinct options. One of the (at most two) top-level paragraphs directly above
the list must contain an explicit choice question. The question may be followed
by a plan sentence or a short note, as in
"每类 20 个场景用哪组布局编号？我会先完成服务和资源检查，再按所选范围启动。".
Chinese cues include 哪 + a measure word (哪组/哪个/哪种…), 选哪, 还是, and
second-person asks such as 你希望/需要我. English cues include "which … should",
"choose/select/pick", "would you like" and "do you want". Quoted examples, code
fences, task lists, nested lists, explanatory lists, 哪些/哪里 questions and
prose after the list are excluded. This fallback is offered only for Codex after its turn has
settled. Existing native input requests take precedence.

The composer reuses its question wizard, with an explicit **Send answer**
button after a selection (number keys and custom text also work). The answer
travels through the ordinary `Run` delivery path as a user follow-up, using
the chat's provider configuration and native-session resume behavior. It
does not manufacture a `RespondInput` request. The original draft, attachments,
Appshots and review comments stay staged. Closing this inferred question
sends nothing; failed delivery restores the answer when its question is still
current. Newer messages retire old inferred questions.

Native structured questions retain their existing response protocol,
multi-select, paging and automatic advancement. The fallback intentionally
misses unusual wording instead of turning every assistant list into a form.

The zgx implementation lives in `apps/zgx/src/text_choice.rs` (the retained
recogniser and its tests), `src/codex_questions.rs` (transcript adapter), and
`ui/screens/chat/choice_questions.luau` (panel lifetime and follow-up delivery).
The host publishes `session.choice` separately from native `session.ask`, keeps
async metadata when transcript rows are folded, and validates `question_request`
against the current question before sending a `Run`. A current async answer can
bypass the running-turn queue; stale answers are rejected.

The default zgx panel has a separate custom-answer editor. The ordinary draft,
inline atoms and staged cargo remain in their original composer states. Native
questions continue using their existing editor and response protocol. Follow-up
questions use the shared panel's **Send answer** control; dismissing one only
retires its local question identity.

For zgx verification, run the host gate and the `Codex choices` UI tests from
`apps/zgx` (with the development environment and English locale described in its
README):

```sh
cargo test --locked --bin zeron-zgx text_choice
cargo test --locked --bin zeron-zgx codex_questions
cargo test --locked --bin zeron-zgx choice_input_tests
~/.local/share/zgx-cli/bin/zgx test ui "Codex choices"
```

The retained GPUI implementation's verification and fixture reference follows:

Verification:

```sh
cargo test --locked -p zeron-ui --lib text_choice
cargo test --locked -p zeron-ui --lib async_question
cargo test --locked -p zeron-ui --lib wizard_
cargo test --locked -p zeron-ui --lib pending_input_detection
cargo run --locked -p zeron-ui --features appshots-fixture \
  --example text-choice-fixture -- /tmp/zeron-text-choice
```

The fixture uses a temporary engine and a local mock registered as Codex; it
does not invoke a real provider or touch personal sessions. It captures the
production Shell and checks the submitted follow-up against the command
ledger.

On Linux, build the example first, then use the driver that creates its own
Xvfb display and captures Mesa's actual Vulkan swapchain frames:

```sh
cargo build --locked -p zeron-ui --features appshots-fixture --example text-choice-fixture
python3 scripts/check-text-choice-ui.py dark --output-dir /tmp/zeron-text-choice-dark
python3 scripts/check-text-choice-ui.py light --output-dir /tmp/zeron-text-choice-light
python3 scripts/check-text-choice-ui.py compact --output-dir /tmp/zeron-text-choice-compact
```

The driver verifies a clean exit, nonblank panel/selection/submission images,
an applied `Run` command, delivery to the mock Codex, and no `RespondInput`.
