//! Extract codex-flow dispatches from shell tool commands without expanding them.

use crate::codex_flow::{CodexFlowAction, CodexFlowInvocation};
use std::path::Path;

#[derive(Debug)]
enum Token {
    Word(String),
    Redirect { heredoc: bool, strip_tabs: bool },
    Separator,
    Newline,
}

/// Find task and resume commands in a shell command line.
pub fn parse_invocations(command: &str) -> Vec<CodexFlowInvocation> {
    parse_script(command, 0, None)
}

fn parse_script(
    command: &str,
    depth: usize,
    mut workdir: Option<String>,
) -> Vec<CodexFlowInvocation> {
    let mut result = Vec::new();
    let mut words = Vec::new();
    let mut redirect = None;
    let mut heredocs: Vec<(String, bool)> = Vec::new();
    let chars: Vec<char> = command.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let Some(token) = next_token(&chars, &mut i) else {
            // A malformed word invalidates its entire simple command.
            return result;
        };
        match token {
            Token::Word(word) => {
                if let Some((heredoc, strip_tabs)) = redirect.take() {
                    if heredoc {
                        heredocs.push((word, strip_tabs));
                    }
                } else {
                    words.push(word);
                }
            }
            Token::Redirect {
                heredoc,
                strip_tabs,
            } => redirect = Some((heredoc, strip_tabs)),
            Token::Separator | Token::Newline => {
                if redirect.is_none() {
                    process_command(&words, depth, &mut workdir, &mut result);
                }
                words.clear();
                redirect = None;
                if matches!(token, Token::Newline) {
                    for (delimiter, strip_tabs) in heredocs.drain(..) {
                        let mut found = false;
                        while i < chars.len() {
                            let start = i;
                            while i < chars.len() && chars[i] != '\n' {
                                i += 1;
                            }
                            let line: String = chars[start..i].iter().collect();
                            if i < chars.len() {
                                i += 1;
                            }
                            let line = if strip_tabs {
                                line.trim_start_matches('\t')
                            } else {
                                &line
                            };
                            if line == delimiter {
                                found = true;
                                break;
                            }
                        }
                        if !found {
                            return result;
                        }
                    }
                }
            }
        }
    }
    if redirect.is_none() {
        process_command(&words, depth, &mut workdir, &mut result);
    }
    result
}

