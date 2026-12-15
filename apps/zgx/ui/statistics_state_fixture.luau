-- Deferred engine replies exercise the actual cache and visit lifecycle.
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
local state = require("@app/screens/statistics/state")
ui.command { id = "state.visit", title = "Visit", run = route.statistics }
ui.command { id = "state.leave", title = "Leave", run = route.back }
ui.command { id = "state.load", title = "Load", run = state.load }
ui.command { id = "state.refresh", title = "Refresh", run = state.refresh }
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
return ui.div { id = "state-fixture" }
