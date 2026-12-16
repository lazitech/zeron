use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde_json::Value as Json;
use zeron_proto::{UserInputQuestion, is_async_question};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TextChoice {
    pub message_id: String,
    pub question: String,
    pub options: Vec<String>,
}

/// A question the person answers with an ordinary follow-up message.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FollowupQuestion {
    /// Stable per question: keys the panel's latch and retry state.
    pub request_id: String,
    /// The latest assistant entry; a newer message retires the question.
    pub message_id: String,
    pub questions: Vec<UserInputQuestion>,
}

/// The question the latest assistant reply leaves open, if any. Structured
/// non-blocking questions (Codex `request_user_input_async`) win and are
/// offered at once, even while the turn keeps working (a `/goal` turn may
/// never settle on its own): their answer steers into the running turn. A
/// plain Markdown choice list is the fallback, read only from a settled reply.
pub(crate) fn pending_followup_question<'a>(
    transcript: impl DoubleEndedIterator<Item = &'a Json>,
    run_live: bool,
) -> Option<FollowupQuestion> {
    let mut newest = transcript.rev();
    let latest = newest.next()?;
    if latest["role"] != "assistant" { return None; }
    let message_id = latest["id"].as_str()?.to_owned();
    // Search the latest row too, then previous assistant rows up to the
    // person's last message. Borrow the JSON; long goal replies stay in place.
    let structured = std::iter::once(latest).chain(newest.take_while(|entry| entry["role"] == "assistant"))
        .find_map(|entry| entry["parts"].as_array()?.iter().rev().find_map(|part| {
            if part["kind"] != "input" { return None; }
            let request = part["requestId"].as_str().filter(|id| is_async_question(id))?;
            let questions: Vec<UserInputQuestion> = serde_json::from_value(part["questions"].clone()).ok()?;
            (!questions.is_empty()).then(|| (request.to_owned(), questions))
        }));
    if let Some((request_id, questions)) = structured {
        return Some(FollowupQuestion { request_id, message_id, questions });
    }
    if run_live { return None; }
    let choice = pending_text_choice_entry(latest)?;
    let request_id = format!("text-choice:{}", choice.message_id);
    Some(FollowupQuestion {
        questions: vec![UserInputQuestion {
            id: request_id.clone(), header: "Codex question".into(),
            question: choice.question, options: choice.options,
            multi_select: false, prefill: None, multiline: false, note: None,
        }],
        request_id, message_id: choice.message_id,
    })
}

