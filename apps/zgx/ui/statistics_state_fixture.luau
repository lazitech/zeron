-- Deferred engine replies exercise the actual cache and visit lifecycle.
ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local api = require("@app/screens/statistics/api") :: any
local calls = ui.state("fixture_stats_calls", {} :: {string})
local pending: any = nil
api.request = function(action: string): any
	calls:push(action)
	return { after = function(_, ok: any, fail: any)
		pending = { ok = ok, fail = fail }
	end }
end
local route = require("@app/screens/shell/route")
route.launched:set(true)
route.make()
-- First require the state lazily from Page, under the same disposable owner
-- as the real shell. A root-level require would hide visit-trigger bugs.
local current: any = nil
local function state(): any
	if current == nil then current = require("@app/screens/statistics/state") end
	return current
end
ui.command { id = "state.visit", title = "Visit", run = route.statistics }
ui.command { id = "state.leave", title = "Leave", run = route.back }
ui.command { id = "state.settings", title = "Open settings", run = function() route.settings("general") end }
ui.command { id = "state.settings_back", title = "Return from settings", run = route.leave_settings }
ui.command { id = "state.load", title = "Load", run = function() state().load() end }
ui.command { id = "state.refresh", title = "Refresh", run = function() state().refresh() end }
ui.command { id = "state.reinitialize", title = "Reinitialize statistics module", run = function()
	-- The Luau harness cannot reload a VM. Re-run the production constructor
	-- with keyed state intact and the old script's callbacks discarded.
	pending = nil
	current = require("@app/screens/statistics/controller").new()
end }
ui.command { id = "state.resolve", title = "Resolve", run = function()
	local p = pending
	pending = nil
	if p then p.ok({ totals = { sessions = 42 } }) end
end }
ui.command { id = "state.reject", title = "Reject", run = function()
	local p = pending
	pending = nil
	if p then p.fail({ message = "fixture error" }) end
end }
return ui.presence(function(): string
	-- Like the shell, retain the chat page underneath Settings.
	return route.chat:get().name
end, function(kind: string): Node
	if kind == "statistics" then
		return require("@app/screens/statistics").Page()
	end
	return ui.div { id = "state-fixture" }
end, { w_full = true, h_full = true })
