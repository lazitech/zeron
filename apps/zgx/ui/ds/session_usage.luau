-- Cumulative native-session usage is independent of context occupancy.
local locale = require("@self/locale")
local Context = require("@self/context_usage")

export type Session = { input_tokens: number?, output_tokens: number?, cached_input_tokens: number? }
export type Usage = { tokens: number?, window: number?, session: Session? }

local M = {}

function M.of(chat: { context_tokens: number?, context_window: number?, session_usage: Session? }?): Usage?
	if not chat or (chat.context_tokens == nil and chat.context_window == nil and chat.session_usage == nil) then
		return nil
	end
	return { tokens = chat.context_tokens, window = chat.context_window, session = chat.session_usage }
end

function M.has_any_usage(usage: Usage?): boolean
	return usage ~= nil and (usage.session ~= nil or (usage.window ~= nil and usage.window > 0))
end

function M.compact(n: number?): string
	if n == nil then
		return "—"
	end
	local scale, suffix = 1, ""
	-- Match the old compact token formatter, including promotion near M/B.
	if n >= 999500000 then
		scale, suffix = 1e9, "B"
	elseif n >= 999500 then
		scale, suffix = 1e6, "M"
	elseif n >= 1e3 then
		scale, suffix = 1e3, "K"
	end
	if scale == 1 then
		return Context.grouped(n)
	end
	local rounded = math.floor(n / scale * 10 + 0.5) / 10
	local digits = string.gsub(string.format("%.1f", rounded), "%.0$", "")
	return digits .. suffix
end

function M.total(usage: Usage?): string
	local s = if usage then usage.session else nil
	-- Partial snapshots stay unknown rather than treating a missing count as zero.
	return M.compact(if s and s.input_tokens ~= nil and s.output_tokens ~= nil then s.input_tokens + s.output_tokens else nil)
end

function M.token_value(n: number?): string
	return if n == nil then "—" else Context.grouped(n)
end

function M.cache_rate(s: Session?): string
	if not s or s.input_tokens == nil or s.input_tokens <= 0 or s.cached_input_tokens == nil
		or s.cached_input_tokens < 0 or s.cached_input_tokens > s.input_tokens then
		return "—"
	end
	return string.format("%.1f%%", s.cached_input_tokens / s.input_tokens * 100)
end

function M.Total(props: { usage: () -> Usage? }): Node
	return ui.show(function(): boolean
		local u = props.usage()
		return u ~= nil and u.session ~= nil
	end, ui.text {
		function(): string
			return M.total(props.usage())
		end,
		id = "composer-session-total",
		label = locale.t("ds.composer.session.total"),
		tabular = true,
		text_size = "$font.size.xs",
		color = "$text.secondary",
	})
end

function M.Card(props: { usage: () -> Usage? }): Node
	local function session(): Session?
		local u = props.usage()
		return if u then u.session else nil
	end
	local function row(id: string, label: any, value: () -> string): Node
		return ui.row {
			items = "center",
			gap = "$space.5",
			ui.text { label, grow = 1, text_size = "$font.size.sm", color = "$text.secondary" },
			ui.text { value, id = id, tabular = true, text_size = "$font.size.sm", color = "$text.primary" },
		}
	end
	return Context.Card {
		usage = props.usage,
		-- Only the snapshot's presence changes the section; counter updates stay in place.
		footer = ui.presence(function(): string?
			return if session() ~= nil then "session" else nil
		end, function(): Node
			return ui.column {
				id = "composer-session-card",
				px = "$space.2",
				py = "$space.2",
				gap = "$space.2",
				ui.text {
					locale.t("ds.composer.session.total"),
					text_size = "$font.size.xs",
					weight = "$font.weight.medium",
					color = "$text.tertiary",
				},
				row("composer-session-input", locale.t("ds.composer.session.input"), function(): string
					local s = session()
					return M.token_value(if s then s.input_tokens else nil)
				end),
				row("composer-session-output", locale.t("ds.composer.session.output"), function(): string
					local s = session()
					return M.token_value(if s then s.output_tokens else nil)
				end),
				row("composer-session-cache", locale.t("ds.composer.session.cache"), function(): string
					return M.cache_rate(session())
				end),
			}
		end),
	}
end

return M
