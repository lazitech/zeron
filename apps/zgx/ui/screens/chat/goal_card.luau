-- The native Codex goal reported by the selected chat's transcript watch.
local ds = require("@ds")
local store = require("@app/screens/chat/store")
local GoalCommands = require("@app/screens/chat/goal_commands")
local GoalErrors = require("@app/screens/chat/goal_errors")

local STATUS = {
	active = "chat.goal.active", paused = "chat.goal.paused", complete = "chat.goal.completed",
	completed = "chat.goal.completed", blocked = "chat.goal.blocked",
	budgetLimited = "chat.goal.budget_reached", budget_limited = "chat.goal.budget_reached",
	usageLimited = "chat.goal.usage_limited", usage_limited = "chat.goal.usage_limited",
}

local function count(value: number): string
	local s = string.format("%.0f", value)
	local out = s
	while true do
		local next_value, n = string.gsub(out, "^(%-?%d+)(%d%d%d)", "%1,%2")
		out = next_value
		if n == 0 then return out end
	end
end

local function elapsed(seconds: number): string
	if seconds >= 3600 then
		return `{math.floor(seconds / 3600)}h {math.floor(seconds / 60) % 60}m {seconds % 60}s`
	elseif seconds >= 60 then
		return `{math.floor(seconds / 60)}m {seconds % 60}s`
	end
	return `{seconds}s`
end

return function(id: string): Node
	local function goal(): any
		local session = store.session:get() :: any
		return if session and session.id == id then session.goal else nil
	end
	local function disabled(): boolean
		local session = store.session:get() :: any
		local req = GoalCommands.control_request(id, "/goal")
		return not session or session.id ~= id or session.state == "offline" or session.state == "missing"
			or session.harness ~= "codex" or (req.harness ~= nil and req.harness ~= "codex")
	end
	local function send(command: string)
		GoalErrors.clear(id)
		store.send(GoalCommands.control_request(id, command)):after(function()
			GoalErrors.clear(id)
		end, function(err: any)
			GoalErrors.set(id, err)
		end)
	end
	local function metric(label: any, value: () -> string): Node
		return ui.row {
			w_full = true, justify = "between", gap = "$space.2",
			ds.Text { style = "caption", tone = "secondary", label },
			ds.Text { style = "mono", value },
		}
	end
	return ui.show(function(): boolean return goal() ~= nil end, ds.Surface {
		id = "session-goal", kind = "raised", w_full = true, p = "$space.3", gap = "$space.2",
		ui.row {
			w_full = true, justify = "between", items = "center", gap = "$space.2",
			ds.Text { style = "label", ui.t("chat.goal.title") },
			ds.Text { style = "caption", tone = "secondary", function(): string
				local current = goal()
				local status = if current then current.status or "" else ""
				local key = STATUS[status]
				return if key then ui.t(key):get() else status
			end },
		},
		ui.scroll {
			id = "session-goal-objective", w_full = true, max_h = ui.raw(120, "constrain a long goal objective"),
			overscroll = "contain",
			ds.Text { style = "caption", function(): string
				local current = goal()
				return if current then current.objective or "" else ""
			end },
		},
		metric(ui.t("chat.goal.tokens_used"), function(): string
			local current = goal()
			return count(if current then current.tokens_used or 0 else 0)
		end),
		metric(ui.t("chat.goal.time_used"), function(): string
			local current = goal()
			return elapsed(if current then current.time_used_seconds or 0 else 0)
		end),
		ui.show(function(): boolean
			local current = goal()
			return current ~= nil and current.token_budget ~= nil
		end, metric(ui.t("chat.goal.token_budget"), function(): string
			local current = goal()
			return count(if current then current.token_budget or 0 else 0)
		end)),
		ui.row {
			gap = "$space.1",
			ds.Button { id = "goal-toggle", tone = "ghost", size = "xs", disabled = disabled, on_click = function()
				local current = goal()
				send(if current and current.status == "active" then "/goal pause" else "/goal resume")
			end, function(): string
				local current = goal()
				return ui.t(if current and current.status == "active" then "chat.goal.pause" else "chat.goal.resume"):get()
			end },
			ds.Button { id = "goal-refresh", tone = "ghost", size = "xs", disabled = disabled, on_click = function() send("/goal") end, ui.t("chat.goal.refresh") },
		},
		ui.show(function(): boolean return GoalErrors.notice(id) ~= nil end, ds.Text {
			id = "goal-error", style = "caption", tone = "danger", function(): string
			local notice = GoalErrors.notice(id)
			return if notice then notice.text else ""
		end,
		}),
	})
end
