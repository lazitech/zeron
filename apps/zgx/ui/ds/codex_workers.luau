--!strict

-- The host has already reconciled dispatches with records and ordered each
-- group. Keep rows keyed as snapshots arrive so the rest of the card stays put.
local Icon = require("@self/icon")
local Mark = require("@self/mark")
local status = require("@self/status")
local locale = require("@self/locale")
local Tooltip = require("@self/tooltip")
local control = require("@self/control")

local M = {}
local FIRST, PAGE = 8, 10
local labels: { [string]: string } = {
	working = "working", reviewing = "reviewing", pending = "pending", passed = "passed",
	no_changes = "noChanges", needs_changes = "needsChanges", tests_failed = "testsFailed",
	tests_unverified = "testsUnverified", partial = "partial", blocked = "blocked",
	error = "error", interrupted = "interrupted",
}

function M.group(phase: string): string
	if phase == "working" or phase == "reviewing" or phase == "pending" then return "running" end
	if phase == "passed" or phase == "no_changes" then return "passed" end
	return "attention"
end

function M.phase(phase: string): string
	return locale.s(`ds.codex_workers.phase.{labels[phase] or "pending"}`)
end

function M.tally(rows: { any }): string
	local counts = { running = 0, passed = 0, attention = 0 }
	for _, row in rows do
		local group = M.group(row.phase)
		counts[group] += 1
	end
	local parts = {}
	for _, group in { "running", "passed", "attention" } do
		if counts[group] > 0 then
			table.insert(parts, locale.s(`ds.codex_workers.{group}`, { n = counts[group] }))
		end
	end
	return table.concat(parts, " · ")
end

local function clean(value: any): string
	local text = string.gsub(tostring(value), "[\r\n]+", " ")
	return text
end

local result_statuses: { [string]: boolean } = {
	passed = true, failed = true, needs_changes = true, tests_failed = true,
	tests_unverified = true, running = true, skipped = true,
}

local function result_status(value: string): string
	return if result_statuses[value] then locale.s(`ds.codex_workers.result_status.{value}`) else value
end

function M.tooltip(row: any): string
	local heading = M.phase(row.phase)
	local card = row.card
	if not card then
		return if row.detail then heading .. "\n" .. clean(row.detail) else heading
	end
	local role = if card.role == "sol" then "Sol" elseif card.role == "astra" then "Astra" else card.role or ""
	heading ..= ` · {role}`
	if card.effort then heading ..= ` ({card.effort})` end
	heading ..= " · " .. locale.s("ds.codex_workers.attempt", { n = card.attempts or 0 })
	local elapsed = if M.group(row.phase) == "running" and card.attemptStartedAt and row.started_at then status.since(row.started_at) else card.elapsedSecs
	if elapsed then heading ..= " · " .. locale.elapsed(elapsed) end
	local lines = { heading }
	local activity = card.activity or card.summary
	if activity then table.insert(lines, clean(activity)) end
	if card.error then
		table.insert(lines, clean(card.error))
	elseif card.findings and card.findings > 0 then
		table.insert(lines, locale.s("ds.codex_workers.findings", { n = card.findings }))
	else
		local results = {}
		if card.testStatus then table.insert(results, locale.s("ds.codex_workers.tests", { status = result_status(card.testStatus) })) end
		if card.reviewStatus then table.insert(results, locale.s("ds.codex_workers.review", { status = result_status(card.reviewStatus) })) end
		if #results > 0 then table.insert(lines, table.concat(results, " · ")) end
	end
	if card.branch then table.insert(lines, clean(card.branch)) end
	return table.concat(lines, "\n")
end

local function radius(): any
	return ui.raw(control.nest("$radius.xl", 1, "$space.1"), "worker rows nest in the lanes card")
end

