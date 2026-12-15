-- Machine-local usage: the engine owns indexing and deduplication, this page only presents its snapshot.
local ds = require("@ds")
local model = require("@app/screens/statistics/model")
local state = require("@app/screens/statistics/state")
local charts = require("@app/screens/statistics/charts")
local route = require("@app/screens/shell/route")
local M = {}

local function t(key: string, args: any?): string
	return ui.t(`statistics.{key}`, args):get()
end

local function snapshot(): any
	return state.snapshot:get() or {}
end

local function totals(): any
	return snapshot().totals or {}
end

local function coverage(): any
	return snapshot().coverage or {}
end

local function quiet(text: any): Node
	return ds.Text { text, style = "caption", tone = "secondary", wrap = true }
end

local function section(title: string, content: Node, subtitle: (() -> string)?, controls: Node?): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		pb = "$space.4",
		ui.row {
			w_full = true, gap = "$space.3", items = "center", flex_wrap = true,
			ui.column {
				grow = 1, gap = "$space.1",
				ds.Text { ui.t(`statistics.{title}`), style = "heading", heading = 2 },
				if subtitle then quiet(subtitle) else nil,
			},
			controls,
		},
		content,
		ds.Settings.Rule(),
	}
end

local function number_cell(key: string, value: () -> string, accent: boolean?, note: (() -> string)?): Node
	return ui.column {
		grow = 1, basis = 0, min_w = 100, gap = "$space.1",
		quiet(ui.t(`statistics.{key}`)),
		ds.Text { value, style = "title", tone = if accent then "accent" else "primary", tabular = true },
		if note then quiet(note) else nil,
	}
end

local function optional_tokens(value: any): string
	return if type(value) == "number" then model.format_tokens(value) else "—"
end

local function overview(): Node
	return ui.column {
		gap = "$space.3",
		ui.row {
			w_full = true, gap = "$space.3", flex_wrap = true,
			number_cell("total_tokens", function(): string
				local total = totals()
				return if total.hasTokenData then model.format_tokens(total.tokens or 0) else "—"
			end, true),
			number_cell("today_tokens", function(): string return optional_tokens(totals().todayTokens) end, true),
			number_cell("interactions", function(): string return model.format_count(totals().prompts or 0) end),
			number_cell("active_days", function(): string return model.format_count(totals().activeDays or 0) end),
		},
		quiet(ui.t("statistics.token_note")),
		ui.show(function(): boolean return coverage().claudeHistoryCached == true end, quiet(ui.t("statistics.claude_note"))),
	}
end

local function recent(): Node
	local function days(which: string): { any }
		return snapshot()[which] or {}
	end

	local function comparison(kind: string): Node
		local value = if kind == "interactions" then model.interaction_total else model.active_days
		return number_cell(kind, function(): string
			return model.format_count(value(days("recentDays")))
		end, false, function(): string
			local before, now = value(days("previousDays")), value(days("recentDays"))
			local change = model.percent_change(now, before)
			return t("previous", {
				n = model.format_count(before),
				change = if change == "new" then t("new") elseif change == nil then t("no_activity") else change,
			})
		end)
	end

	return section("recent", ui.row {
		w_full = true, gap = "$space.4", flex_wrap = true,
		comparison("interactions"), comparison("active_days"),
		number_cell("week_tokens", function(): string return optional_tokens(totals().weekTokens) end, true, function(): string
			return if type(totals().weekTokens) == "number" then t("monday") else t("no_dated")
		end),
	}, function(): string
		return t("comparison", {
			recent = model.date_range(days("recentDays"), t("no_dates")),
			previous = model.date_range(days("previousDays"), t("no_dates")),
		})
	end)
end

local function agent_color(id: string): string
	if id == "__other__" then return "$zeron.statistics.other" end
	local token = `zeron.statistics.agents.{id}`
	return if ui.theme.get(token) ~= nil then `${token}` else "$accent"
end

