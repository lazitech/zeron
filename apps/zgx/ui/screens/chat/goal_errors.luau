-- Control failures stay with their chat even when its panel is closed.
local GoalCommands = require("@app/screens/chat/goal_commands")
local errors = ui.shared("chat.goal_errors", {} :: { [string]: string })
local M = {}

function M.set(id: string, err: any)
	local text = GoalCommands.error(err) or ui.t("chat.composer.didnt_send"):get()
	errors:set_key({ id }, text)
end

function M.clear(id: string)
	if errors:peek()[id] ~= nil then
		errors:set_key({ id }, nil)
	end
end

function M.notice(id: string?): any
	local text = if id then errors:get()[id] else nil
	return if text then { tone = "danger", text = text, dismissable = true } else nil
end

return M