M.Section = ui.component(function(props: { session: () -> string?, rows: () -> { any }, unavailable: () -> boolean, on_open: (any) -> () }): Node
	local open = ui.use_state(false)
	local passed_shown = ui.use_state(FIRST)
	ui.effect(function()
		props.session()
		open:set(false)
		passed_shown:set(FIRST)
	end)
	local groups = ui.computed(function(): any
		local out = { running = {}, attention = {}, passed = {} }
		for _, row in props.rows() do table.insert(out[M.group(row.phase)], row) end
		return out
	end)
	local shown = ui.computed(function(): { any }
		local g = groups:get()
		local out = table.clone(g.running)
		for _, row in g.attention do table.insert(out, row) end
		return out
	end)
	local passed = ui.computed(function(): { any }
		local out = {}
		if open:get() then
			local all = groups:get().passed
			for i = 1, math.min(#all, passed_shown:get()) do table.insert(out, all[i]) end
		end
		return out
	end)
	local function row(_item: any, _index: number, now: State<any>): Node
		local function kind(): string
			local phase = now:get().phase
			local group = M.group(phase)
			return if group == "running" then "working" elseif group == "passed" then "done" elseif phase == "blocked" or phase == "error" or phase == "interrupted" then "error" else "warning"
		end
		return ui.button {
			label = function(): string return locale.s("ds.codex_workers.open", { title = now:get().title }) end,
			tooltip = Tooltip.of(function(): string return M.tooltip(now:get()) end),
			w_full = true, h = 30, px = "$space.2", gap = "$space.2", items = "center", rounded = radius(),
			hover = { bg = "$hover" },
			on_click = function() if now:peek().doc then props.on_open(now:peek()) end end,
			ui.switch(kind, {
				working = status.StatusIcon { kind = "working", size = 14 },
				done = status.StatusIcon { kind = "done", size = 14 },
				warning = ui.row { w = 14, h = 14, items = "center", justify = "center", ui.div { w = 6, h = 6, rounded = "$radius.full", bg = "$warning" } },
				error = ui.row { w = 14, h = 14, items = "center", justify = "center", ui.div { w = 6, h = 6, rounded = "$radius.full", bg = "$danger" } },
			}),
			Mark { name = "openai", size = 14, bare = true },
			ui.text { function(): string return now:get().title end, literal = true, grow = 1, min_w = 0, truncate = true, text_size = "$font.size.sm", color = "$text.primary" },
			ui.text { function(): string
				local r = now:get()
				return if r.phase == "working" and r.started_at then locale.elapsed(status.since(r.started_at)) else M.phase(r.phase)
			end, literal = true, shrink = 0, tabular = true, text_size = "$font.size.xs", color = "$text.tertiary" },
		}
	end
	local function key(r: any): string return r.key end
	return ui.show(function(): boolean return #props.rows() > 0 or props.unavailable() end, ui.column {
		id = "codex-workers", w_full = true, gap = "$zeron.list.gap",
		ui.div { w_full = true, h = 1, my = "$space.1", bg = "$zeron.settings.rule" },
		ui.row { w_full = true, h = 28, px = "$space.2", items = "center",
			ui.text { locale.t("ds.codex_workers.heading"), grow = 1, text_size = "$font.size.xs", weight = "$font.weight.medium", color = "$text.tertiary" },
			ui.text { function(): string return M.tally(props.rows()) end, literal = true, text_size = "$font.size.xs", color = "$text.tertiary" },
		},
		ui.show(props.unavailable, ui.text { locale.t("ds.codex_workers.unavailable"), px = "$space.2", text_size = "$font.size.sm", color = "$text.secondary" }),
		ui.column { w_full = true, gap = "$zeron.list.gap", ui.each(shown, row, { key = key, w_full = true }) },
		ui.show(function(): boolean return #groups:get().passed > 0 end, ui.button {
			label = function(): string return locale.s(if open:get() then "ds.codex_workers.collapse" else "ds.codex_workers.expand", { n = #groups:get().passed }) end,
			expanded = function(): boolean return open:get() end,
			w_full = true, h = 28, px = "$space.2", gap = "$space.2", items = "center", rounded = radius(), hover = { bg = "$hover" },
			on_click = function() open:set(not open:peek()) end,
			ui.div { color = "$text.tertiary", rotate = ui.spring(open, { from = 0, to = 90, stiffness = 380, damping = 30 }), Icon { name = "alt-arrow-right", size = 14 } },
			ui.text { function(): string return locale.s("ds.codex_workers.passed", { n = #groups:get().passed }) end, text_size = "$font.size.sm", color = "$text.secondary" },
		}),
		ui.column { w_full = true, gap = "$zeron.list.gap", ui.each(passed, row, { key = key, w_full = true }) },
		ui.show(function(): boolean return open:get() and #groups:get().passed > passed_shown:get() end, ui.button {
			label = function(): string return locale.s("ds.session_lanes.show_more", { n = math.min(#groups:get().passed - passed_shown:get(), PAGE) }) end,
			w_full = true, h = 28, px = "$space.2", items = "center", rounded = radius(), hover = { bg = "$hover" },
			on_click = function() passed_shown:set(passed_shown:peek() + PAGE) end,
			ui.text { function(): string return locale.s("ds.session_lanes.show_more", { n = math.min(#groups:get().passed - passed_shown:get(), PAGE) }) end, text_size = "$font.size.sm", color = "$text.secondary" },
		}),
	})
end)

return M