// Parse a shell word, preserving substitutions as opaque text.
fn next_token(chars: &[char], i: &mut usize) -> Option<Token> {
    while *i < chars.len() {
        if matches!(chars[*i], ' ' | '\t' | '\r') {
            *i += 1;
        } else if chars[*i] == '\\' && chars.get(*i + 1) == Some(&'\n') {
            *i += 2;
        } else {
            break;
        }
    }
    if *i == chars.len() {
        return Some(Token::Separator);
    }
    if chars[*i] == '#' {
        while *i < chars.len() && chars[*i] != '\n' {
            *i += 1;
        }
        return next_token(chars, i);
    }
    let c = chars[*i];
    if c == '\n' {
        *i += 1;
        return Some(Token::Newline);
    }
    if matches!(c, ';' | '|' | '&' | '(' | ')') && !(c == '&' && chars.get(*i + 1) == Some(&'>')) {
        *i += 1;
        if matches!(c, '|' | '&') && chars.get(*i) == Some(&c) {
            *i += 1;
        }
        return Some(Token::Separator);
    }
    // A numeric descriptor is part of a redirection only when adjacent.
    let start = *i;
    while *i < chars.len() && chars[*i].is_ascii_digit() {
        *i += 1;
    }
    if *i < chars.len() && matches!(chars[*i], '<' | '>')
        || (*i == start && c == '&' && chars.get(*i + 1) == Some(&'>'))
    {
        if chars[*i] == '&' {
            *i += 1;
        }
        let op = chars[*i];
        *i += 1;
        let mut count = 1;
        while *i < chars.len() && chars[*i] == op {
            count += 1;
            *i += 1;
        }
        let heredoc = op == '<' && count == 2;
        let strip_tabs = heredoc && chars.get(*i) == Some(&'-');
        if strip_tabs {
            *i += 1;
        }
        if chars.get(*i) == Some(&'&') {
            *i += 1;
        }
        return Some(Token::Redirect {
            heredoc,
            strip_tabs,
        });
    }
    *i = start;
    let mut word = String::new();
    let mut started = false;
    while *i < chars.len() {
        let c = chars[*i];
        if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>') {
            break;
        }
        started = true;
        match c {
            '\'' => {
                *i += 1;
                while *i < chars.len() && chars[*i] != '\'' {
                    word.push(chars[*i]);
                    *i += 1;
                }
                if *i == chars.len() {
                    return None;
                }
                *i += 1;
            }
            '"' => {
                *i += 1;
                while *i < chars.len() && chars[*i] != '"' {
                    if chars[*i] == '\\' {
                        *i += 1;
                        let next = *chars.get(*i)?;
                        if next == '\n' {
                            *i += 1;
                            continue;
                        }
                        if !matches!(next, '"' | '\\' | '$' | '`') {
                            word.push('\\');
                        }
                        word.push(next);
                        *i += 1;
                    } else if chars[*i] == '$' && chars.get(*i + 1) == Some(&'(') {
                        copy_substitution(chars, i, &mut word, false)?;
                    } else if chars[*i] == '`' {
                        copy_substitution(chars, i, &mut word, true)?;
                    } else {
                        word.push(chars[*i]);
                        *i += 1;
                    }
                }
                if *i == chars.len() {
                    return None;
                }
                *i += 1;
            }
            '\\' => {
                *i += 1;
                let next = *chars.get(*i)?;
                if next != '\n' {
                    word.push(next);
                }
                *i += 1;
            }
            '$' if chars.get(*i + 1) == Some(&'(') => {
                copy_substitution(chars, i, &mut word, false)?
            }
            '`' => copy_substitution(chars, i, &mut word, true)?,
            _ => {
                word.push(c);
                *i += 1;
            }
        }
    }
    if started {
        Some(Token::Word(word))
    } else {
        None
    }
}

fn copy_substitution(
    chars: &[char],
    i: &mut usize,
    out: &mut String,
    backtick: bool,
) -> Option<()> {
    if backtick {
        out.push('`');
        *i += 1;
        while *i < chars.len() {
            let c = chars[*i];
            out.push(c);
            *i += 1;
            if c == '\\' {
                out.push(*chars.get(*i)?);
                *i += 1;
            } else if c == '`' {
                return Some(());
            }
        }
    } else {
        out.push_str("$(");
        *i += 2;
        let mut nesting = 1;
        let mut quote = None;
        while *i < chars.len() {
            let c = chars[*i];
            out.push(c);
            *i += 1;
            if c == '\\' {
                out.push(*chars.get(*i)?);
                *i += 1;
                continue;
            }
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
                continue;
            }
            if matches!(c, '\'' | '"' | '`') {
                quote = Some(c);
            } else if c == '(' {
                nesting += 1;
            } else if c == ')' {
                nesting -= 1;
                if nesting == 0 {
                    return Some(());
                }
            }
        }
    }
    None
}

fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn process_command(
    words: &[String],
    depth: usize,
    workdir: &mut Option<String>,
    result: &mut Vec<CodexFlowInvocation>,
) {
    let mut index = 0;
    while words.get(index).is_some_and(|w| is_assignment(w)) {
        index += 1;
    }
    loop {
        let Some(program) = words.get(index).map(|w| w.as_str()) else {
            return;
        };
        match program {
            // Shell compound-command punctuation and branch headers can
            // occupy the command position before the actual simple command.
            "!" | "{" | "if" | "then" | "elif" | "else" | "while" | "until" | "do" => {
                index += 1;
            }
            // A case/for header is syntax, and its words are never a command
            // invocation even when they happen to contain codex-flow text.
            "case" | "for" => return,
            "env" => {
                index += 1;
                while words.get(index).is_some_and(|w| is_assignment(w)) {
                    index += 1;
                }
            }
            "command" | "exec" | "nohup" | "time" => index += 1,
            "setsid" => {
                index += 1;
                while words.get(index).is_some_and(|arg| arg.starts_with('-')) {
                    index += 1;
                }
            }
            "nice" => {
                index += 1;
                while let Some(arg) = words.get(index).map(String::as_str) {
                    if arg == "-n" {
                        index += 2;
                    } else if (arg.starts_with("-n") && arg.len() > 2)
                        || (arg.len() > 1
                            && arg.starts_with('-')
                            && arg[1..].chars().all(|ch| ch.is_ascii_digit()))
                        || arg.starts_with("--adjustment=")
                    {
                        index += 1;
                    } else if arg == "--adjustment" {
                        index += 2;
                    } else {
                        break;
                    }
                }
            }
            "timeout" => {
                index += 1;
                while let Some(arg) = words.get(index).map(String::as_str) {
                    match arg {
                        "-s" | "-k" | "--signal" | "--kill-after" => index += 2,
                        value
                            if value.starts_with("--signal=")
                                || value.starts_with("--kill-after=")
                                || value == "--preserve-status"
                                || value == "--foreground"
                                || value == "-v" =>
                        {
                            index += 1
                        }
                        _ => break,
                    }
                }
                // timeout's duration is the first remaining positional.
                index += 1;
            }
            _ => break,
        }
    }
    let Some(program) = words.get(index) else {
        return;
    };
    let basename = program.rsplit('/').next().unwrap_or(program);
    let args = &words[index + 1..];
    if basename == "cd" {
        *workdir = args
            .first()
            .filter(|dir| !dir.contains(['$', '`', '*', '?', '[', ']']))
            .map(|dir| {
                if Path::new(dir).is_absolute() {
                    dir.clone()
                } else if let Some(previous) = workdir.as_ref() {
                    format!("{previous}/{dir}")
                } else {
                    dir.clone()
                }
            });
        return;
    }
    if matches!(basename, "bash" | "sh" | "zsh") && depth < 2 {
        if let Some(script) = args
            .iter()
            .position(|arg| arg == "-c" || arg == "-lc")
            .and_then(|n| args.get(n + 1))
        {
            result.extend(parse_script(script, depth + 1, workdir.clone()));
        }
        return;
    }
    if !matches!(basename, "codex-flow-lite" | "codex-flow") {
        return;
    }
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        return;
    }
    let mut n = 0;
    let mut repo = None;
    while let Some(arg) = args.get(n) {
        if arg == "-C" || arg == "--repo" {
            n += 1;
            let Some(value) = args.get(n) else {
                return;
            };
            repo = Some(value.clone());
        } else if let Some(value) = arg
            .strip_prefix("--repo=")
            .or_else(|| arg.strip_prefix("-C").filter(|s| !s.is_empty()))
        {
            repo = Some(value.to_string());
        } else {
            break;
        }
        n += 1;
    }
    let Some(action) = args.get(n) else {
        return;
    };
    n += 1;
    let mut positionals = Vec::new();
    let mut base = None;
    while n < args.len() {
        if action == "task" && args[n] == "--base" {
            n += 1;
            let Some(value) = args.get(n) else {
                return;
            };
            base = Some(value.clone());
        } else if action == "task" && args[n].starts_with("--base=") {
            base = Some(args[n][7..].to_string());
        } else if args[n].starts_with('-') {
            return;
        } else {
            positionals.push(args[n].clone());
        }
        n += 1;
    }
    if positionals.len() != 2 {
        return;
    }
    let (action, role, card_id) = match action.as_str() {
        "task"
            if matches!(
                positionals[0].to_ascii_lowercase().as_str(),
                "sol" | "astra"
            ) =>
        {
            (
                CodexFlowAction::Task,
                Some(positionals[0].to_ascii_lowercase()),
                None,
            )
        }
        "resume" => (CodexFlowAction::Resume, None, Some(positionals[0].clone())),
        _ => return,
    };
    result.push(CodexFlowInvocation {
        action,
        role,
        file: positionals[1].clone(),
        card_id,
        repo,
        workdir: workdir.clone(),
        base,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatches_and_wrappers() {
        let calls = parse_invocations(
            "cd /repo && env X=1 command nohup timeout 30 /bin/codex-flow-lite -C sub task ASTRA cards/x.md --base=abc & codex-flow resume x feedback.md & wait",
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].role.as_deref(), Some("astra"));
        assert_eq!(calls[0].repo.as_deref(), Some("sub"));
        assert_eq!(calls[0].workdir.as_deref(), Some("/repo"));
        assert_eq!(calls[0].base.as_deref(), Some("abc"));
        assert_eq!(calls[1].card_id.as_deref(), Some("x"));
    }

    #[test]
    fn quoting_recursion_and_variables() {
        let calls = parse_invocations(
            "bash -lc 'codex-flow-lite task sol \"$drafts/a.md\" --base \"$base\"; /usr/bin/codex-flow task --base main sol /tmp/b.md'",
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].file, "$drafts/a.md");
        assert_eq!(calls[0].base.as_deref(), Some("$base"));
        assert_eq!(calls[1].file, "/tmp/b.md");
        assert_eq!(
            parse_invocations("cd /a; cd b; codex-flow task sol x")[0]
                .workdir
                .as_deref(),
            Some("/a/b")
        );
        assert_eq!(
            parse_invocations("cd $repo; codex-flow task sol x")[0].workdir,
            None
        );
    }

    #[test]
    fn avoids_non_commands_and_skips_heredocs() {
        for command in [
            "echo codex-flow-lite task sol x.md",
            "grep 'codex-flow-lite task sol x.md' f",
            "codex-flow-lite status x",
            "codex-flow-lite ship",
            "codex-flow-lite task sol 'unterminated",
            "cat <<'EOF'\ncodex-flow-lite task sol x.md\nEOF\n",
            "echo $(echo $(codex-flow task sol x))",
            "echo `codex-flow task sol x`",
        ] {
            assert!(parse_invocations(command).is_empty(), "{command}");
        }
        assert_eq!(
            parse_invocations(
                "cat <<-EOF\n\tcodex-flow task sol x\n\tEOF\ncodex-flow task sol y >out 2>&1"
            )
            .len(),
            1
        );
        assert_eq!(
            parse_invocations("codex-flow task sol x <<< text &>out").len(),
            1
        );
    }

    #[test]
    fn syntax_and_invalid_invocations() {
        let calls = parse_invocations(
            "# codex-flow task sol bad\n(codex-flow --repo=/r task --base ref SOL a\\ b) || codex-flow -C/r resume id f; codex-flow task sol x --help",
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].file, "a b");
        assert_eq!(calls[1].repo.as_deref(), Some("/r"));
        assert!(
            parse_invocations(
                "codex-flow task unknown x; codex-flow resume id; codex-flow task sol"
            )
            .is_empty()
        );
        assert_eq!(parse_invocations("codex-flow task sol \\\n x").len(), 1);
    }

    #[test]
    fn compound_commands_and_process_wrappers() {
        let command = "if true; then codex-flow-lite task sol card.md; fi; { codex-flow-lite task sol brace.md; }; while x; do codex-flow-lite task sol loop.md; done";
        let calls = parse_invocations(command);
        assert_eq!(
            calls
                .iter()
                .map(|call| call.file.as_str())
                .collect::<Vec<_>>(),
            ["card.md", "brace.md", "loop.md"]
        );

        let wrapped = parse_invocations(
            "setsid -w codex-flow-lite resume id feedback.md; \
             nice -n 10 codex-flow-lite task sol nice.md; \
             nice -10 codex-flow-lite task sol nice-merged.md; \
             nice --adjustment=5 codex-flow-lite task sol nice-long.md; \
             timeout -s TERM -k 5s --preserve-status --foreground -v 30s codex-flow-lite task sol timeout.md",
        );
        assert_eq!(wrapped.len(), 5);
        assert_eq!(wrapped[0].card_id.as_deref(), Some("id"));
        assert_eq!(wrapped[4].file, "timeout.md");
    }

    #[test]
    fn case_and_for_headers_are_not_dispatches() {
        assert!(
            parse_invocations("case codex-flow-lite in codex-flow-lite task sol x;; esac")
                .is_empty()
        );
        assert!(
            parse_invocations("for x in codex-flow-lite task sol x; do echo value; done")
                .is_empty()
        );
    }
}
