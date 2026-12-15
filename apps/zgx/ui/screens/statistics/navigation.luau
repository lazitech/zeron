local ds = require("@ds")
local route = require("@app/screens/shell/route")
local M = {}

function M.Entry(): Node
	local function selected(): boolean
		return route.current:get().name == "statistics"
	end
	return ds.Button {
		id = "shell-statistics",
		ds.Icon { name = "calendar", size = 16 },
		ui.t("statistics.title"),
		tone = "ghost",
		size = "sm",
		w_full = true,
		justify = "start",
		selected = selected,
		bg = function(): string return if selected() then "$zeron.secondary.bg" else "$zeron.statistics.clear" end,
		color = function(): string return if selected() then "$text.primary" else "$text.secondary" end,
		border = 1,
		border_color = function(): string return if selected() then "$zeron.selected.ring" else "$zeron.statistics.clear" end,
		on_click = route.statistics,
	}
end

return M
