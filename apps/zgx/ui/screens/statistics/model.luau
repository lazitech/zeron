-- Pure presentation calculations for the machine-local statistics snapshot.
local M = {}

function M.format_count(value: number): string
	local raw = string.format("%.0f", value)
	local formatted = raw:reverse():gsub("(%d%d%d)", "%1,"):reverse()
	return (formatted:gsub("^,", ""))
end

function M.format_tokens(value: number): string
	if value >= 1000000000 then
		return string.format("%.1fB", value / 1000000000)
	elseif value >= 1000000 then
		return string.format("%.1fM", value / 1000000)
	elseif value >= 10000 then
		return string.format("%.1fK", value / 1000)
	end
	return M.format_count(value)
end

function M.format_heatmap_tokens(value: number): string
	local divisor, suffix
	if value >= 999500000 then
		divisor, suffix = 1000000000, "B"
	elseif value >= 999500 then
		divisor, suffix = 1000000, "M"
	elseif value >= 1000 then
		divisor, suffix = 1000, "K"
	else
		return M.format_count(value)
	end
	local rounded = math.floor(value / divisor * 10 + 0.5) / 10
	return string.format(if rounded % 1 == 0 then "%.0f%s" else "%.1f%s", rounded, suffix)
end

-- nil and "new" are locale-independent sentinels for the two zero baselines.
function M.percent_change(now: number, before: number): string?
	if before == 0 then
		return if now == 0 then nil else "new"
	end
	local change = (now - before) / before * 100
	change = if change < 0 then math.ceil(change - 0.5) else math.floor(change + 0.5)
	return string.format("%+d%%", change)
end

-- Gregorian calendar arithmetic does not depend on the host timezone.
function M.day_parts(day: string): (number?, number?, number?, number?)
	local ys, ms, ds = day:match("^(%d%d%d%d)%-(%d%d)%-(%d%d)$")
	if not ys then return nil, nil, nil, nil end
	local y, m, d = tonumber(ys) :: number, tonumber(ms) :: number, tonumber(ds) :: number
	if m < 1 or m > 12 then return nil, nil, nil, nil end
	local leap = y % 4 == 0 and (y % 100 ~= 0 or y % 400 == 0)
	local lengths = {31, if leap then 29 else 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31}
	if d < 1 or d > lengths[m] then return nil, nil, nil, nil end
	local offsets = {0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4}
	local year = if m < 3 then y - 1 else y
	local sunday_first = (year + math.floor(year / 4) - math.floor(year / 100) + math.floor(year / 400) + offsets[m] + d) % 7
	local monday_first = (sunday_first + 6) % 7 + 1
	return monday_first, m, d, y
end

function M.compact_date(day: string): string
	local _, m, d = M.day_parts(day)
	return if m and d then string.format("%02d/%02d", m, d) else day
end

function M.format_day_label(day: string, weekdays: {string}): string
	local weekday = M.day_parts(day)
	return if weekday then `{weekdays[weekday]} {M.compact_date(day)}` else day
end

function M.date_range(days: {any}, empty: string): string
	if #days == 0 then return empty end
	return `{M.compact_date(days[1].day)}–{M.compact_date(days[#days].day)}`
end

function M.interaction_total(days: {any}): number
	local total = 0
	for _, day in days do total += day.prompts or 0 end
	return total
end

function M.active_days(days: {any}): number
	local total = 0
	for _, day in days do if (day.prompts or 0) > 0 then total += 1 end end
	return total
end

-- false represents a blank cell, keeping each week a seven-item sequence.
function M.heatmap_weeks(days: {any}): {{any}}
	local aligned = {}
	local weekday = if #days > 0 then M.day_parts(days[1].day) else nil
	for _ = 1, (weekday or 1) - 1 do table.insert(aligned, false) end
	for _, day in days do table.insert(aligned, day) end
	while #aligned % 7 ~= 0 do table.insert(aligned, false) end
	local weeks = {}
	for i = 1, #aligned, 7 do
		local week = {}
		for j = i, i + 6 do table.insert(week, aligned[j]) end
		table.insert(weeks, week)
	end
	return weeks
end

function M.heatmap_month_labels(weeks: {{any}}): {{number}}
	local labels = {}
	for i, week in weeks do
		local first, first_month = nil, nil
		for _, day in week do
			if day then
				local _, month, date = M.day_parts(day.day)
				if not first then first = month end
				if date == 1 then first_month = month break end
			end
		end
		local month = first_month or (if i == 1 then first else nil)
		if month then table.insert(labels, {i, month}) end
	end
	return labels
end

function M.trend_month_labels(weeks: {any}): {{number}}
	local labels, previous = {}, ""
	for i, week in weeks do
		local _, month, _, year = M.day_parts(week.weekStart)
		if month and year then
			local current = `{year}-{month}`
			if current ~= previous then table.insert(labels, {i, month}) previous = current end
		end
	end
	return labels
end

function M.token_levels(days: {any}): any
	local used = {}
	for _, day in days do
		if type(day.tokens) == "number" and day.tokens > 0 then table.insert(used, day.tokens) end
	end
	table.sort(used)
	if #used == 0 then return {thresholds = {0, 0, 0}, max = 0} end
	return {thresholds = {used[math.floor((#used - 1) / 4) + 1], used[math.floor((#used - 1) * 2 / 4) + 1], used[math.floor((#used - 1) * 3 / 4) + 1]}, max = used[#used]}
end

function M.token_level(levels: any, tokens: number?): number
	if type(tokens) ~= "number" or tokens <= 0 then return 0 end
	if tokens >= levels.max then return 4 end
	local level = 1
	for _, threshold in levels.thresholds do if tokens > threshold then level += 1 end end
	return level
end

-- The old page displays the five most active agents and folds the rest.
function M.trend_agents(weeks: {any}): {any}
	local totals = {}
	for _, week in weeks do
		for _, agent in week.agents or {} do
			local entry = totals[agent.agentId]
			if not entry then entry = {id = agent.agentId, label = agent.agentLabel, prompts = 0} totals[agent.agentId] = entry end
			entry.prompts += agent.prompts or 0
		end
	end
	local agents = {}
	for _, agent in totals do table.insert(agents, agent) end
	table.sort(agents, function(a, b) return if a.prompts == b.prompts then a.id < b.id else a.prompts > b.prompts end)
	local has_other = #agents > 5
	while #agents > 5 do table.remove(agents) end
	if has_other then table.insert(agents, {id = "__other__", label = "", prompts = 0}) end
	return agents
end

function M.rankings(rows: {any}, requested_metric: string, is_agents: boolean): ({any}, string, boolean)
	local has_tokens = false
	for _, row in rows do if row.hasTokenData then has_tokens = true break end end
	local metric = if requested_metric == "tokens" and not has_tokens then "interactions" else requested_metric
	local sorted = {}
	for _, row in rows do
		if metric ~= "tokens" or is_agents or row.hasTokenData then table.insert(sorted, row) end
	end
	local function value(row: any): number
		return if metric == "tokens" then (if row.hasTokenData then row.tokens or 0 else 0) else row.prompts or 0
	end
	table.sort(sorted, function(a, b)
		local av, bv = value(a), value(b)
		if av ~= bv then return av > bv end
		if a.sessions ~= b.sessions then return (a.sessions or 0) > (b.sessions or 0) end
		return a.label < b.label
	end)
	if not is_agents then while #sorted > 6 do table.remove(sorted) end end
	return sorted, metric, has_tokens
end

return M
