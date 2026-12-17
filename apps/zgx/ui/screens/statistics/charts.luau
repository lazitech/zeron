-- The three charts read the snapshot through bindings; refreshes update rows in place.
local ds = require("@ds")
local state = require("@app/screens/statistics/state")
local model = require("@app/screens/statistics/model")

local M = {}
-- Chart geometry follows the personal dashboard; spacing and inks are tokens.
local CELL, CHART_H = 20, 140
local LABEL_H, LABEL_W, WEEKDAY_W = 16, 64, 16
local LEGEND_CELL, AGENT_KEY = 12, 8
local TREND_BAR_H, TREND_MIN_H = 128, 3
local DISTRIBUTION_H, DISTRIBUTION_BAR_H = 116, 84
local BAR_MIN_H, BAR_EMPTY_H = 4, 2
local function t(key: string, args: any?): string
	return ui.t(`statistics.{key}`, args):get()
end
local function snapshot(): any
	return state.snapshot:get() or {}
end
local function month(n: number): string
	return t("month_label", {m = tostring(n)})
end
local function weekday(n: number): string
	return t("weekday", {d = tostring(n)})
end
local function day_label(day: string): string
	local wd = model.day_parts(day)
	return if wd then t("day_label", {weekday = weekday(wd), date = model.compact_date(day)}) else day
end
local function section_heading(title: string, subtitle: any): Node
	return ui.column { gap = "$space.1", ds.Text { ui.t(`statistics.{title}`), style = "heading", heading = 2 }, ds.Text { subtitle, style = "caption", tone = "tertiary" } }
end
local function quiet(value: any): Node
	return ds.Text { value, style = "caption", tone = "tertiary" }
end
local function ink(level: number): string
	return `$zeron.statistics.level{level}`
end

function M.Heatmap(): Node
	local weeks = ui.computed(function(): {any}
		return model.heatmap_weeks(snapshot().heatmap or {})
	end)
	local levels = ui.computed(function(): any
		return model.token_levels(snapshot().heatmap or {})
	end)
	local function cell(day: any, row: State<any>): Node
		if not day then return ui.div { w = CELL, h = CELL, shrink = 0 } end
		local function current(): any return row:get() end
		local function level(): number return model.token_level(levels:get(), current().tokens) end
		local function tip(): string
			local d = current()
			local tokens = if type(d.tokens) == "number" then t("heat_tokens", {tokens = model.format_heatmap_tokens(d.tokens)}) else t("heat_unknown")
			return t("heat_tip", {day = day_label(d.day), tokens = tokens, n = model.format_count(d.prompts or 0)})
		end
		return ui.div {
			id = `stats-day-{day.day}`,
			w = CELL, h = CELL, shrink = 0, rounded = "$radius.sm",
			bg = function(): string return ink(level()) end,
			role = "img", label = tip, tooltip = ds.Tooltip { tip },
		}
	end
	local function week_column(index: () -> number, row: State<any>): Node
		local cells = ui.computed(function(): {any}
			local out = {}
			for i, day in row:get() do table.insert(out, {index = i, day = day}) end
			return out
		end)
		local labels = ui.computed(function(): string
			for _, pair in model.heatmap_month_labels(weeks:get()) do if pair[1] == index() then return month(pair[2]) end end
			return ""
		end)
		return ui.column {
			w = CELL, shrink = 0, gap = "$space.1",
			ui.div { h = LABEL_H, w = CELL, overflow = "visible", relative = true, ui.div { absolute = true, left = 0, top = 0, w = LABEL_W, quiet(labels) } },
			ui.each(cells, function(item: any, _i: number, now: State<any>): Node
				if not item.day then return ui.div { w = CELL, h = CELL } end
				local current = ui.computed(function(): any return now:get().day end)
				return cell(item.day, current)
			end, { key = function(item: any): string return if item.day then item.day.day else `blank-{item.index}` end, direction = "column", gap = "$space.1" }),
		}
	end
	local indexed = ui.computed(function(): {any}
		local out = {}
		for i, week in weeks:get() do
			local id = ""
			for _, day in week do if day then id = day.day break end end
			table.insert(out, {id = id, index = i, week = week})
		end
		return out
	end)
	return ui.column {
		id = "stats-heatmap", w_full = true, gap = "$space.3",
		section_heading("heatmap", ui.t("statistics.heatmap_description")),
		ui.scroll_x { w_full = true, ui.row {
			gap = "$space.2",
			ui.column { w = WEEKDAY_W, shrink = 0, gap = "$space.1", ui.div { h = LABEL_H },
				ui.div { h = CELL, quiet(ui.t("statistics.weekday_short", {d = "1"})) }, ui.div {h = CELL}, ui.div { h = CELL, quiet(ui.t("statistics.weekday_short", {d = "3"})) }, ui.div {h = CELL}, ui.div { h = CELL, quiet(ui.t("statistics.weekday_short", {d = "5"})) }, ui.div {h = CELL}, ui.div {h = CELL},
			},
			-- Keep the weekday gutter separate from the grid's column spacing.
			ui.row { gap = "$space.1", shrink = 0, ui.each(indexed, function(item: any, _i: number, row: State<any>): Node
				local current = ui.computed(function(): any return row:get().week end)
				return week_column(function(): number return row:get().index end, current)
			end, { key = function(item: any): string return item.id end }) },
		} },
		ui.row { id = "stats-activity-notes", gap = "$space.3", flex_wrap = true, items = "center",
			ui.show(function(): boolean return ((snapshot().totals or {}).currentStreakDays or 0) > 0 end, quiet(function(): string return t("current_streak", {n = (snapshot().totals or {}).currentStreakDays or 0}) end)),
			ui.show(function(): boolean return ((snapshot().totals or {}).longestStreakDays or 0) > 0 end, quiet(function(): string return t("longest_streak", {n = (snapshot().totals or {}).longestStreakDays or 0}) end)),
			ui.show(function(): boolean return type((snapshot().totals or {}).busiestDay) == "string" end, quiet(function(): string return t("busiest", {day = day_label((snapshot().totals or {}).busiestDay or "")}) end)),
			quiet(ui.t("statistics.less")),
			ui.row { gap = "$space.1", ui.div {w = LEGEND_CELL, h = LEGEND_CELL, rounded = "$radius.sm", bg = ink(0)}, ui.div {w = LEGEND_CELL, h = LEGEND_CELL, rounded = "$radius.sm", bg = ink(1)}, ui.div {w = LEGEND_CELL, h = LEGEND_CELL, rounded = "$radius.sm", bg = ink(2)}, ui.div {w = LEGEND_CELL, h = LEGEND_CELL, rounded = "$radius.sm", bg = ink(3)}, ui.div {w = LEGEND_CELL, h = LEGEND_CELL, rounded = "$radius.sm", bg = ink(4)} },
			quiet(ui.t("statistics.more")),
		},
	}