/// The follow-up message for a set of answers: just the picks for a single
/// question, and each question with its picks when there are several.
pub(crate) fn followup_text(
    questions: &[UserInputQuestion],
    answers: &[zeron_proto::UserInputAnswer],
) -> String {
    let picks = |question: &UserInputQuestion| -> Vec<&str> {
        answers
            .iter()
            .filter(|answer| answer.question_id == question.id)
            .flat_map(|answer| answer.labels.iter())
            .map(|label| label.trim())
            .filter(|label| !label.is_empty())
            .collect()
    };
    if let [question] = questions {
        return picks(question).join("\n");
    }
    questions
        .iter()
        .filter_map(|question| {
            let picked = picks(question);
            (!picked.is_empty()).then(|| format!("{}\n{}", question.question, picked.join("\n")))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Recognize only a completed assistant message ending in an explicit
/// choice question followed by a flat Markdown list.
#[cfg(test)]
fn pending_text_choice(transcript: &[Json]) -> Option<TextChoice> {
    pending_text_choice_entry(transcript.last()?)
}

fn pending_text_choice_entry(entry: &Json) -> Option<TextChoice> {
    if entry["role"] != "assistant" || entry["status"] != "complete" { return None; }
    let parts = entry["parts"].as_array()?;
    if parts.iter().any(|part| part["kind"] == "input")
        || parts.last()?["kind"] != "text" { return None; }
    let start = parts.iter().rposition(|part| part["kind"] != "text").map_or(0, |index| index + 1);
    let text: String = parts[start..].iter().filter_map(|part| part["text"].as_str()).collect();
    let (question, options) = parse_choice(&text)?;
    Some(TextChoice { message_id: entry["id"].as_str()?.to_owned(), question, options })
}

/// How many top-level paragraphs directly above the list may hold the
/// question, e.g. "Which layout? I'll check the server first." or a question
/// followed by a short note paragraph.
const QUESTION_PARAGRAPHS: usize = 2;

fn parse_choice(text: &str) -> Option<(String, Vec<String>)> {
    let events: Vec<_> = Parser::new_ext(text, Options::ENABLE_TASKLISTS).collect();
    // Top-level blocks as inclusive event ranges. Anything enclosed (quotes,
    // code fences, nested lists) stays inside its parent block.
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let mut depth = 0usize;
    let mut block_start = 0;
    for (index, event) in events.iter().enumerate() {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    block_start = index;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    blocks.push((block_start, index));
                }
            }
            _ if depth == 0 => blocks.push((index, index)),
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let (&(list_start, list_end), above) = blocks.split_last()?;
    if !matches!(events[list_start], Event::Start(Tag::List(_))) || list_end + 1 != events.len() {
        return None;
    }
    // Nested lists and task markers are rejected by `append_inline`.
    let list = &events[list_start + 1..list_end];
    let mut options = Vec::new();
    let mut item: Option<String> = None;
    for event in list {
        match event {
            Event::Start(Tag::Item) if item.is_none() => item = Some(String::new()),
            Event::End(TagEnd::Item) => {
                let label = item.take()?.trim().to_owned();
                if label.is_empty() || label.chars().count() > 240 || options.contains(&label) {
                    return None;
                }
                options.push(label);
            }
            Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph) if item.is_some() => {}
            _ => append_inline(item.as_mut()?, event)?,
        }
    }
    if item.is_some() || !(2..=9).contains(&options.len()) {
        return None;
    }
    // Nearest paragraph first; stop at any non-paragraph block.
    let mut paragraphs = Vec::new();
    for &(start, end) in above.iter().rev().take(QUESTION_PARAGRAPHS) {
        if !matches!(events[start], Event::Start(Tag::Paragraph)) {
            break;
        }
        let mut paragraph = String::new();
        if events[start + 1..end]
            .iter()
            .try_for_each(|event| append_inline(&mut paragraph, event))
            .is_none()
        {
            break;
        }
        paragraphs.push(paragraph.trim().to_owned());
    }
    let asked = paragraphs
        .iter()
        .position(|paragraph| sentences(paragraph).any(is_choice_question))?;
    let question = paragraphs[..=asked]
        .iter()
        .rev()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    if question.chars().count() > 500 {
        return None;
    }
    Some((question, options))
}

/// Split prose into sentences, keeping each terminator (and any closing
/// quote or bracket right after it) with its sentence.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let trimmed = rest.trim_start();
        if trimmed.is_empty() {
            return None;
        }
        let mut chars = trimmed.char_indices().peekable();
        let mut end = trimmed.len();
        while let Some((index, c)) = chars.next() {
            let next = chars.peek().map(|&(_, next)| next);
            let terminal = matches!(c, '。' | '！' | '？' | '!' | '?')
                || (c == '.' && next.is_none_or(char::is_whitespace));
            if terminal {
                end = index + c.len_utf8();
                while let Some(&(index, c)) = chars.peek() {
                    if !matches!(c, ')' | '）' | '"' | '”' | '\'' | '’' | '」' | '』') {
                        break;
                    }
                    end = index + c.len_utf8();
                    chars.next();
                }
                break;
            }
        }
        let (sentence, tail) = trimmed.split_at(end);
        rest = tail;
        Some(sentence.trim())
    })
}

fn append_inline(out: &mut String, event: &Event<'_>) -> Option<()> {
    match event {
        Event::Text(text) | Event::Code(text) => out.push_str(text),
        Event::SoftBreak | Event::HardBreak => out.push(' '),
        Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
        | Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link) => {}
        _ => return None,
    }
    Some(())
}

/// Measure words that turn 哪 into "which …" (哪组, 哪个, 哪种, …); this
/// skips 哪里/哪儿 (where), 哪怕 (even if) and 哪些 (which ones, often
/// rhetorical in a summary).
const WHICH_MEASURES: &str = "一个种组套条类项版份边款样位档批件次轮";