local function ranking(kind: string): Node
	local requested = ui.state(`statistics_{kind}_metric`, "tokens" :: any)
	local board = ui.computed(function(): any
		local sorted, metric, has_tokens = model.rankings(snapshot()[kind] or {}, requested:get(), kind == "agents")
		return { rows = sorted, metric = metric, has_tokens = has_tokens }
	end)
	local rows = ui.computed(function(): { any }
		return board:get().rows
	end)
	local function metric(): string
		return board:get().metric
	end
	local function has_tokens(): boolean
		return board:get().has_tokens
	end
	local function value(row: any): number?
		return if metric() == "tokens" then (if row.hasTokenData then row.tokens or 0 else nil) else row.prompts or 0
	end
	local maximum = ui.computed(function(): number
		local max = 1
		for _, row in rows:get() do max = math.max(max, value(row) or 0) end
		return max
	end)
	-- The effective selection falls back to interactions when this board has no token data.
	local chosen = {
		get = function(): string return metric() end,
		peek = function(): string return metric() end,
		set = function(_: any, v: string) requested:set(v) end,
	} :: any
	local toggles = ui.row {
		ui.show(has_tokens, ds.Segmented {
			id = `stats-{kind}-metric`, label = ui.t(`statistics.{kind}`), value = chosen,
			options = {
				{ value = "tokens", label = ui.t("statistics.tokens") },
				{ value = "interactions", label = ui.t("statistics.interactions") },
			},
		}),
		ui.show(function(): boolean return not has_tokens() end, quiet(ui.t("statistics.interactions"))),
	}
	return ui.column {
		id = `stats-{kind}`,
		w_full = true,
		section(kind, ui.column {
			w_full = true, gap = "$space.3",
			ui.each(rows, function(_: any, _i: number, now: State<any>): Node
				return ui.row {
					id = `stats-{kind}-rank-{now:peek().id}`,
					w_full = true, items = "center", gap = "$space.3",
					ds.Text { function(): string return now:get().label end, style = "caption", tone = "secondary", w = "25%", truncate = true },
					ui.div {
						grow = 1, h = "$space.2", rounded = "$radius.full", bg = "$zeron.statistics.track",
						ui.div {
							h_full = true, rounded = "$radius.full",
							w = function(): string return `{(value(now:get()) or 0) / maximum:get() * 100}%` end,
							bg = function(): string return agent_color(now:get().id) end,
						},
					},
					ds.Text {
						function(): string
							local v = value(now:get())
							return if v == nil then "—" elseif metric() == "tokens" then model.format_tokens(v) else model.format_count(v)
						end,
						style = "caption", tabular = true, w = "$space.8", align = "right",
					},
				}
			end, { key = function(row: any): string return row.id end, w_full = true, gap = "$space.3" }),
			ui.show(function(): boolean return #rows:get() == 0 end, quiet(ui.t("statistics.no_records"))),
		}, nil, toggles),
	}
end

function M.Page(): Node
	-- Settings keeps this page mounted underneath it. Observe the current
	-- route here so returning checks the cache without replacing this owner.
	ui.effect(function()
		if route.current:get().name == "statistics" then
			state.load()
		end
	end)
	local function ready(): boolean
		return state.snapshot:get() ~= nil and (totals().sessions or 0) > 0
	end
	return ui.scroll {
		id = "statistics-page", w_full = true, h_full = true, min_h = 0,
		ui.column {
			w_full = true, items = "center", p = "$space.5",
			ds.Settings.Page {
				title = ui.t("statistics.title"),
				trail = ds.Button {
					ui.t("statistics.refresh"), id = "stats-refresh", tone = "secondary", size = "sm",
					busy = state.loading,
					on_click = function() state.refresh() end,
				},
				ui.show(function(): boolean return state.snapshot:get() == nil and state.error:get() == nil end, quiet(ui.t("statistics.loading"))),
				ui.show(function(): boolean return state.error:get() ~= nil end, ds.Callout {
					tone = "warning", title = ui.t("statistics.failed"),
					body = function(): string return state.error:get() or "" end,
					action = { label = ui.t("common.retry") :: any, on_click = function() state.refresh() end },
				}),
				ui.show(function(): boolean return state.snapshot:get() ~= nil and not ready() end, ds.EmptyState {
					title = ui.t("statistics.empty"), body = ui.t("statistics.empty_body"), size = "sm",
				}),
				ui.show(ready, ui.column {
					w_full = true, gap = "$space.5",
					overview(), recent(), charts.Heatmap(), charts.Trend(), charts.Distribution(),
					ranking("agents"),
					ui.show(function(): boolean return #(snapshot().projects or {}) > 0 end, ranking("projects")),
					ui.show(function(): boolean return #(snapshot().models or {}) > 0 end, ranking("models")),
				}),
				ui.column {
					gap = "$space.2",
					ui.show(function(): boolean return coverage().partial == true or (coverage().tokenParseFailures or 0) > 0 end, ui.column {
						id = "stats-partial", gap = "$space.1",
						quiet(ui.t("statistics.partial")),
						ui.show(function(): boolean return (coverage().tokenParseFailures or 0) > 0 end, quiet(function(): string
							return t("parse_failures", { n = coverage().tokenParseFailures or 0 })
						end)),
					}),
					quiet(ui.t("statistics.local_note")),
				},
			},
		},
	}
end

return M
