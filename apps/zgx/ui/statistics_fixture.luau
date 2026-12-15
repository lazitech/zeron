-- An isolated shell and local snapshot: no engine or native history is read.
local stats = require("@app/screens/statistics/state") :: any
local route = require("@app/screens/shell/route")

local days = {}
local month_lengths = { 31, 28, 31, 30, 31, 30, 31 }
local month, date = 1, 5 -- Monday, 5 January 2026
for i = 1, 182 do
	local day = { day = string.format("2026-%02d-%02d", month, date), sessions = 0, prompts = 0 }
	if i == 1 then day.tokens, day.prompts = 1000, 1 end
	if i == 2 then day.tokens, day.prompts = 20000, 2 end
	if i == 3 then day.tokens, day.prompts = 300000, 3 end
	if i == 4 then day.tokens, day.prompts = 4000000, 4 end
	if i == 5 then day.tokens, day.prompts = 500000000, 5 end
	if i == 6 then day.prompts = 9 end -- interaction-only, no dated tokens
	table.insert(days, day)
	date += 1
	if date > month_lengths[month] then month, date = month + 1, 1 end
end
local weeks = {}
for i = 1, 182, 7 do
	table.insert(weeks, { weekStart = days[i].day, agents = {
		{ agentId = "claude", agentLabel = "Claude", prompts = 4 },
		{ agentId = "codex", agentLabel = "Codex", prompts = 2 },
	} })
end
local snapshot = {
	totals = { sessions = 8, tokens = 504321000, hasTokenData = true, todayTokens = 1000,
		weekTokens = 20000, prompts = 24, activeDays = 6, currentStreakDays = 2,
		longestStreakDays = 5, busiestDay = "2026-01-10", busiestDayPrompts = 9 },
	recentDays = { days[1], days[2] }, previousDays = { days[3] }, heatmap = days,
	agentTrend = weeks,
	distribution = {
		hours = { { label = "00", value = 3 }, { label = "01", value = 7 } },
		weekdays = { { label = "Monday", value = 9 }, { label = "Tuesday", value = 4 } },
		months = { { label = "January", value = 13 }, { label = "February", value = 2 } },
	},
	agents = {
		{ id = "claude", label = "Claude", sessions = 4, tokens = 2000000, hasTokenData = true, prompts = 4 },
		{ id = "codex", label = "Codex", sessions = 4, tokens = 1000000, hasTokenData = true, prompts = 20 },
	},
	projects = { { id = "project", label = "Project", sessions = 8, tokens = 3000000, hasTokenData = true, prompts = 24 } },
	models = { { id = "model", label = "Model", sessions = 8, tokens = 3000000, hasTokenData = true, prompts = 24 } },
	coverage = { partial = false, tokenParseFailures = 1, indexedSessions = 8 },
}
stats.snapshot:set(snapshot)
local refreshes = ui.state("fixture_statistics_refreshes", 0)
-- The page uses exactly the same state, with its host action substituted.
stats.load = function() stats.snapshot:set(snapshot) end
stats.refresh = function()
	refreshes:add(1)
	stats.error:set(nil)
	stats.loading:set(false)
	stats.snapshot:set(snapshot)
end
ui.command { id = "fixture.statistics.back", title = "Back", run = route.back }
ui.command { id = "fixture.statistics.forward", title = "Forward", run = route.forward }
ui.command { id = "fixture.statistics.complete", title = "Complete coverage", run = function()
	local next = table.clone(snapshot)
	next.coverage = { partial = false, tokenParseFailures = 0, indexedSessions = 8 }
	stats.snapshot:set(next)
end }
ui.command { id = "fixture.statistics.partial", title = "Partial coverage", run = function()
	stats.snapshot:set(snapshot)
end }
ui.command { id = "fixture.statistics.loading", title = "Loading statistics", run = function()
	stats.snapshot:set(nil)
	stats.error:set(nil)
	stats.loading:set(true)
end }
ui.command { id = "fixture.statistics.failed", title = "Statistics load failed", run = function()
	stats.snapshot:set(nil)
	stats.loading:set(false)
	stats.error:set("fixture failure")
end }
ui.command { id = "fixture.statistics.empty", title = "Empty statistics", run = function()
	local next = table.clone(snapshot)
	next.totals = { sessions = 0 }
	stats.snapshot:set(next)
end }
ui.command { id = "fixture.statistics.undated", title = "No dated usage", run = function()
	local next = table.clone(snapshot)
	next.totals = table.clone(snapshot.totals)
	next.totals.todayTokens, next.totals.weekTokens = nil, nil
	stats.snapshot:set(next)
end }
ui.command { id = "fixture.statistics.update_day", title = "Update a day", run = function()
	local next = table.clone(snapshot)
	next.heatmap = table.clone(days)
	local day = table.clone(days[1])
	day.tokens, day.prompts = 2500000000, 77
	next.heatmap[1] = day
	stats.snapshot:set(next)
end }
ui.command { id = "fixture.statistics.roll", title = "Roll one week", run = function()
	local next = table.clone(snapshot)
	next.heatmap, next.agentTrend = {}, {}
	for i = 8, #days do table.insert(next.heatmap, days[i]) end
	for i = 2, #weeks do table.insert(next.agentTrend, weeks[i]) end
	stats.snapshot:set(next)
end }

return require("@app/shell_fixture")