fn is_choice_question(question: &str) -> bool {
    let lower = question.to_lowercase();
    let ending = question.trim_end_matches([')', '）', '"', '”', '\'', '’', '」', '』']);
    let is_question = ending.ends_with(['?', '？']);
    let is_prompt = ending.ends_with([':', '：']);
    let chinese_which = question
        .split('哪')
        .skip(1)
        .any(|tail| tail.chars().next().is_some_and(|c| WHICH_MEASURES.contains(c)));
    let chinese_question = is_question
        && (chinese_which
            || [
                "选哪", "还是", "你希望", "您希望", "你想", "您想", "你要", "您要", "你倾向",
                "您倾向", "你更", "您更", "需要我", "要我",
            ]
            .iter()
            .any(|cue| question.contains(cue)));
    let chinese_prompt = (is_question || is_prompt)
        && ["请选择", "请选", "选择一个", "选择一项"]
            .iter()
            .any(|cue| question.starts_with(cue));

    // Splitting words also prevents matching "selected" as "select".
    let words: Vec<_> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let choice_word = |word: &str| matches!(word, "choose" | "select" | "pick");
    let imperative = match words.as_slice() {
        [first, ..] if choice_word(first) => true,
        ["please", second, ..] if choice_word(second) => true,
        _ => false,
    };
    let which = words.iter().position(|word| *word == "which");
    let which_question = is_question
        && which.is_some_and(|i| {
            let tail = &words[i + 1..];
            let Some(&subject) = tail.first() else {
                return false;
            };
            if matches!(
                subject,
                "steps" | "tasks" | "actions" | "changes" | "results" | "files"
            ) {
                return false;
            }
            matches!(subject, "one" | "option" | "choice")
                || tail
                    .iter()
                    .any(|word| matches!(*word, "should" | "prefer" | "choose" | "select" | "pick"))
        });
    let phrase = |phrase: &[&str]| words.windows(phrase.len()).any(|w| w == phrase);
    let english_question = is_question
        && ((words.contains(&"you") && words.iter().any(|word| choice_word(word)))
            || [
                &["would", "you", "like"][..],
                &["do", "you", "want"],
                &["would", "you", "prefer"],
                &["do", "you", "prefer"],
            ]
            .iter()
            .any(|p| phrase(p)));
    chinese_question
        || chinese_prompt
        || which_question
        || english_question
        || ((is_question || is_prompt) && imperative)
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;
    fn message(text: &str) -> Json {
        json!({"id":"message", "role":"assistant", "status":"complete", "parts":[
            {"id":"text", "kind":"text", "text":text}
        ]})
    }

    #[test]
    fn recognizes_screenshot_and_formatted_english_options() {
        let entry = message(
            "我准备按最近完整的批次重评。你说的‘上一轮’是指哪一组？\n\n- 六任务，共 60 回合\n- general_pickup，55 个布局\n- 仅套碗，布局 0",
        );
        let choice = pending_text_choice(&[entry]).unwrap();
        assert_eq!(choice.message_id, "message");
        assert_eq!(
            choice.options,
            [
                "六任务，共 60 回合",
                "general_pickup，55 个布局",
                "仅套碗，布局 0"
            ]
        );
        let choice = pending_text_choice(&[message(
            "Which option should I use?\n\n1. **Fast**\n2. `Thorough`",
        )])
        .unwrap();
        assert_eq!(choice.options, ["Fast", "Thorough"]);
    }

    #[test]
    fn recognizes_question_followed_by_a_plan_sentence() {
        let choice = pending_text_choice(&[message(
            "每类 20 个场景用哪组布局编号？我会先完成服务和资源检查，再按所选范围启动。\n\n\
             - 与 Terra 对齐：0–9、11–20\n- 连续编号：0–19\n- 连续编号：1–20",
        )])
        .unwrap();
        assert_eq!(
            choice.question,
            "每类 20 个场景用哪组布局编号？我会先完成服务和资源检查，再按所选范围启动。"
        );
        assert_eq!(
            choice.options,
            ["与 Terra 对齐：0–9、11–20", "连续编号：0–19", "连续编号：1–20"]
        );
        for text in [
            "Which layout should I use? I'll check the server first.\n\n- A\n- B",
            "用 vLLM 还是 SGLang？\n\n- vLLM\n- SGLang",
            "先跑哪一批（默认第一批）？\n\n- 第一批\n- 第二批",
            "Would you like me to continue?\n\n- Yes\n- No",
            "这次评测用哪组布局？\n\n可选范围如下：\n\n- 0–19\n- 1–20",
        ] {
            assert!(pending_text_choice(&[message(text)]).is_some(), "{text}");
        }
    }

    #[test]
    fn ignores_non_choices_and_unsafe_markdown() {
        for text in [
            "Here are the results:\n\n- First\n- Second",
            "What happened?\n\n- First\n- Second",
            "Which steps are complete?\n\n- Build\n- Test",
            "Which steps should I follow?\n\n- Build\n- Test",
            "The selected files are:\n\n- a\n- b",
            "The choices are selected:\n\n- a\n- b",
            "选择排序的步骤是：\n\n- 比较\n- 交换",
            "Which option?\n\n- [ ] First\n- [x] Second",
            "Which option?\n\n- First\n  - Nested\n- Second",
            "> Which option?\n>\n> - First\n> - Second",
            "```\nWhich option?\n\n- First\n- Second\n```",
            "Which option?\n\n- First\n- Second\n\nMore text.",
            "Which option?\n\n- Same\n- Same",
            "Which option?\n\n- Only one",
            "What happened? I checked the logs.\n\n- First\n- Second",
            "哪些测试失败了？\n\n- a\n- b",
            "代码放在哪里？\n\n- a\n- b",
            "Which option?\n\n```\ncode\n```\n\nNotes:\n\n- First\n- Second",
            "Which option?\n\nFirst note.\n\nSecond note.\n\n- First\n- Second",
        ] {
            assert_eq!(pending_text_choice(&[message(text)]), None, "{text}");
        }
    }

    #[test]
    fn recognizes_explicit_choice_wording() {
        for question in [
            "Which layout should I use?",
            "Which database do you prefer?",
            "Please select an option:",
            "Do you choose the first or second?",
            "请选择一个：",
            "你想选哪个？",
        ] {
            let text = format!("{question}\n\n- One\n- Two");
            assert!(
                pending_text_choice(&[message(&text)]).is_some(),
                "{question}"
            );
        }
    }

    #[test]
    fn option_count_and_adjacent_text_parts() {
        let choices = |count: usize| {
            (0..count)
                .map(|i| format!("- Option {i}\n"))
                .collect::<String>()
        };
        assert!(
            pending_text_choice(&[message(&format!("Which option?\n\n{}", choices(9)))]).is_some()
        );
        assert!(
            pending_text_choice(&[message(&format!("Which option?\n\n{}", choices(10)))]).is_none()
        );
        let mut split = message("Which option?\n\n");
        split["parts"].as_array_mut().unwrap().push(json!({"id":"next", "kind":"text", "text":"- One\n- Two"}));
        assert!(pending_text_choice(&[split]).is_some());
        let mut fenced = message("```\n");
        fenced["parts"].as_array_mut().unwrap().push(json!({"id":"next", "kind":"text", "text":"Which option?\n\n- One\n- Two"}));
        assert!(pending_text_choice(&[fenced]).is_none());
    }

    #[test]
    fn ignores_stale_streaming_and_native_questions() {
        let entry = message("Which option?\n\n- One\n- Two");
        let mut streaming = entry.clone();
        streaming["status"] = json!("streaming");
        assert_eq!(pending_text_choice(&[streaming]), None);
        let mut aborted = entry.clone();
        aborted["status"] = json!("aborted");
        assert_eq!(pending_text_choice(&[aborted]), None);
        let mut user = entry.clone();
        user["role"] = json!("user");
        assert_eq!(pending_text_choice(&[entry.clone(), user]), None);
        let mut native = entry;
        native["parts"].as_array_mut().unwrap().push(json!({"id":"input", "kind":"input", "requestId":"request", "questions":[], "resolved":false}));
        assert_eq!(pending_text_choice(&[native]), None);
    }

    fn async_part(request_id: &str, questions: Vec<UserInputQuestion>) -> Json {
        json!({"id":format!("in-{request_id}"), "kind":"input", "requestId":request_id, "questions":questions, "resolved":true})
    }

    fn async_question(id: &str, question: &str, options: &[&str]) -> UserInputQuestion {
        UserInputQuestion {
            id: id.into(),
            header: "Codex question".into(),
            question: question.into(),
            options: options.iter().map(|o| (*o).into()).collect(),
            multi_select: false,
            prefill: None,
            multiline: false,
            note: None,
        }
    }

    #[test]
    fn structured_async_questions_win_and_survive_a_closing_message() {
        let asked = async_question("q0", "用哪组布局编号？", &["0–19", "1–20"]);
        // Shape of the live Codex 0.166.0 run: the question message, then a
        // closing message that does not repeat the options.
        let mut entry = message("用哪组布局编号？\n- 0–19\n- 1–20\n\n");
        entry["parts"].as_array_mut().unwrap().push(async_part("async:call_1", vec![asked.clone()]));
        entry["parts"].as_array_mut().unwrap().push(json!({"id":"closing", "kind":"text", "text":"\n\n我先等你的选择。"}));
        let followup = pending_followup_question([entry.clone()].iter(), false).unwrap();
        assert_eq!(followup.request_id, "async:call_1");
        assert_eq!(followup.message_id, "message");
        assert_eq!(followup.questions, vec![asked.clone()]);

        // The closing message may land as its own assistant entry.
        let mut question_entry = message("用哪组布局编号？");
        question_entry["id"] = json!("question");
        question_entry["parts"].as_array_mut().unwrap().push(async_part("async:call_1", vec![asked.clone()]));
        let mut closing = message("我先等你的选择。");
        closing["id"] = json!("closing");
        let followup =
            pending_followup_question([question_entry.clone(), closing.clone()].iter(), false).unwrap();
        assert_eq!(followup.request_id, "async:call_1");
        assert_eq!(followup.message_id, "closing");

        // Codex keeps working after asking (a `/goal` turn may never settle):
        // the question is offered while the reply still streams, including
        // when tool calls follow it.
        let mut streaming = entry.clone();
        streaming["status"] = json!("streaming");
        streaming["parts"].as_array_mut().unwrap().push(json!({"id":"thinking", "kind":"reasoning", "text":"Updating endpoint coverage"}));
        let followup = pending_followup_question([streaming].iter(), true).unwrap();
        assert_eq!(followup.request_id, "async:call_1");

        // Answered (a user message follows) or a native part: no follow-up
        // question.
        let mut user = message("0–19");
        user["role"] = json!("user");
        assert_eq!(pending_followup_question([entry.clone(), user].iter(), false), None);
        let mut native = message("Pick one");
        native["parts"].as_array_mut().unwrap().push(async_part("request-1", vec![asked]));
        assert_eq!(pending_followup_question([native].iter(), false), None);
    }

    #[test]
    fn text_choice_remains_the_fallback() {
        let text = "Which option should I use?\n\n- Fast\n- Thorough";
        let followup = pending_followup_question([message(text)].iter(), false).unwrap();
        assert_eq!(followup.request_id, "text-choice:message");
        assert_eq!(followup.questions[0].options, ["Fast", "Thorough"]);
        assert_eq!(followup.questions[0].id, followup.request_id);
        // A text list is only guessed from a settled reply.
        assert_eq!(pending_followup_question([message(text)].iter(), true), None);
    }

    #[test]
    fn followup_text_names_questions_only_when_several() {
        use zeron_proto::UserInputAnswer;
        let one = [async_question("a", "Layout?", &["0–19"])];
        let answer = |id: &str, labels: &[&str]| UserInputAnswer {
            question_id: id.into(),
            labels: labels.iter().map(|l| (*l).into()).collect(),
        };
        assert_eq!(followup_text(&one, &[answer("a", &[" 0–19 "])]), "0–19");
        let two = [
            async_question("a", "Layout?", &["0–19"]),
            async_question("b", "Server?", &["23"]),
        ];
        assert_eq!(
            followup_text(&two, &[answer("a", &["0–19"]), answer("b", &["23", "  "])]),
            "Layout?\n0–19\n\nServer?\n23"
        );
        assert_eq!(followup_text(&two, &[answer("b", &["23"])]), "Server?\n23");
    }

    #[test]
    fn ignores_question_followed_by_non_text_parts() {
        let entry = message("Which option?\n\n- One\n- Two");
        for part in [
            json!({"id":"thinking", "kind":"reasoning", "text":"Continuing"}),
            json!({"id":"error", "kind":"error", "message":"Failed"}),
        ] {
            let mut continued = entry.clone();
            continued["parts"].as_array_mut().unwrap().push(part);
            assert_eq!(pending_text_choice(&[continued]), None);
        }
    }
}
