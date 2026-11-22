//! The native Goal card in the session information column.
use super::*;

fn token_count(tokens: u64) -> String {
    let digits = tokens.to_string();
    let mut result = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

fn goal_time(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}h {}m {}s",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn status_label(status: &str) -> &str {
    match status {
        "active" => "Active",
        "paused" => "Paused",
        "complete" | "completed" => "Completed",
        "blocked" => "Blocked",
        "budgetLimited" | "budget_limited" => "Budget reached",
        "usageLimited" | "usage_limited" => "Usage limit reached",
        other => other,
    }
}

/// Leave room for the neighboring session and lanes cards, even for a
/// 4,000-character objective. Only the objective scrolls; counters stay visible.
fn objective_height(max_height: f32) -> f32 {
    (max_height / 3.0 - 128.0).clamp(36.0, 120.0)
}

impl Shell {
    pub(super) fn render_goal_card(
        &mut self,
        docked: bool,
        max_height: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let goal = self.state.read(cx).goal_snapshot.clone()?;
        let controls_enabled = !self.composer.read(cx).is_sending()
            && self.state.read(cx).engine().is_some()
            && self
                .state
                .read(cx)
                .selected_chat_row()
                .and_then(|chat| chat.config.as_ref())
                .is_some_and(|config| config.harness == HarnessId::Codex);
        let status_color = match goal.status.as_str() {
            "active" => theme.accent,
            "blocked" | "budgetLimited" | "usageLimited" => theme.warning,
            _ => theme.text_muted,
        };
        let metric = |label: &'static str, value: String| {
            div()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .text_size(crate::typography::ui_rems(12.0))
                .child(div().text_color(theme.text_muted).child(label))
                .child(
                    div()
                        .min_w_0()
                        .text_color(theme.text)
                        .font_family(theme.font_mono.clone())
                        .child(SharedString::from(value)),
                )
        };
        let (label, command) = if goal.status == "active" {
            ("Pause", "/goal pause")
        } else {
            ("Resume", "/goal resume")
        };
        let controls = div()
            .px(px(9.0))
            .py(px(3.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(goal_control(
                "goal-toggle",
                label,
                command,
                controls_enabled,
                theme,
                cx,
            ))
            .child(goal_control(
                "goal-refresh",
                "Refresh",
                "/goal",
                controls_enabled,
                theme,
                cx,
            ));
        let card = div()
            .id("session-goal")
            .debug_selector(|| "session-goal".into())
            .w(px(session_info::SESSION_CARD_WIDTH))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(popover::CARD_RADIUS))
            .overflow_hidden()
            .border_1()
            .border_color(theme.border)
            .bg(popover::surface_bg(theme))
            .when(!docked && !theme.is_frost(), |el| el.shadow_lg())
            .child(
                div()
                    .p(px(popover::CARD_INSET))
                    .flex()
                    .flex_col()
                    .gap(px(popover::MENU_GAP))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(div().flex_1().child(popover::menu_heading(theme, "Goal")))
                            .child(
                                div()
                                    .pr(px(9.0))
                                    .text_size(crate::typography::ui_rems(11.0))
                                    .text_color(status_color)
                                    .child(SharedString::from(
                                        status_label(&goal.status).to_owned(),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("session-goal-objective")
                            .debug_selector(|| "session-goal-objective".into())
                            .max_h(px(objective_height(max_height)))
                            .overflow_y_scroll()
                            .mx(px(9.0))
                            .mb(px(6.0))
                            .text_size(crate::typography::ui_rems(12.5))
                            .line_height(px(19.0))
                            .text_color(theme.text)
                            .child(SharedString::from(goal.objective)),
                    )
                    .child(popover::picker_divider())
                    .child(
                        div()
                            .id("session-goal-metrics")
                            .debug_selector(|| "session-goal-metrics".into())
                            .px(px(9.0))
                            .py(px(5.0))
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .child(metric("Tokens used", token_count(goal.tokens_used)))
                            .child(metric("Time used", goal_time(goal.time_used_seconds)))
                            .when_some(goal.token_budget, |el, budget| {
                                el.child(metric("Token budget", token_count(budget)))
                            }),
                    )
                    .child(controls),
            );
        Some(card.into_any_element())
    }
}

fn goal_control(
    id: &'static str,
    label: &'static str,
    command: &'static str,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(24.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .text_size(crate::typography::ui_rems(12.0))
        .text_color(theme.text_muted)
        .role(gpui::Role::Button)
        .aria_label(label)
        .tab_index(if enabled { 0 } else { -1 })
        .when(!enabled, |el| el.opacity(0.4))
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(|style| style.bg(crate::theme::ink(0.06)).text_color(theme.text))
                .focus_visible(|style| style.border_2().border_color(theme.accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.composer
                        .update(cx, |composer, cx| composer.send_goal_control(command, cx));
                }))
                .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        this.composer
                            .update(cx, |composer, cx| composer.send_goal_control(command, cx));
                    }
                }))
        })
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_metrics_keep_precision() {
        assert_eq!(token_count(12_345), "12,345");
        assert_eq!(goal_time(3725), "1h 2m 5s");
    }
}