end

local function agent_ink(id: string): string
	local known = { ["claude-code"] = true, codex = true, grok = true, dsh = true, cursor = true, opencode = true, pi = true, omp = true, kiro = true, kimi = true, gemini = true, copilot = true, antigravity = true, qoder = true, hermes = true, openclaw = true, codebuddy = true, workbuddy = true, zcode = true }
	return if known[id] then `$zeron.statistics.agents.{id}` elseif id == "__other__" then "$zeron.statistics.other" else "$accent"
end

function M.Trend(): Node
	local weeks = ui.computed(function(): {any} return snapshot().agentTrend or {} end)
	local agents = ui.computed(function(): {any} return model.trend_agents(weeks:get()) end)
	local function max_total(): number
		local max = 1
		for _, week in weeks:get() do
			local total = 0
			for _, a in week.agents or {} do total += a.prompts or 0 end
			max = math.max(max, total)
		end
		return max
	end
	local function leader(): string
		local all = weeks:get()
		local week = all[#all]
		local best = nil
		for _, a in if week then week.agents or {} else {} do
			if (a.prompts or 0) > 0 and (not best or a.prompts >= best.prompts) then best = a end
		end
		return if best then t("leader", {agent = best.agentLabel}) else ""
	end
	local function week_tip(week: any): string
		local details, total = {}, 0
		for _, a in week.agents or {} do
			total += a.prompts or 0
			if (a.prompts or 0) > 0 then table.insert(details, a) end
		end
		table.sort(details, function(a, b) return a.prompts > b.prompts end)
		if #details == 0 then return t("trend_empty", {day = model.compact_date(week.weekStart)}) end
		local parts = {}
		for i = 1, math.min(3, #details) do table.insert(parts, t("trend_detail", {agent = details[i].agentLabel, n = model.format_count(details[i].prompts)})) end
		return t("trend_tip", {day = model.compact_date(week.weekStart), n = model.format_count(total), breakdown = table.concat(parts, " · ")})
	end
	local function segments(week: any): {any}
		local top, amounts = {}, {}
		for _, a in agents:get() do if a.id ~= "__other__" then top[a.id] = true end amounts[a.id] = 0 end
		for _, a in week.agents or {} do
			local id = if top[a.agentId] then a.agentId else "__other__"
			if amounts[id] ~= nil then amounts[id] += a.prompts or 0 end
		end
		local out = {}
		for _, a in agents:get() do if amounts[a.id] > 0 then table.insert(out, {id = a.id, value = amounts[a.id]}) end end
		return out
	end
	local function chart_week(week: any, index: number, row: State<any>): Node
		local items = ui.computed(function(): {any} return segments(row:get()) end)
		return ui.column {
			id = `stats-trend-{week.weekStart}`, w = CELL, h = CHART_H, shrink = 0, justify = "end", gap = "$zeron.space.hair",
			role = "img", label = function(): string return week_tip(row:get()) end,
			tooltip = ds.Tooltip { function(): string return week_tip(row:get()) end },
			ui.each(items, function(item: any, _i: number, current: State<any>): Node
				return ui.div { w = CELL, h = function(): number return math.max(TREND_MIN_H, current:get().value / max_total() * TREND_BAR_H) end, bg = agent_ink(item.id), shrink = 0 }
			end, {key = function(item: any): string return item.id end, direction = "column", gap = "$zeron.space.hair"}),
		}
	end
	return ui.column {
		id = "stats-trend", w_full = true, gap = "$space.3",
		section_heading("trend", leader),
		ui.scroll_x { w_full = true, ui.column { gap = "$space.1",
		ui.row { gap = "$space.1",
			ui.div {w = CELL, h = CHART_H, shrink = 0},
			ui.each(weeks, chart_week, {key = function(week: any): string return week.weekStart end, direction = "row", items = "end", gap = "$space.1"}),
		},
		ui.row { gap = "$space.1", ui.div {w = CELL, shrink = 0},
			ui.each(weeks, function(week: any, _i: number, row: State<any>): Node
				return ui.div { id = `stats-trend-month-{week.weekStart}`, w = CELL, h = LABEL_H, shrink = 0, overflow = "visible", relative = true, ui.div {absolute = true, left = 0, top = 0, w = LABEL_W, quiet(function(): string
					local current = row:get().weekStart
					local all = weeks:get()
					for _, pair in model.trend_month_labels(all) do
						if all[pair[1]].weekStart == current then return month(pair[2]) end
					end
					return ""
				end) } }
			end, {key = function(week: any): string return week.weekStart end, direction = "row", gap = "$space.1"}),
		},
		} },
		ui.each(agents, function(agent: any, _i: number, row: State<any>): Node
			return ui.row { items = "center", gap = "$space.1", ui.div {w = AGENT_KEY, h = AGENT_KEY, rounded = "$radius.sm", bg = agent_ink(agent.id)}, quiet(function(): string return if row:get().id == "__other__" then t("other") else row:get().label end) }
		end, {key = function(agent: any): string return agent.id end, direction = "row", flex_wrap = true, gap = "$space.3"}),
	}
end

function M.Distribution(): Node
	local kind = ui.state("statistics_distribution_kind", "hours")
	local buckets = ui.computed(function(): {any}
		return (snapshot().distribution or {})[kind:get()] or {}
	end)
	local indexed = ui.computed(function(): {any}
		local out = {}
		for i, bucket in buckets:get() do table.insert(out, {index = i, bucket = bucket}) end
		return out
	end)
	local function bucket_label(bucket: any, index: number): string
		if kind:get() == "hours" then return t("hour", {hour = bucket.label}) end
		if kind:get() == "weekdays" then return weekday(index) end
		return month(index)
	end
	local function peak(): (number, number)
		local value, at = 0, 0
		for i, bucket in buckets:get() do
			if (bucket.value or 0) >= value then value, at = bucket.value or 0, i end
		end
		return value, at
	end
	local function subtitle(): string
		local value, at = peak()
		return if value > 0 then t("peak", {label = bucket_label(buckets:get()[at], at), n = model.format_count(value)}) else t("no_interactions")
	end
	return ui.column {
		id = "stats-distribution", w_full = true, gap = "$space.3",
		ui.row { w_full = true, justify = "between", items = "center", gap = "$space.2",
			section_heading("distribution", subtitle),
			ds.Segmented { id = "stats-distribution-kind", value = kind, label = ui.t("statistics.distribution"), options = {
				{value = "hours", label = ui.t("statistics.hours")}, {value = "weekdays", label = ui.t("statistics.weekdays")}, {value = "months", label = ui.t("statistics.months")},
			} :: any },
		},
		ui.each(indexed, function(item: any, _i: number, row: State<any>): Node
			local function value(): number return row:get().bucket.value or 0 end
			local function label(): string return bucket_label(row:get().bucket, item.index) end
			local function tip(): string return t("bucket_tip", {label = label(), n = model.format_count(value())}) end
			return ui.column {
				id = `stats-distribution-bar-{item.index}`, grow = 1, basis = 0, min_w = 0, h = DISTRIBUTION_H, justify = "end", items = "center", gap = "$space.1",
				role = "img", label = tip, tooltip = ds.Tooltip {tip},
				ui.div { w_full = true, max_w = CELL, rounded = "$radius.sm",
					h = function(): number local v = value() local top = peak() return if v == 0 then BAR_EMPTY_H else math.max(BAR_MIN_H, v / math.max(1, top) * DISTRIBUTION_BAR_H) end,
					bg = function(): string local _, at = peak() return if value() == 0 then "$zeron.statistics.track" elseif at == item.index then "$accent" else "$zeron.statistics.bar" end,
				},
				ui.div { h = LABEL_H, quiet(function(): string return if kind:get() == "hours" and (item.index - 1) % 6 ~= 0 then "" elseif kind:get() == "hours" then row:get().bucket.label else label() end) },
			}
		end, {key = function(item: any): number return item.index end, w_full = true, direction = "row", items = "end", gap = "$space.1"}),
	}
end

return M
